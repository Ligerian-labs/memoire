//! Exercise the Stripe wire contract on loopback with a disposable DB.
use super::*;
use axum::{
    Json, Router,
    extract::{Request, State},
};
use merezha_postgres::{TestDatabase, tokio_postgres};
use std::sync::{Arc, Mutex};

#[derive(Default)]
struct Fixture {
    session: Option<Value>,
    subscriptions: Vec<Value>,
    disabled: bool,
    sessions: usize,
    keys: Vec<String>,
    coupons: Vec<String>,
    deleted: Option<String>,
}
type Shared = Arc<Mutex<Fixture>>;

async fn respond(
    State(state): State<Shared>,
    req: Request,
) -> (axum::http::StatusCode, Json<Value>) {
    use axum::http::StatusCode;
    let (parts, body) = req.into_parts();
    assert_eq!(parts.headers["stripe-version"], "2025-10-29.clover");
    let bytes = axum::body::to_bytes(body, 10000).await.unwrap();
    let form = std::str::from_utf8(&bytes).unwrap();
    let mut f = state.lock().unwrap();
    let promo =
        json!({"id":"promo_demo","code":"WINTER","active":!f.disabled,"metadata":{"memoire":"1"}});
    (
        StatusCode::OK,
        Json(match (parts.method.as_str(), parts.uri.path()) {
            ("GET", path) if path.starts_with("/prices/") => {
                let pro = path.ends_with("pro");
                json!({"active":true,"product":if pro{"prod_pro"}else{"prod_ultra"},"currency":"eur","tax_behavior":"exclusive","unit_amount":if pro{500}else{1999},"recurring":{"interval":"month","interval_count":1}})
            }
            ("POST", "/customers") => {
                assert!(parts.headers.contains_key("idempotency-key"));
                json!({"id":"cus_demo"})
            }
            ("GET", "/subscriptions") => {
                assert!(parts.uri.query().unwrap().contains("customer=cus_demo"));
                json!({"data":f.subscriptions})
            }
            ("GET", "/checkout/sessions") => json!({"data":f.session.iter().collect::<Vec<_>>()}),
            ("POST", "/checkout/sessions") => {
                for field in [
                    "customer=cus_demo",
                    "mode=subscription",
                    "allow_promotion_codes=true",
                    "automatic_tax%5Benabled%5D=true",
                    "line_items%5B0%5D%5Bprice%5D=price_pro",
                ] {
                    assert!(form.contains(field), "{field}");
                }
                assert!(parts.headers.contains_key("idempotency-key"));
                f.sessions += 1;
                f.session = Some(
                    json!({"id":"cs_test_demo","url":"https://checkout.stripe.com/demo","status":"open","metadata":{"memoire_plan":"pro"}}),
                );
                f.session.clone().unwrap()
            }
            ("POST", "/billing_portal/sessions") => {
                assert!(form.contains("customer=cus_demo"));
                json!({"url":"https://billing.stripe.com/demo"})
            }
            ("POST", "/coupons") => {
                assert!(form.contains("currency=eur") && form.contains("amount_off=250"));
                assert!(form.contains("prod_pro") && !form.contains("prod_ultra"));
                let key = parts.headers["idempotency-key"].to_str().unwrap();
                // Replaying the same key returns the original ID, even after deletion.
                if !f.coupons.iter().any(|k| k == key) {
                    f.coupons.push(key.into());
                }
                json!({"id":format!("demo{}",f.coupons.iter().position(|k|k==key).unwrap())})
            }
            ("POST", "/promotion_codes") => {
                assert!(
                    form.contains("promotion%5Bcoupon%5D=demo") && form.contains("code=WINTER")
                );
                assert!(form.contains("max_redemptions=10") && form.contains("expires_at="));
                f.keys
                    .push(parts.headers["idempotency-key"].to_str().unwrap().into());
                if form.contains("duration%5D=forever")
                    && f.deleted
                        .as_ref()
                        .is_none_or(|id| form.contains(&format!("coupon%5D={id}")))
                {
                    return (StatusCode::BAD_REQUEST, Json(json!({})));
                }
                f.disabled = false;
                json!({"code":"WINTER","id":"promo_demo","active":true})
            }
            ("DELETE", path) if path.starts_with("/coupons/") => {
                f.deleted = Some(path.trim_start_matches("/coupons/").to_owned());
                json!({})
            }
            ("GET", "/promotion_codes") if f.keys.is_empty() => json!({"data":[]}),
            ("GET", "/promotion_codes") => json!({"data":[promo]}),
            ("GET", "/promotion_codes/promo_demo") => promo,
            ("POST", "/promotion_codes/promo_demo") => {
                assert_eq!(form, "active=false");
                f.disabled = true;
                json!({})
            }
            _ => panic!("unexpected {}", parts.uri),
        }),
    )
}
fn signature(time: i64, body: &[u8]) -> String {
    let mut mac = Hmac::<Sha256>::new_from_slice(b"fixture").unwrap();
    mac.update(format!("{time}.").as_bytes());
    mac.update(body);
    let digest: String = mac
        .finalize()
        .into_bytes()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    format!("t={time},v1=bad,v1={digest}")
}
#[test]
fn rejects_stale_and_modified_events_and_bad_discounts() {
    let header = signature(123, b"test");
    assert!(signed("fixture", &header, b"test", 123));
    assert!(!signed("fixture", &header, b"test", 424));
    assert!(!signed("fixture", &header, b"Test", 123));
    let mut d: Discount =
        serde_json::from_value(json!({"code":"HELLO","duration":"forever","percent":100})).unwrap();
    assert!(
        discount_fields(&d, 0)
            .unwrap()
            .contains(&("percent_off", "100".into()))
    );
    d.cents = Some(100);
    assert!(discount_fields(&d, 0).is_err());
    d.percent = None;
    d.expires_at = Some(5);
    assert!(discount_fields(&d, 6).is_err());
}

#[tokio::test]
async fn subscriptions_follow_current_stripe_state_and_promotions_reach_checkout() {
    let Some(test) = TestDatabase::create() else {
        return;
    };
    let (sql, conn) = tokio_postgres::connect(test.url(), tokio_postgres::NoTls)
        .await
        .unwrap();
    let driver = tokio::spawn(conn);
    sql.batch_execute("CREATE SCHEMA memoire").await.unwrap();
    sql.batch_execute(store::MIGRATION.sql).await.unwrap();
    let db = Database::connect(&test.config()).unwrap();
    let socket = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", socket.local_addr().unwrap());
    let shared = Shared::default();
    let app = Router::new().fallback(respond).with_state(shared.clone());
    let server = tokio::spawn(async move { axum::serve(socket, app).await.unwrap() });
    let stripe = Stripe {
        secret: "test".into(),
        signing: "fixture".into(),
        test: true,
        origin: "https://example.test".into(),
        pro: "price_pro".into(),
        ultra: "price_ultra".into(),
        base,
        client: Client::builder()
            .no_proxy()
            .timeout(Duration::from_secs(3))
            .build()
            .unwrap(),
        locks: std::array::from_fn(|_| tokio::sync::Mutex::new(())),
    };
    let checkout = || stripe.checkout(&db, "usr_demo".into(), Plan::Pro);
    let (a, b) = tokio::join!(checkout(), checkout());
    assert_eq!(a.unwrap(), b.unwrap());
    assert_eq!(shared.lock().unwrap().sessions, 1);
    assert_eq!(
        stripe.portal("cus_demo").await.unwrap()["url"],
        "https://billing.stripe.com/demo"
    );
    let body=br#"{"livemode":false,"type":"customer.subscription.updated","data":{"object":{"customer":"cus_demo","status":"canceled"}}}"#;
    let sig = signature(now(), body);
    assert!(stripe.webhook(&db, "bad", body).await.is_err());
    for (status, price, want) in [
        ("active", "price_pro", "pro"),
        ("active", "price_ultra", "ultra"),
        ("past_due", "price_ultra", "free"),
        ("active", "price_unknown", "free"),
        ("canceled", "price_ultra", "free"),
    ] {
        shared.lock().unwrap().subscriptions = vec![
            json!({"status":status,"items":{"data":[{"price":{"id":price},"current_period_end":now()+86400}]}}),
        ];
        stripe.webhook(&db, &sig, body).await.unwrap();
        stripe.webhook(&db, &sig, body).await.unwrap();
        let row = sql
            .query_one(
                "SELECT paid FROM memoire.billing WHERE account='usr_demo'",
                &[],
            )
            .await
            .unwrap();
        assert_eq!(row.get::<_, String>(0), want);
        if status == "active" {
            assert_eq!(checkout().await.unwrap_err().code, "subscription_exists")
        }
    }
    let until = now() + 86400;
    let input = || {
        serde_json::from_value(json!({"code":"winter","cents":250,"duration":"once","expires_at":until,"max_redemptions":10,"plan":"pro"})).unwrap()
    };
    assert_eq!(
        stripe.discount(&db, input()).await.unwrap()["code"],
        "WINTER"
    );
    assert_eq!(
        stripe.discount(&db, input()).await.unwrap_err().code,
        "discount_rejected"
    );
    assert_eq!(stripe.list("").await.unwrap()["items"][0]["active"], true);
    stripe.disable("promo_demo").await.unwrap();
    assert_eq!(stripe.list("").await.unwrap()["items"][0]["active"], false);
    stripe.discount(&db, input()).await.unwrap();
    stripe.disable("promo_demo").await.unwrap();
    let mut changed = input();
    changed.duration = "forever".into();
    assert_eq!(
        stripe.discount(&db, changed).await.unwrap_err().code,
        "discount_rejected"
    );
    let mut retry = input();
    retry.duration = "forever".into();
    assert_eq!(stripe.discount(&db, retry).await.unwrap()["code"], "WINTER");
    let f = shared.lock().unwrap();
    assert_ne!(f.keys[0], f.keys[1]);
    assert!(f.deleted.is_some());
    assert_ne!(f.keys[2], f.keys[3]);
    server.abort();
    driver.abort();
}
