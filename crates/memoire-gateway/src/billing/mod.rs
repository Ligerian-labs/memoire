//! Hosted subscriptions are attached to a user. Members and machines consume
//! the billing owner's quota, but only the user can manage their own billing.
#![allow(clippy::result_large_err)]
pub(crate) mod store;
pub(crate) mod stripe;
use crate::{
    http::{self, invalid, no_content, refuse},
    routes::{Routes, permission},
};
use axum::{
    Json, Router,
    extract::{Path, Query, Request, State},
    response::Response,
    routing::{get, post},
};
use memoire_api::billing::{ContextAccess, Discount, Plan, PlanRequest, Summary};
use merezha_domain::Failure;
use merezha_platform::ports::PrincipalKind;
use serde::{Deserialize, de::DeserializeOwned};
use serde_json::{Value, json};
use stripe::Stripe;

pub(super) struct Account {
    id: String,
    customer: Option<String>,
    status: Option<String>,
    paid: Plan,
    complimentary: Plan,
    pub(crate) active: i64,
}
impl Account {
    pub fn plan(&self) -> Plan {
        self.paid.max(self.complimentary)
    }
}
type Reply<T> = Result<T, Response>;

pub fn router() -> Router<Routes> {
    Router::new()
        .route("/billing", get(summary))
        .route("/billing/refresh", post(summary))
        .route("/billing/context", get(context))
        .route("/billing/checkout", post(checkout))
        .route("/billing/portal", post(portal))
        .route("/billing/webhook", post(webhook))
        .route("/admin/accounts", get(accounts))
        .route("/admin/accounts/{id}/grant", post(grant))
        .route("/admin/discounts", get(discounts).post(discount))
        .route("/admin/discounts/{id}/disable", post(disable))
}
fn denied() -> Response {
    refuse(Failure::permanent("unauthorized"))
}
fn user(request: &Request) -> Reply<String> {
    let p = http::principal(request)?;
    if p.kind != PrincipalKind::User {
        return Err(denied());
    }
    Ok(p.subject.as_str().to_owned())
}
fn admin(routes: &Routes, request: &Request) -> Reply<String> {
    let id = user(request)?;
    if !routes.settings.billing_admins.contains(&id) {
        return Err(denied());
    }
    Ok(id)
}
async fn parse<T: DeserializeOwned>(request: Request) -> Reply<T> {
    serde_json::from_value(Value::Object(http::json_object(request, false).await?))
        .map_err(|_| invalid(vec![("".into(), "invalid")]))
}
fn stripe(routes: &Routes) -> Reply<&Stripe> {
    routes
        .stripe
        .as_deref()
        .ok_or_else(|| refuse(Failure::transient("billing_unavailable")))
}
async fn context(State(r): State<Routes>, req: Request) -> Reply<Json<ContextAccess>> {
    let caller = http::admit_any(&req, &r.policy, permission::MEMORY_READERS)?;
    let allowed = !r.settings.billing
        || store::load(&r.database, caller.team.as_str(), true)
            .await
            .map_err(refuse)?
            .plan()
            == Plan::Ultra;
    Ok(Json(ContextAccess { context: allowed }))
}
async fn summary(State(r): State<Routes>, req: Request) -> Reply<Json<Value>> {
    let id = user(&req)?;
    if !r.settings.billing {
        return Ok(Json(json!({"enabled":false})));
    }
    if req.method() == axum::http::Method::POST
        && let Some(s) = &r.stripe
    {
        s.refresh(&r.database, &id).await.map_err(refuse)?;
    }
    let a = store::load(&r.database, &id, false).await.map_err(refuse)?;
    let plan = a.plan();
    let manages = match &http::principal(&req)?.tenant {
        None => true,
        Some(team) => {
            store::load(&r.database, team.as_str(), true)
                .await
                .map_err(refuse)?
                .id
                == id
        }
    };
    Ok(Json(json!(Summary {
        enabled: true,
        admin: r.settings.billing_admins.contains(&id),
        manages,
        plan,
        paid: a.paid,
        complimentary: a.complimentary,
        active: Some(a.active),
        max_databases: plan.databases(),
        max_bytes: plan.max_bytes(),
        context: plan == Plan::Ultra,
        customer: a.customer.is_some(),
        status: a.status,
        checkout: r.stripe.is_some()
    })))
}
async fn checkout(State(r): State<Routes>, req: Request) -> Reply<Json<Value>> {
    let id = user(&req)?;
    let input: PlanRequest = parse(req).await?;
    if input.plan == Plan::Free {
        return Err(invalid(vec![("/plan".into(), "invalid")]));
    }
    stripe(&r)?
        .checkout(&r.database, id, input.plan)
        .await
        .map(Json)
        .map_err(refuse)
}
async fn portal(State(r): State<Routes>, req: Request) -> Reply<Json<Value>> {
    let id = user(&req)?;
    let stripe = stripe(&r)?;
    let a = store::load(&r.database, &id, false).await.map_err(refuse)?;
    let customer = a.customer.ok_or_else(denied)?;
    stripe.portal(&customer).await.map(Json).map_err(refuse)
}
async fn webhook(State(r): State<Routes>, req: Request) -> Reply<Response> {
    let bad = || refuse(Failure::permanent("invalid_webhook"));
    let signature = req
        .headers()
        .get("stripe-signature")
        .and_then(|v| v.to_str().ok())
        .ok_or_else(bad)?
        .to_owned();
    let body = axum::body::to_bytes(req.into_body(), memoire_api::limits::MAX_REQUEST_BYTES)
        .await
        .map_err(|_| bad())?;
    stripe(&r)?
        .webhook(&r.database, &signature, &body)
        .await
        .map_err(refuse)?;
    Ok(no_content())
}
#[derive(Deserialize, Default)]
#[serde(default)]
struct Search {
    q: String,
    after: String,
}
async fn accounts(
    State(r): State<Routes>,
    Query(input): Query<Search>,
    req: Request,
) -> Reply<Json<Value>> {
    admin(&r, &req)?;
    if input.q.len() > 254 || input.after.len() > 40 {
        return Err(invalid(vec![("".into(), "invalid")]));
    }
    let mut rows = store::search(&r.database, input.q, input.after)
        .await
        .map_err(refuse)?;
    let more = rows.len() > 25;
    rows.truncate(25);
    let items=rows.into_iter().map(|(a,email)|json!({
        "id":a.id,"email":email,"plan":a.plan(),"paid":a.paid,"complimentary":a.complimentary,
        "active":a.active,"customer":a.customer,"status":a.status
    })).collect::<Vec<_>>();
    Ok(Json(
        json!({"items":items,"more":more,"stripe":r.stripe.is_some(),"test":r.stripe.as_ref().is_some_and(|s|s.test)}),
    ))
}
async fn grant(State(r): State<Routes>, Path(id): Path<String>, req: Request) -> Reply<Response> {
    let actor = admin(&r, &req)?;
    let input: PlanRequest = parse(req).await?;
    store::grant(&r.database, id, actor, input.plan)
        .await
        .map_err(refuse)?;
    Ok(no_content())
}
async fn discounts(
    State(r): State<Routes>,
    Query(input): Query<Search>,
    req: Request,
) -> Reply<Json<Value>> {
    admin(&r, &req)?;
    stripe(&r)?
        .list(&input.after)
        .await
        .map(Json)
        .map_err(refuse)
}
async fn discount(State(r): State<Routes>, req: Request) -> Reply<Json<Value>> {
    admin(&r, &req)?;
    let input: Discount = parse(req).await?;
    stripe(&r)?
        .discount(&r.database, input)
        .await
        .map(Json)
        .map_err(refuse)
}
async fn disable(State(r): State<Routes>, Path(id): Path<String>, req: Request) -> Reply<Response> {
    admin(&r, &req)?;
    stripe(&r)?.disable(&id).await.map_err(refuse)?;
    Ok(no_content())
}
