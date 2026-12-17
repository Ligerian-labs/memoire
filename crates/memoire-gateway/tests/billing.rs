//! Hosted account limits through a real gateway and PostgreSQL.
mod common;
use common::*;
use serde_json::{Value, json};

const HOSTED: &str = r#"data_dir = "data"
billing = true"#;
fn call(
    g: &Gateway,
    user: &Member,
    team: &str,
    method: &str,
    path: &str,
    body: Option<Value>,
) -> (u16, Value) {
    g.request(
        method,
        &format!("/v1/memoire{path}"),
        &[
            ("authorization", &user.bearer()),
            ("merezha-organization", team),
        ],
        body.as_ref(),
    )
}
fn create(g: &Gateway, user: &Member, team: &str, kind: &str) -> (u16, Value) {
    call(
        g,
        user,
        team,
        "POST",
        "/databases",
        Some(json!({"name":"memory","kind":kind})),
    )
}
#[test]
fn free_is_pooled_across_teams_and_resists_races() {
    let Some(db) = database() else { return };
    let dir = tempfile::tempdir().unwrap();
    let g = Gateway::start(&config(dir.path(), HOSTED), &db);
    let user = register(&g, "free@memoire.test");
    let a = create_team(&g, &user, "alice");
    let b = create_team(&g, &user, "bob");
    let (x, y) = std::thread::scope(|s| {
        let p = s.spawn(|| create(&g, &user, &a, "burstable"));
        let q = create(&g, &user, &b, "persistent");
        (p.join().unwrap(), q)
    });
    let (first, second, failed) = if x.0 == 201 { (&a, &b, y) } else { (&b, &a, x) };
    assert_eq!(failed.1["error"]["code"], "database_limit", "{failed:?}");
    let duplicate = create(&g, &user, first, "persistent");
    assert_eq!(duplicate.0, 409, "{duplicate:?}");
    assert_eq!(duplicate.1["error"]["code"], "database_exists");
    assert_eq!(
        call(&g, &user, first, "DELETE", "/databases/memory", None).0,
        204
    );
    assert_eq!(create(&g, &user, second, "persistent").0, 201);
    let other = register(&g, "other@memoire.test");
    let independent = create_team(&g, &other, "other");
    assert_eq!(create(&g, &other, &independent, "persistent").0, 201);
}
#[test]
fn free_stops_growth_and_preserves_reads() {
    let Some(db) = database() else { return };
    let dir = tempfile::tempdir().unwrap();
    let g = Gateway::start(&config(dir.path(), HOSTED), &db);
    let u = register(&g, "size@memoire.test");
    let t = create_team(&g, &u, "size");
    assert_eq!(create(&g, &u, &t, "persistent").0, 201);
    let query = |mode: &str, sql: &str| {
        call(
            &g,
            &u,
            &t,
            "POST",
            "/databases/memory/query",
            Some(json!({"mode":mode,"statements":[{"sql":sql}]})),
        )
    };
    assert_eq!(query("write", "CREATE TABLE blobs(x)").0, 200);
    let insert = || query("write", "INSERT INTO blobs VALUES (zeroblob(11000000))");
    assert_eq!(insert().0, 200);
    assert_eq!(insert().0, 200);
    let (status, error) = insert();
    assert_eq!(status, 413, "{error}");
    assert_eq!(error["error"]["code"], "database_too_large");
    assert_eq!(query("read", "SELECT count(*) FROM blobs").0, 200);
}
#[test]
fn billing_and_admin_are_separate() {
    let Some(db) = database() else { return };
    let dir = tempfile::tempdir().unwrap();
    let g = Gateway::start(&config(dir.path(), HOSTED), &db);
    let u = register(&g, "billing@memoire.test");
    let t = create_team(&g, &u, "billing");
    let (status, summary) = call(&g, &u, &t, "GET", "/billing", None);
    assert_eq!(status, 200, "{summary}");
    assert_eq!(summary["plan"], "free");
    assert_eq!(summary["context"], false);
    assert_eq!(summary["admin"], false);
    assert_eq!(summary["max_bytes"], 30 << 20);
    assert_eq!(call(&g, &u, &t, "GET", "/admin/accounts", None).0, 403);
    assert_eq!(
        call(&g, &u, &t, "POST", "/admin/discounts", Some(json!({}))).0,
        403
    );
    assert_eq!(
        g.request("POST", "/v1/memoire/billing/webhook", &[], Some(&json!({})))
            .0,
        400
    );
}

#[test]
fn admin_grants_are_reversible_and_never_granted_to_keys() {
    let Some(db) = database() else { return };
    let dir = tempfile::tempdir().unwrap();
    let g = Gateway::start(&config(dir.path(), HOSTED), &db);
    let u = register(&g, "operator@memoire.test");
    let t = create_team(&g, &u, "operator");
    let (_, key) = api_key(&g, &u, &t, &["memoire.databases.read"], None);
    let user = register(&g, "client@memoire.test");
    let team = create_team(&g, &user, "client");
    drop(g);
    let g = Gateway::start(
        &config(
            dir.path(),
            &format!("{HOSTED}\nbilling_admins = \"{}\"", u.user),
        ),
        &db,
    );
    let admin = |method: &str, path: &str, data| call(&g, &u, &t, method, path, data);
    let (status, result) = admin("GET", "/admin/accounts?q=client", None);
    assert_eq!(status, 200, "{result}");
    assert_eq!(result["items"][0]["id"], user.user);
    let token = key["key"].as_str().unwrap();
    assert_eq!(
        g.request(
            "GET",
            "/v1/memoire/admin/accounts",
            &[
                ("authorization", &format!("Bearer {token}")),
                ("merezha-organization", &t)
            ],
            None
        )
        .0,
        403
    );
    let grant = |plan: &str| {
        let (status, v) = admin(
            "POST",
            &format!("/admin/accounts/{}/grant", user.user),
            Some(json!({"plan":plan})),
        );
        assert_eq!(status, 204, "{v}");
    };
    let operate = |path: &str, data| call(&g, &user, &team, "POST", path, Some(data));
    grant("pro");
    let make = |i| {
        operate(
            "/databases",
            json!({"name":format!("db-{i}"),"kind":"persistent"}),
        )
    };
    for i in 0..5 {
        assert_eq!(make(i).0, 201);
    }
    assert_eq!(make(5).0, 422);
    let context = || call(&g, &user, &team, "GET", "/billing/context", None).1["context"].clone();
    assert_eq!(context(), false);
    grant("ultra");
    assert_eq!(context(), true);
    assert_eq!(make(5).0, 201);
    let write = || {
        operate(
            "/databases/db-0/query",
            json!({"mode":"write","statements":[{"sql":"CREATE TABLE IF NOT EXISTS notes(x)"}]}),
        )
    };
    assert_eq!(write().0, 200);
    grant("free");
    assert_eq!(context(), false);
    assert_eq!(write().1["error"]["code"], "database_limit");
    assert_eq!(operate("/databases/db-0/memory/init", json!({})).0, 422);
    assert_eq!(
        operate(
            "/databases/db-0/query",
            json!({"mode":"read","statements":[{"sql":"SELECT * FROM notes"}]})
        )
        .0,
        200
    );
    for i in 1..6 {
        assert_eq!(
            call(
                &g,
                &user,
                &team,
                "DELETE",
                &format!("/databases/db-{i}"),
                None
            )
            .0,
            204
        );
    }
    assert_eq!(write().0, 200);
}

#[test]
fn existing_oversized_database_survives_and_writer_observes_plan_changes() {
    let Some(db) = database() else { return };
    let dir = tempfile::tempdir().unwrap();
    let g = Gateway::start(&config(dir.path(), r#"data_dir = "data""#), &db);
    let u = register(&g, "existing@memoire.test");
    let t = create_team(&g, &u, "existing");
    assert_eq!(create(&g, &u, &t, "persistent").0, 201);
    let query = |g: &Gateway, sql: &str| {
        call(
            g,
            &u,
            &t,
            "POST",
            "/databases/memory/query",
            Some(json!({"mode":"write","statements":[{"sql":sql}]})),
        )
    };
    assert_eq!(query(&g, "CREATE TABLE stuff(x)").0, 200);
    for _ in 0..3 {
        assert_eq!(
            query(&g, "INSERT INTO stuff VALUES (zeroblob(11000000))").0,
            200
        );
    }
    drop(g);
    let g = Gateway::start(
        &config(
            dir.path(),
            &format!("{HOSTED}\nbilling_admins = \"{}\"", u.user),
        ),
        &db,
    );
    let write = || query(&g, "UPDATE stuff SET x=x");
    assert_eq!(write().0, 413);
    let grant = |plan: &str| {
        call(
            &g,
            &u,
            &t,
            "POST",
            &format!("/admin/accounts/{}/grant", u.user),
            Some(json!({"plan":plan})),
        )
    };
    assert_eq!(grant("pro").0, 204);
    assert_eq!(write().0, 200);
    assert_eq!(grant("free").0, 204);
    assert_eq!(write().0, 413);
    let auth = u.bearer();
    let headers = [
        ("authorization", auth.as_str()),
        ("merezha-organization", t.as_str()),
    ];
    let (status, _, bytes) = g.raw("GET", "/v1/memoire/databases/memory/export", &headers, None);
    assert_eq!(status, 200);
    assert!(bytes.len() > 30 << 20);
    assert_eq!(call(&g, &u, &t, "DELETE", "/databases/memory", None).0, 204);
    assert_eq!(create(&g, &u, &t, "persistent").0, 201);
    let import = || {
        g.raw(
            "PUT",
            "/v1/memoire/databases/memory/import",
            &headers,
            Some(("application/vnd.sqlite3", &bytes)),
        )
        .0
    };
    assert_eq!(import(), 413);
    assert_eq!(grant("pro").0, 204);
    assert_eq!(import(), 200);
}
