//! The adapter for the pinned identity schema and our committed catalog
//! events. The asynchronous list projection can lag behind a second create.
//! Never join on the caller: a machine and its team must get the same plan.
use super::Account;
use crate::catalog::{Catalog, System};
use memoire_api::billing::Plan;
use merezha_domain::{Failure, Receipt};
use merezha_platform::{Database, Migration};
use merezha_postgres::{Statement, classify, tokio_postgres::Row};
use serde_json::Value;
use std::time::{Duration, Instant};

pub const MIGRATION: Migration=Migration::new(3,"billing",
    "CREATE TABLE memoire.billing (
        account text PRIMARY KEY, customer text UNIQUE,
        status text, paid text NOT NULL DEFAULT 'free' CHECK (paid IN ('free','pro','ultra')),
        valid_until bigint, complimentary text NOT NULL DEFAULT 'free' CHECK (complimentary IN ('free','pro','ultra'))
    );
    CREATE TABLE memoire.discount_attempts (
        fingerprint text PRIMARY KEY, generation bigint NOT NULL
    );
    CREATE TABLE memoire.billing_grants (
        account text NOT NULL, actor text NOT NULL, plan text NOT NULL,
        changed_at timestamptz NOT NULL DEFAULT now()
    );");

// Team creator if still an owner, then the earliest current owner assignment.
// Ownership changes and all historic databases count on the very next read.
macro_rules! owner {
    ($org:literal) => {
        concat!(
            "(SELECT m.user_id FROM merezha_identity.organizations o
            JOIN merezha_identity.role_assignments r ON r.organization_id=o.id
            JOIN merezha_identity.memberships m ON m.id=r.membership_id
            WHERE o.id=",
            $org,
            " AND r.builtin_role='owner' AND r.resource_kind IS NULL
            ORDER BY (m.user_id=o.created_by) DESC NULLS LAST,r.created_at,r.id LIMIT 1)"
        )
    };
}
// Start from the account's indexed memberships. A database may expire
// and later be deleted, so group its lifecycle events before counting it.
macro_rules! fields {
    () => {
        concat!(" a.account,b.customer,
 CASE WHEN b.status IN ('active','trialing') AND b.valid_until<=extract(epoch FROM now())
      THEN NULL ELSE b.status END,
 CASE WHEN b.valid_until>extract(epoch FROM now()) THEN b.paid ELSE 'free' END,
 coalesce(b.complimentary,'free'),
 (SELECT count(*) FROM (
    SELECT e.stream FROM merezha_identity.memberships u
    JOIN merezha_app.events e
      ON e.stream='org_'||replace(u.organization_id::text,'-','')||':Catalog/org_'||replace(u.organization_id::text,'-','')
    WHERE u.user_id=substring(a.account FROM 5)::uuid AND u.user_id=",owner!("u.organization_id"),"
      AND e.tag IN ('DatabaseCreated','DatabaseExpired','DatabaseDeleted')
    GROUP BY e.stream, e.payload->>'id' HAVING bool_and(e.tag='DatabaseCreated')
 ) active) ")
    };
}
const TEAM: Statement = Statement::new(
    "memoire.billing.team",
    "SELECT memoire.billing",
    concat!(
        "SELECT ",
        fields!(),
        " FROM (SELECT 'usr_'||replace(",
        owner!("substring($1::text FROM 5)::uuid"),
        "::text,'-','') AS account) a LEFT JOIN memoire.billing b USING(account) WHERE a.account IS NOT NULL"
    ),
);
const ACCOUNT: Statement = Statement::new(
    "memoire.billing.account",
    "SELECT memoire.billing",
    concat!(
        "SELECT ",
        fields!(),
        " FROM (SELECT $1::text AS account) a LEFT JOIN memoire.billing b USING(account)"
    ),
);
const SEARCH: Statement = Statement::new(
    "memoire.billing.search",
    "SELECT memoire.billing",
    concat!(
        "WITH matches AS (
      SELECT 'usr_'||replace(id::text,'-','') AS account,email FROM merezha_identity.users
      WHERE email_verified_at IS NOT NULL
    ) SELECT ",
        fields!(),
        ",a.email FROM (
      SELECT * FROM matches WHERE account>$2 AND (strpos(lower(email),lower($1))>0 OR account=$1)
      ORDER BY account LIMIT 26
    ) a LEFT JOIN memoire.billing b USING(account) ORDER BY a.account"
    ),
);
const EXISTS: Statement = Statement::new(
    "memoire.billing.exists",
    "SELECT memoire.billing",
    "SELECT tag='DatabaseCreated' FROM merezha_app.events WHERE stream=$1||':Catalog/'||$1
    AND payload->>'name'=$2 AND tag IN ('DatabaseCreated','DatabaseDeleted','DatabaseExpired')
    ORDER BY version DESC LIMIT 1",
);
const CUSTOMER:Statement=Statement::new("memoire.billing.customer","INSERT memoire.billing",
    "INSERT INTO memoire.billing(account,customer) VALUES($1,$2)
     ON CONFLICT(account) DO UPDATE SET customer=coalesce(memoire.billing.customer,excluded.customer) RETURNING customer");
const FIND: Statement = Statement::new(
    "memoire.billing.find",
    "SELECT memoire.billing",
    "SELECT customer FROM memoire.billing WHERE account=$1 AND customer IS NOT NULL",
);
const SYNC: Statement = Statement::new(
    "memoire.billing.sync",
    "UPDATE memoire.billing",
    "UPDATE memoire.billing SET paid=$2,status=$3,valid_until=$4 WHERE customer=$1",
);
const KNOWN: Statement = Statement::new(
    "memoire.billing.known",
    "SELECT memoire.billing",
    "SELECT account FROM memoire.billing WHERE customer=$1",
);
const GRANT:Statement=Statement::new("memoire.billing.grant","INSERT memoire.billing",
    "WITH changed AS (
       INSERT INTO memoire.billing(account,complimentary)
       SELECT $1,$2 FROM merezha_identity.users WHERE 'usr_'||replace(id::text,'-','')=$1 AND email_verified_at IS NOT NULL
       ON CONFLICT(account) DO UPDATE SET complimentary=excluded.complimentary RETURNING account)
     INSERT INTO memoire.billing_grants(account,actor,plan) SELECT account,$3,$2 FROM changed");
const ATTEMPT: Statement = Statement::new("memoire.billing.attempt","INSERT memoire.discount_attempts",
    "INSERT INTO memoire.discount_attempts AS d (fingerprint,generation) VALUES ($1,$2)
     ON CONFLICT(fingerprint) DO UPDATE SET generation=d.generation+excluded.generation RETURNING generation");

const LOCK: Statement = Statement::new(
    "memoire.billing.lock",
    "SELECT memoire.billing",
    "SELECT pg_advisory_xact_lock(hashtextextended($1, 7273))",
);

pub const STATEMENTS: &[Statement] = &[
    TEAM, ACCOUNT, SEARCH, EXISTS, CUSTOMER, FIND, SYNC, KNOWN, GRANT, ATTEMPT, LOCK,
];
macro_rules! run {
    ($db:expr, |$tx:ident, $store:ident| $body:expr) => {{
        let $store = $db.clone();
        $db.transaction(Instant::now() + Duration::from_secs(15), move |$tx| {
            Box::pin(async move { $body })
        })
        .await
    }};
}
fn account(row: &Row) -> Account {
    let plan = |n: usize| match row.get::<_, &str>(n) {
        "ultra" => Plan::Ultra,
        "pro" => Plan::Pro,
        _ => Plan::Free,
    };
    Account {
        id: row.get(0),
        customer: row.get(1),
        status: row.get(2),
        paid: plan(3),
        complimentary: plan(4),
        active: row.get(5),
    }
}

pub async fn load(db: &Database, key: &str, by_team: bool) -> Result<Account, Failure> {
    let key = key.to_owned();
    run!(db, |tx, store| {
        let row = store
            .query_one(tx, if by_team { &TEAM } else { &ACCOUNT }, &[&key])
            .await
            .map_err(|e| classify(&e))?;
        Ok(account(&row))
    })
}

// Hold the account lock through the catalog commit. A fresh snapshot after
// acquiring it sees every prior accepted create, even on a different team.
pub async fn create(
    db: Database,
    catalog: Catalog,
    team: String,
    mut payload: Value,
) -> Result<Receipt, Failure> {
    let owner = load(&db, &team, true).await?.id;
    let caller = System::new(&team)?;
    payload["hosted"] = Value::Bool(true);
    // The catalog append uses a second connection. Keep a pool slot free and
    // retain the lock if the HTTP caller disconnects during that append.
    static ADMISSION: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
    let _guard = ADMISSION.lock().await;
    run!(db, |tx, store| {
        store
            .query_one(tx, &LOCK, &[&owner])
            .await
            .map_err(|e| classify(&e))?;
        let row = store
            .query_one(tx, &TEAM, &[&team])
            .await
            .map_err(|e| classify(&e))?;
        let a = account(&row);
        if a.id != owner {
            return Err(Failure::transient("overloaded"));
        }
        if a.plan().databases().is_some_and(|n| a.active >= n) {
            let name = payload["name"]
                .as_str()
                .ok_or_else(|| Failure::permanent("validation_failed"))?;
            if store
                .query_opt(tx, &EXISTS, &[&team, &name])
                .await
                .map_err(|e| classify(&e))?
                .is_some_and(|row| row.get::<_, bool>(0))
            {
                return Err(Failure::conflict("database_exists"));
            }
            return Err(Failure::permanent("database_limit"));
        }
        catalog.command(caller, "CreateDatabase", payload).await
    })
}
pub async fn search(
    db: &Database,
    q: String,
    after: String,
) -> Result<Vec<(Account, String)>, Failure> {
    run!(db, |tx, store| {
        let rows = store
            .query(tx, &SEARCH, &[&q, &after])
            .await
            .map_err(|e| classify(&e))?;
        Ok(rows.iter().map(|r| (account(r), r.get(6))).collect())
    })
}
pub async fn grant(db: &Database, id: String, actor: String, plan: Plan) -> Result<(), Failure> {
    run!(db, |tx, store| {
        let n = store
            .execute(tx, &GRANT, &[&id, &plan.name(), &actor])
            .await
            .map_err(|e| classify(&e))?;
        if n == 0 {
            return Err(Failure::permanent("not_found"));
        }
        Ok(())
    })
}
pub async fn bind(db: &Database, id: String, customer: String) -> Result<String, Failure> {
    run!(db, |tx, store| {
        let row = store
            .query_one(tx, &CUSTOMER, &[&id, &customer])
            .await
            .map_err(|e| classify(&e))?;
        Ok(row.get(0))
    })
}
pub async fn lookup(db: &Database, customer: String) -> Result<Option<String>, Failure> {
    run!(db, |tx, store| {
        let rows = store
            .query(tx, &KNOWN, &[&customer])
            .await
            .map_err(|e| classify(&e))?;
        Ok(rows.first().map(|r| r.get(0)))
    })
}
pub async fn sync(
    db: &Database,
    customer: String,
    plan: Plan,
    status: Option<String>,
    until: Option<i64>,
) -> Result<(), Failure> {
    run!(db, |tx, store| {
        store
            .execute(tx, &SYNC, &[&customer, &plan.name(), &status, &until])
            .await
            .map_err(|e| classify(&e))?;
        Ok(())
    })
}

/// Only advance when Stripe definitively refused a promotion. Unknown
/// results keep the same keys across retries and gateway restarts.
pub async fn discount_generation(
    db: &Database,
    fingerprint: &str,
    advance: bool,
) -> Result<i64, Failure> {
    let key = fingerprint.to_owned();
    run!(db, |tx, store| {
        let row = store
            .query_one(tx, &ATTEMPT, &[&key, &i64::from(advance)])
            .await
            .map_err(|e| classify(&e))?;
        Ok(row.get(0))
    })
}

pub async fn customer(db: &Database, id: String) -> Result<Option<String>, Failure> {
    run!(db, |tx, store| {
        Ok(store
            .query_opt(tx, &FIND, &[&id])
            .await
            .map_err(|e| classify(&e))?
            .map(|row| row.get(0)))
    })
}
