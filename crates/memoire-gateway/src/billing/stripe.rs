//! Stripe adapter for a dedicated Mémoire Stripe account.
use super::store;
use hmac::{Hmac, KeyInit, Mac};
use memoire_api::billing::{Discount, Plan};
use merezha_domain::Failure;
use merezha_platform::Database;
use reqwest::{Client, RequestBuilder};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::time::Duration;

pub struct Stripe {
    client: Client,
    base: String,
    secret: String,
    signing: String,
    origin: String,
    pro: String,
    ultra: String,
    pub test: bool,
    locks: [tokio::sync::Mutex<()>; 64],
}
fn unavailable() -> Failure {
    Failure::transient("billing_unavailable")
}
fn rejected() -> Failure {
    Failure::permanent("discount_rejected")
}
fn now() -> i64 {
    jiff::Timestamp::now().as_second()
}
fn identifier(value: &str, prefix: &str) -> bool {
    value.strip_prefix(prefix).is_some_and(|s| {
        !s.is_empty() && s.len() < 128 && s.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_')
    })
}
impl Stripe {
    pub fn load() -> Result<Self, Failure> {
        let bad = || Failure::permanent("invalid_stripe_config");
        let var = |name| std::env::var(name).map_err(|_| bad());
        let secret = var("MEMOIRE_STRIPE_SECRET")?;
        let signing = var("MEMOIRE_STRIPE_WEBHOOK_SECRET")?;
        let origin = var("MEMOIRE_BILLING_ORIGIN")?;
        let pro = var("MEMOIRE_STRIPE_PRO_PRICE")?;
        let ultra = var("MEMOIRE_STRIPE_ULTRA_PRICE")?;
        let test = secret.starts_with("sk_test_") || secret.starts_with("rk_test_");
        let url = reqwest::Url::parse(&origin).map_err(|_| bad())?;
        if (!test && !secret.starts_with("sk_live_") && !secret.starts_with("rk_live_"))
            || !identifier(&signing, "whsec_")
            || !identifier(&pro, "price_")
            || !identifier(&ultra, "price_")
            || pro == ultra
            || url.origin().ascii_serialization() != origin
            || !(url.scheme() == "https"
                || (test
                    && url.scheme() == "http"
                    && matches!(url.host_str(), Some("localhost" | "127.0.0.1"))))
        {
            return Err(bad());
        }
        let client = Client::builder()
            .connect_timeout(Duration::from_secs(3))
            .timeout(Duration::from_secs(8))
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .map_err(|_| bad())?;
        Ok(Self {
            client,
            base: "https://api.stripe.com/v1".into(),
            secret,
            signing,
            pro,
            ultra,
            origin,
            test,
            locks: std::array::from_fn(|_| tokio::sync::Mutex::new(())),
        })
    }
    fn get(&self, path: &str) -> RequestBuilder {
        self.client.get(format!("{}/{path}", self.base))
    }
    fn post(&self, path: &str) -> RequestBuilder {
        self.client.post(format!("{}/{path}", self.base))
    }
    async fn send(&self, req: RequestBuilder) -> Result<Value, Failure> {
        let mut res = req
            .bearer_auth(&self.secret)
            .header("Stripe-Version", "2025-10-29.clover")
            .send()
            .await
            .map_err(|_| unavailable())?;
        if !res.status().is_success() {
            let path = res.url().path();
            if matches!(res.status().as_u16(), 400 | 404)
                && (path.contains("/promotion_codes") || path.ends_with("/coupons"))
            {
                return Err(rejected());
            }
            merezha_telemetry::event!(
                WARN,
                "memoire.stripe_failed",
                status = res.status().as_u16()
            );
            return Err(unavailable());
        }
        let mut bytes = Vec::new();
        while let Some(chunk) = res.chunk().await.map_err(|_| unavailable())? {
            if bytes.len() + chunk.len() > 2 << 20 {
                return Err(unavailable());
            }
            bytes.extend_from_slice(&chunk)
        }
        serde_json::from_slice(&bytes).map_err(|_| unavailable())
    }
    fn price(&self, plan: Plan) -> &str {
        if plan == Plan::Ultra {
            &self.ultra
        } else {
            &self.pro
        }
    }
    async fn product(&self, plan: Plan) -> Result<String, Failure> {
        let p = self
            .send(self.get(&format!("prices/{}", self.price(plan))))
            .await?;
        if p["active"] != true
            || p["currency"] != "eur"
            || p["tax_behavior"] != "exclusive"
            || p["unit_amount"] != if plan == Plan::Ultra { 1999 } else { 500 }
            || p["recurring"]["interval"] != "month"
            || p["recurring"]["interval_count"] != 1
        {
            return Err(unavailable());
        }
        p["product"]
            .as_str()
            .map(str::to_owned)
            .ok_or_else(unavailable)
    }
    // Serialize reconciliation and checkout for one account on this gateway.
    async fn lock(&self, id: &str) -> Result<tokio::sync::MutexGuard<'_, ()>, Failure> {
        let index = usize::from(Sha256::digest(id)[0]) % self.locks.len();
        tokio::time::timeout(Duration::from_secs(8), self.locks[index].lock())
            .await
            .map_err(|_| unavailable())
    }
    pub async fn checkout(&self, db: &Database, id: String, plan: Plan) -> Result<Value, Failure> {
        let _lock = self.lock(&id).await?;
        self.product(plan).await?;
        let customer = match store::customer(db, id.clone()).await? {
            Some(c) => c,
            None => {
                let reply = self
                    .send(
                        self.post("customers")
                            .header("Idempotency-Key", format!("memoire-create-{id}"))
                            .form(&[("metadata[memoire_account]", &id)]),
                    )
                    .await?;
                let customer = reply["id"]
                    .as_str()
                    .filter(|s| identifier(s, "cus_"))
                    .ok_or_else(unavailable)?;
                store::bind(db, id.clone(), customer.to_owned()).await?
            }
        };
        let latest = self
            .send(
                self.get("checkout/sessions")
                    .query(&[("customer", customer.as_str()), ("limit", "1")]),
            )
            .await?;
        let previous = &latest["data"][0];
        let last = previous["id"].as_str().unwrap_or("first");
        if previous["status"] == "open" {
            if previous["metadata"]["memoire_plan"] == plan.name() {
                if self.reconcile(db, &customer).await? {
                    return Err(Failure::conflict("subscription_exists"));
                }
                return redirect(previous, "checkout.stripe.com");
            }
            if !identifier(last, "cs_") || previous["metadata"]["memoire_plan"].is_null() {
                return Err(unavailable());
            }
            self.send(self.post(&format!("checkout/sessions/{last}/expire")))
                .await?;
        }
        if self.reconcile(db, &customer).await? {
            return Err(Failure::conflict("subscription_exists"));
        }
        let url = format!("{}/billing", self.origin);
        let result = self
            .send(
                self.post("checkout/sessions")
                    .header(
                        "Idempotency-Key",
                        format!("memoire-{customer}-{last}-{}", plan.name()),
                    )
                    .form(&[
                        ("mode", "subscription"),
                        ("customer", &customer),
                        ("line_items[0][price]", self.price(plan)),
                        ("line_items[0][quantity]", "1"),
                        ("automatic_tax[enabled]", "true"),
                        ("customer_update[address]", "auto"),
                        ("allow_promotion_codes", "true"),
                        ("metadata[memoire_plan]", plan.name()),
                        ("success_url", &format!("{url}?checkout=success")),
                        ("cancel_url", &url),
                    ]),
            )
            .await?;
        redirect(&result, "checkout.stripe.com")
    }
    pub async fn portal(&self, customer: &str) -> Result<Value, Failure> {
        let result = self
            .send(self.post("billing_portal/sessions").form(&[
                ("customer", customer),
                ("return_url", &format!("{}/billing", self.origin)),
            ]))
            .await?;
        redirect(&result, "billing.stripe.com")
    }

    pub async fn refresh(&self, db: &Database, id: &str) -> Result<(), Failure> {
        let _lock = self.lock(id).await?;
        if let Some(customer) = store::customer(db, id.to_owned()).await? {
            self.reconcile(db, &customer).await?;
        }
        Ok(())
    }

    // Events can be duplicated and arrive out of order. Use only their
    // customer reference. Entitlements always come from the current list.
    async fn reconcile(&self, db: &Database, customer: &str) -> Result<bool, Failure> {
        let result = self
            .send(
                self.get("subscriptions")
                    .query(&[("customer", customer), ("limit", "10")]),
            )
            .await?;
        let (plan, status, until) = self.subscription(&result)?;
        let exists = status.is_some();
        store::sync(db, customer.into(), plan, status, until).await?;
        Ok(exists)
    }
    fn subscription(&self, result: &Value) -> Result<(Plan, Option<String>, Option<i64>), Failure> {
        let data = result["data"].as_array().ok_or_else(unavailable)?;
        if result["has_more"] == true {
            return Err(unavailable());
        }
        let mut current = (Plan::Free, None, None);
        for sub in data {
            let status = sub["status"].as_str().ok_or_else(unavailable)?;
            if matches!(status, "canceled" | "incomplete_expired") {
                continue;
            }
            if current.1.is_none() {
                current.1 = Some(status.to_owned())
            }
            if !matches!(status, "active" | "trialing") {
                continue;
            }
            for item in sub["items"]["data"].as_array().ok_or_else(unavailable)? {
                let id = &item["price"]["id"];
                let plan = if id == &self.ultra {
                    Plan::Ultra
                } else if id == &self.pro {
                    Plan::Pro
                } else {
                    continue;
                };
                let until = item["current_period_end"]
                    .as_i64()
                    .ok_or_else(unavailable)?;
                if plan > current.0 {
                    current = (plan, Some(status.to_owned()), Some(until))
                }
            }
        }
        Ok(current)
    }
    pub async fn webhook(&self, db: &Database, header: &str, body: &[u8]) -> Result<(), Failure> {
        let bad = || Failure::permanent("invalid_webhook");
        if !signed(&self.signing, header, body, now()) {
            return Err(bad());
        }
        let event: Value = serde_json::from_slice(body).map_err(|_| bad())?;
        if event["livemode"] != (!self.test) {
            return Err(bad());
        }
        let kind = event["type"].as_str().ok_or_else(bad)?;
        if !kind.starts_with("customer.subscription.")
            && !matches!(
                kind,
                "invoice.paid" | "invoice.payment_failed" | "checkout.session.completed"
            )
        {
            return Ok(());
        }
        let customer = event["data"]["object"]["customer"]
            .as_str()
            .filter(|s| identifier(s, "cus_"))
            .ok_or_else(bad)?;
        if let Some(id) = store::lookup(db, customer.to_owned()).await? {
            self.refresh(db, &id).await?;
        }
        Ok(())
    }
    pub async fn discount(&self, db: &Database, mut d: Discount) -> Result<Value, Failure> {
        d.code.make_ascii_uppercase();
        let mut coupon = discount_fields(&d, now())?;
        let (pro, ultra) = tokio::try_join!(self.product(Plan::Pro), self.product(Plan::Ultra))?;
        if pro == ultra {
            return Err(unavailable());
        }
        match d.plan {
            Some(Plan::Ultra) => coupon.push(("applies_to[products][0]", ultra)),
            Some(Plan::Pro) => coupon.push(("applies_to[products][0]", pro)),
            _ => {
                coupon.push(("applies_to[products][0]", pro));
                coupon.push(("applies_to[products][1]", ultra));
            }
        }
        let _lock = self.lock(&d.code).await?;
        // Each disabled predecessor starts a new idempotency window for this code.
        // Reject duplicates before creating their coupons.
        let prior = self
            .send(
                self.get("promotion_codes")
                    .query(&[("code", d.code.as_str()), ("limit", "1")]),
            )
            .await?;
        let previous = prior["data"].as_array().ok_or_else(unavailable)?.first();
        if previous.is_some_and(|p| p["active"] != false) {
            return Err(rejected());
        }
        let predecessor = previous.and_then(|p| p["id"].as_str());
        let fingerprint: String =
            Sha256::digest(serde_json::to_vec(&(&d, predecessor)).map_err(|_| rejected())?)
                .iter()
                .map(|b| format!("{b:02x}"))
                .collect();
        let generation = store::discount_generation(db, &fingerprint, false).await?;
        let result = self
            .send(
                self.post("coupons")
                    .header(
                        "Idempotency-Key",
                        format!("memoire-coupon-{fingerprint}-{generation}"),
                    )
                    .form(&coupon),
            )
            .await?;
        let id = result["id"]
            .as_str()
            .filter(|s| identifier(s, ""))
            .ok_or_else(unavailable)?;
        let mut fields = vec![
            ("promotion[type]", "coupon".to_owned()),
            ("promotion[coupon]", id.to_owned()),
            ("code", d.code),
            ("metadata[memoire]", "1".into()),
            ("metadata[plan]", d.plan.map_or("both", Plan::name).into()),
            (
                "metadata[amount]",
                d.percent.map_or_else(
                    || format!("€{:.2}", d.cents.unwrap_or_default() as f64 / 100.0),
                    |n| format!("{n}%"),
                ),
            ),
            ("metadata[duration]", d.duration),
        ];
        if let Some(n) = d.max_redemptions {
            fields.push(("max_redemptions", n.to_string()))
        }
        if let Some(t) = d.expires_at {
            fields.push(("expires_at", t.to_string()))
        }
        let promo = self
            .send(
                self.post("promotion_codes")
                    .header(
                        "Idempotency-Key",
                        format!("memoire-code-{fingerprint}-{id}"),
                    )
                    .form(&fields),
            )
            .await;
        // A timeout may have succeeded. Only undo a definitive rejection.
        if promo.as_ref().is_err_and(|e| e.code == "discount_rejected") {
            // Advance before cleanup so no retry replays a deleted coupon ID.
            store::discount_generation(db, &fingerprint, true).await?;
            let _ = self
                .send(self.client.delete(format!("{}/coupons/{id}", self.base)))
                .await;
        }
        let promo = promo?;
        Ok(json!({"code":promo["code"],"id":promo["id"]}))
    }
    pub async fn list(&self, after: &str) -> Result<Value, Failure> {
        let mut req = self.get("promotion_codes").query(&[("limit", "25")]);
        if !after.is_empty() {
            if !identifier(after, "promo_") {
                return Err(rejected());
            }
            req = req.query(&[("starting_after", after)]);
        }
        let result = self.send(req).await?;
        let data = result["data"].as_array().ok_or_else(unavailable)?;
        let items=data.iter().filter(|p|p["metadata"]["memoire"]=="1").map(|p|json!({
            "id":p["id"],"code":p["code"],"active":p["active"],"plan":p["metadata"]["plan"],
            "amount":p["metadata"]["amount"],"duration":p["metadata"]["duration"],
            "expires_at":p["expires_at"],"max_redemptions":p["max_redemptions"],"used":p["times_redeemed"]
        })).collect::<Vec<_>>();
        let next = if result["has_more"] == true {
            data.last().map(|v| &v["id"])
        } else {
            None
        };
        Ok(json!({"items":items,"next":next}))
    }
    pub async fn disable(&self, id: &str) -> Result<(), Failure> {
        if !identifier(id, "promo_") {
            return Err(rejected());
        }
        let path = format!("promotion_codes/{id}");
        let promo = self.send(self.get(&path)).await?;
        if promo["metadata"]["memoire"] != "1" {
            return Err(rejected());
        }
        self.send(self.post(&path).form(&[("active", "false")]))
            .await?;
        Ok(())
    }
}

fn discount_fields(d: &Discount, now: i64) -> Result<Vec<(&'static str, String)>, Failure> {
    if d.code.is_empty()
        || d.code.len() > 64
        || !d.code.bytes().all(|c| c.is_ascii_alphanumeric())
        || !matches!(d.duration.as_str(), "once" | "forever")
        || d.plan == Some(Plan::Free)
        || d.expires_at.is_some_and(|t| t <= now)
        || d.max_redemptions == Some(0)
    {
        return Err(rejected());
    }
    let mut fields = vec![
        ("duration", d.duration.clone()),
        ("metadata[memoire]", "1".into()),
    ];
    match (d.percent, d.cents) {
        (Some(p @ 1..=100), None) => fields.push(("percent_off", p.to_string())),
        (None, Some(c @ 1..=99_999_999)) => {
            fields.push(("amount_off", c.to_string()));
            fields.push(("currency", "eur".into()));
        }
        _ => return Err(rejected()),
    }
    Ok(fields)
}
fn redirect(v: &Value, host: &str) -> Result<Value, Failure> {
    let url = v["url"].as_str().ok_or_else(unavailable)?;
    if !url.starts_with(&format!("https://{host}/")) {
        return Err(unavailable());
    }
    Ok(json!({"url":url}))
}
fn signed(key: &str, header: &str, body: &[u8], now: i64) -> bool {
    let Some(t) = header.split(',').find_map(|s| s.strip_prefix("t=")) else {
        return false;
    };
    if !t.parse::<i64>().is_ok_and(|v| now.abs_diff(v) <= 300) {
        return false;
    }
    let Ok(mut mac) = Hmac::<Sha256>::new_from_slice(key.as_bytes()) else {
        return false;
    };
    mac.update(t.as_bytes());
    mac.update(b".");
    mac.update(body);
    header
        .split(',')
        .filter_map(|s| s.strip_prefix("v1="))
        .any(|s| {
            if s.len() != 64 || !s.is_ascii() {
                return false;
            }
            let mut bytes = [0u8; 32];
            for (i, b) in bytes.iter_mut().enumerate() {
                let Ok(v) = u8::from_str_radix(&s[i * 2..i * 2 + 2], 16) else {
                    return false;
                };
                *b = v;
            }
            mac.clone().verify_slice(&bytes).is_ok()
        })
}

#[cfg(test)]
mod tests;
