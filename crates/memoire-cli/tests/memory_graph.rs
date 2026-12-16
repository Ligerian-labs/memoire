//! `memoire memory link`, `unlink` and `graph` against the in-process
//! gateway (`support::fake`), which serves the memory graph routes by
//! running the engine on real SQLite, as it serves the memory routes.
//!
//! As `memory.rs`, the suite runs twice with the same assertions: here
//! through the memory API, and in `memory_graph_sql.rs`, which includes
//! this file, through the SQL fallback. [`SQL_PATH`] tells which.
mod support;

use serde_json::{Value, json};
use std::path::Path;
use support::{
    Memoire, Run,
    fake::{Fake, MEMBER_KEY, TEAM},
};

/// Whether this run of the suite takes the SQL path: the
/// `memory_graph_sql` target, which includes this file as a module.
const SQL_PATH: bool = module_path!().len() > "memory_graph".len();

/// The file two memories cite, and its node.
const FILE: &str = "crates/gateway/src/snapshot.rs";
const CITED: &str = "ref:crates/gateway/src/snapshot.rs";

/// A CLI with a private configuration, on this run's path.
fn memoire() -> Memoire {
    Memoire::new().env("MEMOIRE_MEMORY_SQL", if SQL_PATH { "1" } else { "0" })
}

/// A CLI logged in with `key`, run in `dir` as agent `name` in `session`.
fn agent_with(fake: &Fake, dir: &Path, key: &str, name: &str, session: &str) -> Memoire {
    let memoire = memoire()
        .dir(dir)
        .env("MEMOIRE_AGENT", name)
        .env("MEMOIRE_SESSION", session);
    memoire
        .run(&["login", "--server", &fake.url], &format!("{key}\n"))
        .ok();
    memoire
}

fn agent(fake: &Fake, dir: &Path, name: &str, session: &str) -> Memoire {
    agent_with(fake, dir, MEMBER_KEY, name, session)
}

/// A fake with a store, a working directory outside any git checkout, and
/// an agent in it.
fn world() -> (Fake, tempfile::TempDir, Memoire) {
    let (fake, dir) = (Fake::start(), tempfile::tempdir().unwrap());
    let a = agent(&fake, dir.path(), "agent-a", "s-1");
    ok(&a, &["memory", "init"]);
    (fake, dir, a)
}

fn with_json<'a>(args: &[&'a str]) -> Vec<&'a str> {
    let mut args = args.to_vec();
    args.push("--json");
    args
}

/// Runs `memoire ARGS --json`, which must succeed; its JSON.
fn ok(memoire: &Memoire, args: &[&str]) -> Value {
    memoire.run(&with_json(args), "").ok().json()
}

/// Runs `memoire ARGS`, which must succeed; what it printed.
fn text(memoire: &Memoire, args: &[&str]) -> String {
    memoire.run(args, "").ok().stdout
}

/// Runs `memoire ARGS --json`, which must fail with `code`; its error
/// object.
fn refused(memoire: &Memoire, args: &[&str], code: i32) -> Value {
    let run = memoire.run(&with_json(args), "");
    assert_eq!(
        run.code, code,
        "stdout: {}\nstderr: {}",
        run.stdout, run.stderr
    );
    assert_eq!(run.stdout, "", "a failure prints nothing on stdout");
    run.error()["error"].clone()
}

/// `memory remember --title TITLE EXTRA…`; the memory's id.
fn remember(memoire: &Memoire, title: &str, extra: &[&str]) -> String {
    let mut args = vec!["memory", "remember", "--title", title];
    args.extend_from_slice(extra);
    ok(memoire, &args)["id"].as_str().unwrap().to_owned()
}

fn count(fake: &Fake, sql: &str) -> i64 {
    rusqlite::Connection::open(fake.database_path("memory"))
        .unwrap()
        .query_row(sql, [], |r| r.get(0))
        .unwrap()
}

fn edges(fake: &Fake, origin: &str) -> i64 {
    count(
        fake,
        &format!("SELECT count(*) FROM memoire_memory_edges WHERE origin = '{origin}'"),
    )
}

fn git(dir: &Path, args: &[&str]) {
    let status = std::process::Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(args)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_SYSTEM", "/dev/null")
        .status()
        .unwrap();
    assert!(status.success(), "git {args:?}");
}

/// A checkout of `git@github.com:Acme/Widgets.git`.
fn checkout() -> tempfile::TempDir {
    checkout_of("git@github.com:Acme/Widgets.git")
}

/// A checkout whose `origin` is `remote`.
fn checkout_of(remote: &str) -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    git(dir.path(), &["init", "-q"]);
    git(dir.path(), &["remote", "add", "origin", remote]);
    dir
}

/// The requests the fake served on the memory route ending in `suffix`.
fn served(fake: &Fake, method: &str, suffix: &str) -> Vec<support::fake::Seen> {
    fake.requests()
        .into_iter()
        .filter(|r| r.method == method && r.path.ends_with(suffix))
        .collect()
}

/// Write batches the fake has run over the query route.
fn write_queries(fake: &Fake) -> usize {
    fake.requests()
        .iter()
        .filter(|r| {
            r.path.ends_with("/query")
                && serde_json::from_slice::<Value>(&r.body).is_ok_and(|b| b["mode"] == "write")
        })
        .count()
}

/// The ids of a subgraph's or a path's nodes, in order.
fn ids(graph: &Value) -> Vec<&str> {
    graph["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .map(|n| n["id"].as_str().unwrap())
        .collect()
}

/// The edges of a subgraph or a path as `(src, relation, dst, origin)`.
fn links(graph: &Value) -> Vec<(&str, &str, &str, &str)> {
    graph["edges"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| {
            let field = |name: &str| e[name].as_str().unwrap();
            (
                field("src"),
                field("relation"),
                field("dst"),
                field("origin"),
            )
        })
        .collect()
}

/// A memory id the store does not hold.
const MISSING: &str = "mem_01JD0Q7ZQ5Y8W1N3K4M5P6R7S8";

/// Two memories that cite [`FILE`] and carry the tag `backup`: a pitfall,
/// then a fact whose body names the pitfall.
fn two_about_restores(a: &Memoire) -> (String, String) {
    let first = remember(
        a,
        "A restore replaces the database file",
        &[
            "--kind",
            "pitfall",
            "--tag",
            "backup",
            "--evidence",
            &format!("{FILE}:59"),
        ],
    );
    let second = remember(
        a,
        "Restores wait for readers to finish",
        &["--tag", "backup", "--evidence", FILE],
    );
    (first, second)
}

#[test]
fn remember_declares_links_with_the_memory() {
    let (fake, _dir, a) = world();
    let base = remember(&a, "Deploys go through the bastion", &[]);
    let lower = format!("mem_{}", base[4..].to_lowercase());
    let linked = remember(
        &a,
        "The bastion needs the VPN",
        &[
            "--link",
            &format!("depends_on={lower}"),
            "--link",
            "about=ent:bastion",
            "--link",
            "runs-on=tag:network",
        ],
    );
    let around = ok(&a, &["memory", "graph", "explain", &linked]);
    let mut found = links(&around);
    found.sort_unstable();
    assert_eq!(
        found,
        [
            (linked.as_str(), "about", "ent:bastion", "declared"),
            (linked.as_str(), "depends_on", base.as_str(), "declared"),
            (linked.as_str(), "runs-on", "tag:network", "declared"),
        ]
    );
    if !SQL_PATH {
        let sent = served(&fake, "POST", "/memory/memories");
        let body: Value = serde_json::from_slice(&sent.last().unwrap().body).unwrap();
        assert_eq!(
            body["links"],
            json!([{"to": base, "relation": "depends_on"},
                   {"to": "ent:bastion", "relation": "about"},
                   {"to": "tag:network", "relation": "runs-on"}])
        );
    }

    // A link that is no link is a usage error; one to nothing is not found.
    let memories = count(&fake, "SELECT count(*) FROM memoire_memory_memories");
    let requests = fake.requests().len();
    for bad in [
        "depends_on",
        "Depends=tag:network",
        "about=network",
        "about=mem_x",
    ] {
        let error = refused(
            &a,
            &[
                "memory",
                "remember",
                "--title",
                "Never stored",
                "--link",
                bad,
            ],
            2,
        );
        assert_eq!(error["code"], "invalid_usage", "{bad}");
    }
    assert_eq!(fake.requests().len(), requests);
    let error = refused(
        &a,
        &[
            "memory",
            "remember",
            "--title",
            "Never stored",
            "--link",
            &format!("depends_on={MISSING}"),
        ],
        5,
    );
    assert_eq!(error["code"], "memory_not_found");
    let error = refused(
        &a,
        &[
            "memory",
            "remember",
            "--title",
            "Never stored",
            "--link",
            "about=g:app:none",
        ],
        5,
    );
    assert_eq!(
        (&error["code"], &error["node"]),
        (&json!("memory_node_not_found"), &json!("g:app:none"))
    );
    // At most 12, refused before anything is sent.
    let requests = fake.requests().len();
    let many: Vec<String> = (0..13).map(|i| format!("about=tag:t{i}")).collect();
    let mut args = vec!["memory", "remember", "--title", "Never stored"];
    for link in &many {
        args.extend_from_slice(&["--link", link]);
    }
    let error = refused(&a, &args, 7);
    assert_eq!(
        (&error["code"], &error["field"], &error["limit"]),
        (&json!("memory_too_large"), &json!("links"), &json!(12))
    );
    assert_eq!(fake.requests().len(), requests);
    assert_eq!(
        count(&fake, "SELECT count(*) FROM memoire_memory_memories"),
        memories
    );
}

/// `memory link ID TO --relation about`.
fn link_args<'a>(id: &'a str, to: &'a str) -> Vec<&'a str> {
    vec!["memory", "link", id, to, "--relation", "about"]
}

#[test]
fn link_and_unlink_declare_edges_and_take_them_back() {
    let (fake, dir, a) = world();
    let from = remember(&a, "The bastion needs the VPN", &[]);
    let to = remember(&a, "Deploys go through the bastion", &[]);

    let run = a
        .run(
            &[
                "memory",
                "link",
                &from,
                &to,
                "--relation",
                "depends_on",
                "--note",
                "  measured in staging ",
            ],
            "",
        )
        .ok();
    assert_eq!(
        run.stdout,
        format!("Linked {from} -depends_on-> {to}  # measured in staging\n")
    );
    // The same pair and relation again: the note is replaced.
    let edge = ok(
        &a,
        &[
            "memory",
            "link",
            &from,
            &format!("mem_{}", to[4..].to_lowercase()),
            "--relation",
            "depends_on",
            "--note",
            "measured twice",
        ],
    );
    assert_eq!(
        edge,
        json!({"src": from, "dst": to, "relation": "depends_on", "origin": "declared",
               "score": 1.0, "confidence": null, "graph": null, "note": "measured twice"})
    );
    assert_eq!(edges(&fake, "declared"), 1);
    // To a node, which the link makes; without a note.
    let edge = ok(
        &a,
        &[
            "memory",
            "link",
            &from,
            "tag:network",
            "--relation",
            "about",
        ],
    );
    assert_eq!(
        (&edge["dst"], &edge["note"]),
        (&json!("tag:network"), &Value::Null)
    );
    ok(
        &a,
        &[
            "memory",
            "link",
            &from,
            "tag:network",
            "--relation",
            "runs-on",
        ],
    );
    assert_eq!(edges(&fake, "declared"), 3);
    let log = ok(&a, &["memory", "log", "--limit", "1"]);
    assert_eq!(
        (&log["events"][0]["verb"], &log["events"][0]["summary"]),
        (&json!("link"), &json!("runs-on tag:network"))
    );

    // What is not there.
    let (link, source) = (link_args, from.as_str());
    let error = refused(&a, &link(MISSING, source), 5);
    assert_eq!(
        (&error["code"], &error["id"]),
        (&json!("memory_not_found"), &json!(MISSING))
    );
    let error = refused(&a, &link(source, MISSING), 5);
    assert_eq!(error["code"], "memory_not_found");
    let error = refused(&a, &link(source, "g:app:snapshot_restore"), 5);
    assert_eq!(
        (&error["code"], &error["node"]),
        (
            &json!("memory_node_not_found"),
            &json!("g:app:snapshot_restore")
        )
    );
    assert!(
        error["message"]
            .as_str()
            .unwrap()
            .contains("g:app:snapshot_restore"),
        "{error}"
    );
    let error = refused(&a, &["memory", "unlink", MISSING, "tag:network"], 5);
    assert_eq!(error["code"], "memory_not_found");
    // Malformed input never reaches the gateway.
    let requests = fake.requests().len();
    for bad in [
        link(source, "network"),
        link("mem_x", "tag:network"),
        vec![
            "memory",
            "link",
            source,
            "tag:network",
            "--relation",
            "Not A Slug",
        ],
        vec!["memory", "link", source, "tag:network"],
        vec!["memory", "unlink", source, "tag:Network"],
    ] {
        assert_eq!(refused(&a, &bad, 2)["code"], "invalid_usage", "{bad:?}");
    }
    let error = refused(&a, &link(source, source), 2);
    assert_eq!(error["code"], "invalid_argument");
    let long = "n".repeat(241);
    let error = refused(
        &a,
        &[
            "memory",
            "link",
            &from,
            "tag:network",
            "--relation",
            "about",
            "--note",
            &long,
        ],
        7,
    );
    assert_eq!(error["code"], "memory_too_large");
    assert_eq!(fake.requests().len(), requests);

    // A key that only reads declares and removes nothing.
    fake.add_key_as(
        "mzk_fake_reader_key",
        "key_fake_reader",
        Some(TEAM),
        &["memoire.databases.read", "memoire.memory.read"],
    );
    let reader = agent_with(&fake, dir.path(), "mzk_fake_reader_key", "reader", "r-1");
    let error = refused(
        &reader,
        &["memory", "link", &from, "tag:secret", "--relation", "about"],
        4,
    );
    assert_eq!(error["code"], "unauthorized");
    let error = refused(&reader, &["memory", "unlink", &from, "tag:network"], 4);
    assert_eq!(error["code"], "unauthorized");
    assert_eq!(edges(&fake, "declared"), 3);
    // It reads the graph.
    assert_eq!(
        ok(&reader, &["memory", "graph", "status"])["declared"],
        json!(3)
    );

    // One relation, then every declared link to the node.
    assert_eq!(
        ok(
            &a,
            &[
                "memory",
                "unlink",
                &from,
                "tag:network",
                "--relation",
                "about"
            ]
        ),
        json!({"removed": 1})
    );
    assert_eq!(
        text(&a, &["memory", "unlink", &from, "tag:network"]),
        "Removed 1 link\n"
    );
    assert_eq!(
        text(&a, &["memory", "unlink", &from, "tag:network"]),
        "Removed 0 links\n"
    );
    assert_eq!(
        ok(&a, &["memory", "unlink", &from, &to]),
        json!({"removed": 1})
    );
    assert_eq!(edges(&fake, "declared"), 0);
    // The node no edge ends on went with them.
    assert_eq!(
        count(
            &fake,
            "SELECT count(*) FROM memoire_memory_nodes WHERE id = 'tag:network'"
        ),
        0
    );
}

#[test]
fn explain_prints_a_neighbourhood_within_a_budget() {
    let (_fake, _dir, a) = world();
    let (first, second) = two_about_restores(&a);
    ok(
        &a,
        &[
            "memory",
            "link",
            &second,
            &first,
            "--relation",
            "elaborates",
            "--note",
            "the wait is why it is safe",
        ],
    );

    let near = ok(&a, &["memory", "graph", "explain", &first]);
    assert_eq!(near["seeds"], json!([first]));
    assert_eq!(near["truncated"], false);
    assert_eq!(ids(&near), [&first, &second, CITED, "tag:backup"]);
    assert_eq!(
        near["nodes"][0],
        json!({"id": first, "sort": "memory", "label": "A restore replaces the database file",
               "kind": "pitfall", "status": "inferred", "scope": "global", "depth": 0})
    );
    assert_eq!(
        near["nodes"][2],
        json!({"id": CITED, "sort": "ref", "label": FILE, "depth": 1})
    );
    assert_eq!(
        near["edges"][0],
        json!({"src": second, "dst": first, "relation": "elaborates", "origin": "declared",
               "score": 1.0, "note": "the wait is why it is safe"})
    );
    assert_eq!(
        text(&a, &["memory", "graph", "explain", &first]),
        format!(
            "Memories of global:\n\
             1* {first} pitfall inferred A restore replaces the database file\n\
             2  {second} fact inferred Restores wait for readers to finish\n\
             3  {CITED}\n\
             4  tag:backup\n\
             2 -elaborates-> 1  # the wait is why it is safe\n\
             1 -cites-> 3\n\
             1 -tagged-> 4\n"
        )
    );
    // Two hops reach what the neighbours link to; the node may be named by
    // the words of its label.
    let far = text(
        &a,
        &[
            "memory",
            "graph",
            "explain",
            "the snapshot.rs file",
            "--depth",
            "2",
        ],
    );
    assert!(
        far.starts_with(&format!("Memories of global:\n1* {CITED}\n")),
        "{far}"
    );
    assert!(far.contains(" tag:backup\n"), "{far}");

    // A budget too small for the neighbours says so.
    let tight = ok(
        &a,
        &["memory", "graph", "explain", &first, "--budget", "45"],
    );
    assert_eq!(tight["truncated"], true);
    assert!(ids(&tight).len() < 4, "{tight}");
    let tight = text(
        &a,
        &["memory", "graph", "explain", &first, "--budget", "45"],
    );
    let last = tight.lines().last().unwrap();
    assert!(
        last.starts_with("Truncated:") && last.contains("--budget"),
        "{tight}"
    );

    // What is not there, and what is out of range.
    let error = refused(&a, &["memory", "graph", "explain", "tag:none"], 5);
    assert_eq!(
        (&error["code"], &error["node"]),
        (&json!("memory_node_not_found"), &json!("tag:none"))
    );
    let error = refused(&a, &["memory", "graph", "explain", MISSING], 5);
    assert_eq!(error["code"], "memory_not_found");
    for bad in [
        &["--depth", "5"][..],
        &["--depth", "0"],
        &["--budget", "50001"],
    ] {
        let mut args = vec!["memory", "graph", "explain", first.as_str()];
        args.extend_from_slice(bad);
        assert_eq!(refused(&a, &args, 2)["code"], "invalid_usage", "{bad:?}");
    }
}

#[test]
fn query_searches_the_project_and_global_unless_told() {
    let fake = Fake::start();
    let (inside_dir, outside_dir) = (checkout(), tempfile::tempdir().unwrap());
    let inside = agent(&fake, inside_dir.path(), "agent-a", "s-1");
    let outside = agent(&fake, outside_dir.path(), "agent-b", "s-2");
    ok(&inside, &["memory", "init"]);
    let project = "project:github.com/acme/widgets";
    let (first, second) = two_about_restores(&inside);
    let global = remember(&outside, "Restore drills happen monthly", &[]);
    let client = remember(
        &outside,
        "A restore needs the client's approval",
        &["--scope", "client:acme"],
    );
    let scopes_sent = || {
        let sent = served(&fake, "GET", "/memory/graph/query");
        let query = sent.last().unwrap().query.clone().unwrap();
        query.matches("scope=").count()
    };

    // In the checkout: its project's memories and the global ones.
    let found = ok(&inside, &["memory", "graph", "query", "restore"]);
    let mut seeds: Vec<&str> = found["seeds"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| s.as_str().unwrap())
        .collect();
    seeds.sort_unstable();
    let mut expected = [first.as_str(), second.as_str(), global.as_str()];
    expected.sort_unstable();
    assert_eq!(seeds, expected);
    assert!(ids(&found).contains(&CITED) && ids(&found).contains(&"tag:backup"));
    assert!(!ids(&found).contains(&client.as_str()));
    assert_eq!(found["nodes"][0]["depth"], 0);
    if !SQL_PATH {
        assert_eq!(scopes_sent(), 2);
    }
    let run = inside
        .run(&["memory", "graph", "query", "restore"], "")
        .ok();
    assert_eq!(run.stderr, format!("Searched {project}, global.\n"));
    let lines: Vec<&str> = run.stdout.lines().collect();
    // The three seeds, starred, then what they link to, then the edges.
    assert!(
        lines[..3]
            .iter()
            .enumerate()
            .all(|(i, line)| line.starts_with(&format!("{}* mem_", i + 1))),
        "{}",
        run.stdout
    );
    assert!(
        lines[..3].iter().any(|line| line.ends_with(&format!(
            "* {first} pitfall inferred [{project}] A restore replaces the database file"
        ))),
        "{}",
        run.stdout
    );
    assert!(
        lines.contains(&format!("4  {CITED}").as_str()),
        "{}",
        run.stdout
    );
    assert!(
        lines.iter().any(|line| line.ends_with("-cites-> 4")),
        "{}",
        run.stdout
    );

    // Outside any checkout: the global ones alone.
    let found = ok(&outside, &["memory", "graph", "query", "restore"]);
    assert_eq!(found["seeds"], json!([global]));
    assert_eq!(ids(&found), [&global]);
    if !SQL_PATH {
        assert_eq!(scopes_sent(), 1);
    }
    let run = outside
        .run(&["memory", "graph", "query", "restore"], "")
        .ok();
    assert_eq!(run.stderr, "Searched global.\n");

    // The scopes asked for, or every one.
    let found = ok(
        &outside,
        &[
            "memory",
            "graph",
            "query",
            "restore",
            "--scope",
            "client:acme",
        ],
    );
    assert_eq!(found["seeds"], json!([client]));
    let found = ok(
        &outside,
        &["memory", "graph", "query", "restore", "--all-scopes"],
    );
    assert_eq!(found["seeds"].as_array().unwrap().len(), 4);
    if !SQL_PATH {
        assert_eq!(scopes_sent(), 0);
    }
    let run = outside
        .run(&["memory", "graph", "query", "restore", "--all-scopes"], "")
        .ok();
    assert_eq!(run.stderr, "Searched every scope.\n");
    let found = ok(
        &outside,
        &[
            "memory",
            "graph",
            "query",
            "restore",
            "--all-scopes",
            "--seeds",
            "1",
            "--depth",
            "1",
        ],
    );
    assert_eq!(found["seeds"].as_array().unwrap().len(), 1);

    // A small budget keeps the seeds and says what it left out.
    let tight = ok(
        &inside,
        &["memory", "graph", "query", "restore", "--budget", "150"],
    );
    assert_eq!(tight["truncated"], true);
    let tight = text(
        &inside,
        &["memory", "graph", "query", "restore", "--budget", "150"],
    );
    assert!(
        tight.lines().last().unwrap().starts_with("Truncated:"),
        "{tight}"
    );

    // Words that find nothing are an answer; no word is not a query.
    let none = ok(&inside, &["memory", "graph", "query", "zebra"]);
    assert_eq!(
        none,
        json!({"seeds": [], "nodes": [], "edges": [], "truncated": false})
    );
    assert_eq!(
        text(&inside, &["memory", "graph", "query", "zebra"]),
        "No memory or node matches.\n"
    );
    let requests = fake.requests().len();
    let error = refused(&inside, &["memory", "graph", "query", " -- "], 2);
    assert_eq!(error["code"], "invalid_query");
    assert_eq!(fake.requests().len(), requests);
    assert_eq!(
        refused(
            &inside,
            &[
                "memory",
                "graph",
                "query",
                "restore",
                "--all-scopes",
                "--scope",
                "global"
            ],
            2
        )["code"],
        "invalid_usage"
    );
}

#[test]
fn path_shows_the_hops_between_two_nodes() {
    let (_fake, _dir, a) = world();
    let (first, second) = two_about_restores(&a);
    let lonely = remember(&a, "Nothing links here", &[]);

    let path = ok(&a, &["memory", "graph", "path", &first, &second]);
    assert_eq!(path["found"], true);
    // Through the file both cite, never the tag they share.
    assert_eq!(ids(&path), [&first, CITED, &second]);
    assert_eq!(
        links(&path),
        [
            (first.as_str(), "cites", CITED, "derived"),
            (second.as_str(), "cites", CITED, "derived"),
        ]
    );
    assert_eq!(
        text(&a, &["memory", "graph", "path", &first, &second]),
        format!(
            "{first} pitfall inferred [global] A restore replaces the database file\n  \
             -cites-> {CITED}\n  \
             <-cites- {second} fact inferred [global] Restores wait for readers to finish\n"
        )
    );
    // An end may be named by the words of its label.
    assert_eq!(
        text(&a, &["memory", "graph", "path", &second, "snapshot.rs"]),
        format!(
            "{second} fact inferred [global] Restores wait for readers to finish\n  \
             -cites-> {CITED}\n"
        )
    );

    let none = ok(&a, &["memory", "graph", "path", &first, &lonely]);
    assert_eq!(none, json!({"found": false, "nodes": [], "edges": []}));
    assert_eq!(
        text(&a, &["memory", "graph", "path", &first, &lonely]),
        "No path within 6 hops.\n"
    );
    assert_eq!(
        text(
            &a,
            &[
                "memory",
                "graph",
                "path",
                &first,
                &second,
                "--max-depth",
                "1"
            ]
        ),
        "No path within 1 hop.\n"
    );
    let error = refused(&a, &["memory", "graph", "path", &first, "tag:none"], 5);
    assert_eq!(error["code"], "memory_node_not_found");
    assert_eq!(
        refused(
            &a,
            &[
                "memory",
                "graph",
                "path",
                &first,
                &second,
                "--max-depth",
                "9"
            ],
            2
        )["code"],
        "invalid_usage"
    );
}

/// A small graphify `graph.json` of [`FILE`]: the file, a function in it,
/// a node the store refuses, and edges to them.
fn graph_json() -> Value {
    json!({
        "directed": false,
        "multigraph": false,
        "graph": {},
        "nodes": [
            {"id": "snapshot_rs", "label": "snapshot.rs", "file_type": "code",
             "source_file": FILE, "source_location": "L1", "community": 0},
            {"id": "snapshot_restore", "label": "restore()", "file_type": "code",
             "source_file": FILE, "source_location": "L59", "community": 0},
            {"id": "two\nlines", "label": "never stored", "file_type": "code",
             "source_file": FILE},
        ],
        "links": [
            {"source": "snapshot_rs", "target": "snapshot_restore", "relation": "Contains",
             "confidence": "EXTRACTED", "confidence_score": 1.0},
            {"source": "snapshot_restore", "target": "two\nlines", "relation": "calls",
             "confidence": "INFERRED", "confidence_score": 0.6},
        ],
        "hyperedges": [],
    })
}

fn write_json(dir: &Path, name: &str, value: &Value) -> String {
    let path = dir.join(name);
    std::fs::write(&path, value.to_string()).unwrap();
    path.to_str().unwrap().to_owned()
}

#[test]
fn import_keeps_a_graphify_graph_beside_the_memories() {
    let (fake, dir, a) = world();
    let (first, _second) = two_about_restores(&a);
    let file = write_json(dir.path(), "graph.json", &graph_json());

    let imported = ok(&a, &["memory", "graph", "import", &file, "--as", "app"]);
    assert_eq!(
        imported,
        json!({"graph": "app", "nodes": 2, "edges": 1, "located": 2,
               "skipped_nodes": 1, "skipped_edges": 1})
    );
    // A graph that fits is one request, which replaces and connects.
    if !SQL_PATH {
        let sent = served(&fake, "POST", "/memory/graph/import");
        assert_eq!(sent.len(), 1);
        let body: Value = serde_json::from_slice(&sent[0].body).unwrap();
        assert_eq!(
            (&body["graph"], &body["reset"], &body["done"]),
            (&json!("app"), &json!(true), &json!(true))
        );
        assert_eq!(body["agent"], "agent-a");
        assert_eq!(
            body["edges"],
            json!([{"source": "snapshot_rs", "target": "snapshot_restore",
                    "relation": "contains", "confidence": "EXTRACTED", "score": 1.0}])
        );
    }
    // Again, in text: the same graph, not a second copy.
    assert_eq!(
        text(&a, &["memory", "graph", "import", &file, "--as", "app"]),
        "Imported graph app: nodes 2, edges 1, located 2; skipped: nodes 1, edges 1\n"
    );

    let status = ok(&a, &["memory", "graph", "status"]);
    assert_eq!(
        (
            &status["memories"],
            &status["pending"],
            &status["tags"],
            &status["refs"],
            &status["entities"]
        ),
        (&json!(2), &json!(2), &json!(1), &json!(1), &json!(0))
    );
    assert_eq!(
        (
            &status["declared"],
            &status["derived"],
            &status["model"],
            &status["imported"]
        ),
        (&json!(0), &json!(6), &json!(0), &json!(1))
    );
    let graphs = status["graphs"].as_array().unwrap();
    assert_eq!(graphs.len(), 1);
    assert_eq!(
        (&graphs[0]["name"], &graphs[0]["nodes"], &graphs[0]["edges"]),
        (&json!("app"), &json!(2), &json!(1))
    );
    let at = graphs[0]["imported_at"].as_str().unwrap();
    assert_eq!(
        text(&a, &["memory", "graph", "status"]),
        format!(
            "memories  2, pending 2\n\
             nodes     tags 1, refs 1, entities 0\n\
             edges     declared 0, derived 6, model 0, imported 1\n\
             graph     app: nodes 2, edges 1, imported {at}\n"
        )
    );

    // From a memory that cites the file to a function in it.
    let path = ok(
        &a,
        &["memory", "graph", "path", &first, "g:app:snapshot_restore"],
    );
    assert_eq!(
        ids(&path),
        [&first, "g:app:snapshot_rs", "g:app:snapshot_restore"]
    );
    assert_eq!(
        links(&path),
        [
            (first.as_str(), "locates", "g:app:snapshot_rs", "derived"),
            (
                "g:app:snapshot_rs",
                "contains",
                "g:app:snapshot_restore",
                "imported"
            ),
        ]
    );
    assert_eq!(
        text(
            &a,
            &["memory", "graph", "path", &first, "g:app:snapshot_restore"]
        ),
        format!(
            "{first} pitfall inferred [global] A restore replaces the database file\n  \
             -locates-> g:app:snapshot_rs snapshot.rs ({FILE} L1)\n  \
             -contains-> g:app:snapshot_restore restore() ({FILE} L59)\n"
        )
    );
    // An imported node can be linked to, and explained.
    ok(
        &a,
        &[
            "memory",
            "link",
            &first,
            "g:app:snapshot_restore",
            "--relation",
            "about",
        ],
    );
    let around = text(
        &a,
        &["memory", "graph", "explain", "g:app:snapshot_restore"],
    );
    assert!(
        around.starts_with(&format!(
            "1* g:app:snapshot_restore restore() ({FILE} L59)\n"
        )),
        "{around}"
    );

    // Removing it takes its nodes, its edges and the links to its files.
    assert_eq!(
        ok(&a, &["memory", "graph", "remove", "app"]),
        json!({"graph": "app", "removed": true})
    );
    let status = ok(&a, &["memory", "graph", "status"]);
    assert_eq!(
        (&status["graphs"], &status["imported"], &status["derived"]),
        (&json!([]), &json!(0), &json!(4))
    );
    assert_eq!(
        text(&a, &["memory", "graph", "remove", "app"]),
        "Removed graph app\n"
    );
    let error = refused(
        &a,
        &["memory", "graph", "path", &first, "g:app:snapshot_restore"],
        5,
    );
    assert_eq!(error["code"], "memory_node_not_found");

    // What is no graph, and names no graph can have.
    let requests = fake.requests().len();
    let not_a_graph = write_json(dir.path(), "list.json", &json!([1, 2]));
    let error = refused(
        &a,
        &["memory", "graph", "import", &not_a_graph, "--as", "app"],
        2,
    );
    assert_eq!(error["code"], "invalid_graph");
    let missing = dir.path().join("absent.json");
    let error = refused(
        &a,
        &[
            "memory",
            "graph",
            "import",
            missing.to_str().unwrap(),
            "--as",
            "app",
        ],
        1,
    );
    assert_eq!(error["code"], "io_error");
    for bad in [
        &["memory", "graph", "import", file.as_str(), "--as", "My App"][..],
        &["memory", "graph", "remove", "My App"],
    ] {
        assert_eq!(refused(&a, bad, 2)["code"], "invalid_usage", "{bad:?}");
    }
    assert_eq!(fake.requests().len(), requests);
}

#[test]
fn an_import_is_named_after_the_repository_and_travels_in_parts() {
    let fake = Fake::start();
    let (inside_dir, outside_dir) = (checkout(), tempfile::tempdir().unwrap());
    let inside = agent(&fake, inside_dir.path(), "agent-a", "s-1");
    let outside = agent(&fake, outside_dir.path(), "agent-b", "s-2");
    ok(&inside, &["memory", "init"]);
    let small = write_json(outside_dir.path(), "graph.json", &graph_json());

    // Outside a checkout there is nothing to name the graph after.
    let requests = fake.requests().len();
    let error = refused(&outside, &["memory", "graph", "import", &small], 2);
    assert_eq!(error["code"], "graph_name_required");
    assert!(
        error["message"].as_str().unwrap().contains("--as"),
        "{error}"
    );
    assert_eq!(fake.requests().len(), requests);
    assert_eq!(
        ok(&inside, &["memory", "graph", "import", &small])["graph"],
        "widgets"
    );

    // More nodes than one request carries.
    let nodes: Vec<Value> = (0..1_001)
        .map(|i| json!({"id": format!("n{i}"), "label": format!("node {i}"), "file_type": "code"}))
        .collect();
    let links: Vec<Value> = (1..=3)
        .map(|i| json!({"source": "n0", "target": format!("n{i}"), "relation": "calls"}))
        .collect();
    let large = write_json(
        outside_dir.path(),
        "large.json",
        &json!({"nodes": nodes, "links": links}),
    );
    let (posts, writes) = (
        served(&fake, "POST", "/memory/graph/import").len(),
        write_queries(&fake),
    );
    let imported = ok(&inside, &["memory", "graph", "import", &large]);
    assert_eq!(
        imported,
        json!({"graph": "widgets", "nodes": 1_001, "edges": 3, "located": 0,
               "skipped_nodes": 0, "skipped_edges": 0,
               "scope": "project:github.com/acme/widgets"})
    );
    if SQL_PATH {
        assert_eq!(write_queries(&fake), writes + 2);
    } else {
        let sent = served(&fake, "POST", "/memory/graph/import");
        let bodies: Vec<Value> = sent[posts..]
            .iter()
            .map(|r| serde_json::from_slice(&r.body).unwrap())
            .collect();
        let shape: Vec<(usize, usize, &Value, &Value)> = bodies
            .iter()
            .map(|b| {
                let len = |name: &str| b[name].as_array().map_or(0, Vec::len);
                (len("nodes"), len("edges"), &b["reset"], &b["done"])
            })
            .collect();
        assert_eq!(
            shape,
            [
                (1_000, 0, &json!(true), &Value::Null),
                (1, 3, &Value::Null, &json!(true)),
            ]
        );
        // The scope is the import's, said when it starts; the second
        // part names the import it continues.
        assert_eq!(
            (&bodies[0]["scope"], &bodies[1]["scope"]),
            (&json!("project:github.com/acme/widgets"), &Value::Null)
        );
        assert!(bodies[0]["generation"].is_null() && bodies[1]["generation"].is_string());
    }
    // The small graph of that name went with the first part.
    let status = ok(&inside, &["memory", "graph", "status"]);
    assert_eq!(
        status["graphs"],
        json!([{"name": "widgets", "nodes": 1_001, "edges": 3,
                "scope": "project:github.com/acme/widgets",
                "imported_at": status["graphs"][0]["imported_at"]}])
    );
    assert!(status["graphs"][0]["imported_at"].is_string());
}

#[test]
fn export_writes_a_graph_json_graphify_reads() {
    let (fake, dir, a) = world();
    let (first, second) = two_about_restores(&a);
    let client = remember(
        &a,
        "A restore needs the client's approval",
        &[
            "--scope",
            "client:acme",
            "--tag",
            "backup",
            "--evidence",
            "contracts/acme.md",
        ],
    );
    remember(
        &a,
        "Backups are kept thirty days",
        &["--evidence", "notes/global-only.md"],
    );
    ok(
        &a,
        &[
            "memory",
            "link",
            &client,
            &first,
            "--relation",
            "depends_on",
        ],
    );
    // More links between the same two memories: the file keeps one.
    ok(
        &a,
        &["memory", "link", &first, &client, "--relation", "informs"],
    );
    ok(
        &a,
        &[
            "memory",
            "graph",
            "annotate",
            &client,
            "--rev",
            "1",
            "--link",
            &format!("same_topic={first}@0.5"),
        ],
    );
    let replaced = remember(&a, "Restores are instant", &[]);
    ok(
        &a,
        &[
            "memory",
            "supersede",
            &replaced,
            "--by",
            &second,
            "--reason",
            "measured",
        ],
    );
    let file = write_json(dir.path(), "graph.json", &graph_json());
    ok(&a, &["memory", "graph", "import", &file, "--as", "app"]);
    ok(
        &a,
        &[
            "memory",
            "graph",
            "annotate",
            &first,
            "--rev",
            "1",
            "--entity",
            "database file",
            "--link",
            &format!("elaborates={second}@0.9"),
        ],
    );

    let target = dir.path().join("out.json");
    std::fs::write(&target, "stale contents\n").unwrap();
    let target_text = target.to_str().unwrap();
    let done = ok(&a, &["memory", "graph", "export", "-o", target_text]);
    let exported: Value = serde_json::from_str(&std::fs::read_to_string(&target).unwrap()).unwrap();
    let mut keys: Vec<&str> = exported
        .as_object()
        .unwrap()
        .keys()
        .map(String::as_str)
        .collect();
    keys.sort_unstable();
    assert_eq!(
        keys,
        [
            "directed",
            "graph",
            "hyperedges",
            "links",
            "multigraph",
            "nodes"
        ]
    );
    assert_eq!(
        (
            &exported["directed"],
            &exported["multigraph"],
            &exported["graph"],
            &exported["hyperedges"]
        ),
        (&json!(false), &json!(false), &json!({}), &json!([]))
    );
    let (nodes, links) = (
        exported["nodes"].as_array().unwrap(),
        exported["links"].as_array().unwrap(),
    );
    assert_eq!(
        done,
        json!({"file": target_text, "nodes": nodes.len(), "links": links.len()})
    );
    let node_ids: Vec<&str> = nodes.iter().map(|n| n["id"].as_str().unwrap()).collect();
    let mut sorted = node_ids.clone();
    sorted.sort_unstable();
    sorted.dedup();
    assert_eq!(sorted.len(), node_ids.len(), "every node once");
    // Four memories recall finds, the tag, what they cite, the entity
    // and the imported graph's two nodes; not the superseded memory.
    let kept: Vec<&str> = sorted
        .iter()
        .copied()
        .filter(|id| !id.starts_with("mem_"))
        .collect();
    assert_eq!(
        kept,
        [
            "ent:database-file",
            "g:app:snapshot_restore",
            "g:app:snapshot_rs",
            "ref:contracts/acme.md",
            CITED,
            "ref:notes/global-only.md",
            "tag:backup",
        ]
    );
    assert_eq!(sorted.len(), kept.len() + 4);
    for id in [&first, &second, &client] {
        assert!(sorted.contains(&id.as_str()));
    }
    assert!(!sorted.contains(&replaced.as_str()));
    for node in nodes {
        for field in ["id", "label", "file_type", "source_file"] {
            assert!(node[field].is_string(), "{field} of {node}");
        }
        assert!(
            ["code", "document", "paper", "image", "rationale", "concept"]
                .contains(&node["file_type"].as_str().unwrap()),
            "{node}"
        );
    }
    let node = |id: &str| nodes.iter().find(|n| n["id"] == id).unwrap();
    assert_eq!(
        node(&first),
        &json!({"id": first, "label": "A restore replaces the database file",
                "file_type": "rationale", "source_file": "memoire:global",
                "kind": "pitfall", "status": "inferred", "scope": "global"})
    );
    assert_eq!(
        node("g:app:snapshot_restore"),
        &json!({"id": "g:app:snapshot_restore", "label": "restore()", "file_type": "code",
                "source_file": FILE, "source_location": "L59", "community": 0})
    );
    assert_eq!(
        node(CITED),
        &json!({"id": CITED, "label": FILE, "file_type": "document", "source_file": ""})
    );
    assert_eq!(
        node("ent:database-file"),
        &json!({"id": "ent:database-file", "label": "database-file", "file_type": "concept",
                "source_file": ""})
    );
    for link in links {
        for field in ["source", "target", "relation", "confidence", "source_file"] {
            assert!(link[field].is_string(), "{field} of {link}");
        }
        assert!(
            ["EXTRACTED", "INFERRED", "AMBIGUOUS"].contains(&link["confidence"].as_str().unwrap()),
            "{link}"
        );
        for end in ["source", "target"] {
            assert!(
                node_ids.contains(&link[end].as_str().unwrap()),
                "{end} of {link}"
            );
        }
    }
    let link = |source: &str, relation: &str, target: &str| {
        links
            .iter()
            .find(|l| l["source"] == source && l["relation"] == relation && l["target"] == target)
            .unwrap_or_else(|| panic!("no {source} -{relation}-> {target}"))
    };
    assert_eq!(
        link(&client, "depends_on", &first),
        &json!({"source": client, "target": first, "relation": "depends_on",
                "confidence": "EXTRACTED", "confidence_score": 1.0, "weight": 1.0,
                "source_file": "", "origin": "declared"})
    );
    let said = link(&first, "elaborates", &second);
    assert_eq!(
        (
            &said["confidence"],
            &said["confidence_score"],
            &said["origin"]
        ),
        (&json!("INFERRED"), &json!(0.9), &json!("model"))
    );
    assert_eq!(
        link("g:app:snapshot_rs", "contains", "g:app:snapshot_restore")["origin"],
        "imported"
    );
    assert_eq!(
        link(&first, "locates", "g:app:snapshot_rs")["origin"],
        "derived"
    );
    // The superseded memory's edges stay in the store, not in the file.
    assert!(!links.iter().any(|l| l["source"] == replaced.as_str()));
    // One link between two nodes, whatever the direction: of the three
    // between these two memories, the first of the surest.
    let mut pairs: Vec<(&str, &str)> = links
        .iter()
        .map(|l| {
            let (a, b) = (l["source"].as_str().unwrap(), l["target"].as_str().unwrap());
            if a <= b { (a, b) } else { (b, a) }
        })
        .collect();
    pairs.sort_unstable();
    let before = pairs.len();
    pairs.dedup();
    assert_eq!(pairs.len(), before, "one link for each pair of nodes");
    assert!(
        !links
            .iter()
            .any(|l| l["relation"] == "informs" || l["relation"] == "same_topic")
    );
    assert_eq!(edges(&fake, "declared"), 2);

    // One scope's memories, with the nodes and the links between them.
    let run = a
        .run(
            &[
                "memory",
                "graph",
                "export",
                "--scope",
                "client:acme",
                "-o",
                target_text,
            ],
            "",
        )
        .ok();
    let scoped: Value = serde_json::from_str(&std::fs::read_to_string(&target).unwrap()).unwrap();
    let (nodes, links) = (
        scoped["nodes"].as_array().unwrap(),
        scoped["links"].as_array().unwrap(),
    );
    assert_eq!(
        run.stdout,
        format!(
            "Exported nodes {}, links {} to {target_text}\n",
            nodes.len(),
            links.len()
        )
    );
    // Its memory, what that memory links to, and the imported graph:
    // nothing of what the other scopes' memories cite or are about.
    let mut scoped_ids: Vec<&str> = nodes.iter().map(|n| n["id"].as_str().unwrap()).collect();
    scoped_ids.sort_unstable();
    let mut expected = [
        client.as_str(),
        "tag:backup",
        "ref:contracts/acme.md",
        "g:app:snapshot_rs",
        "g:app:snapshot_restore",
    ];
    expected.sort_unstable();
    assert_eq!(scoped_ids, expected);
    let written = std::fs::read_to_string(&target).unwrap();
    for other in ["global-only", "database-file", "ref:crates", first.as_str()] {
        assert!(!written.contains(other), "{other} in {written}");
    }
    let mut scoped_links: Vec<(&str, &str, &str)> = links
        .iter()
        .map(|l| {
            let field = |name: &str| l[name].as_str().unwrap();
            (field("source"), field("relation"), field("target"))
        })
        .collect();
    scoped_links.sort_unstable();
    let mut expected = [
        (client.as_str(), "cites", "ref:contracts/acme.md"),
        (client.as_str(), "tagged", "tag:backup"),
        ("g:app:snapshot_rs", "contains", "g:app:snapshot_restore"),
    ];
    expected.sort_unstable();
    assert_eq!(scoped_links, expected);

    // What was written is a graph `import` reads back whole.
    let again = ok(&a, &["memory", "graph", "export", "-o", target_text]);
    let copy = ok(
        &a,
        &["memory", "graph", "import", target_text, "--as", "copy"],
    );
    assert_eq!(
        (&copy["nodes"], &copy["edges"]),
        (&again["nodes"], &again["links"])
    );
    assert_eq!(
        (&copy["skipped_nodes"], &copy["skipped_edges"]),
        (&json!(0), &json!(0))
    );

    // A file that cannot be written leaves the store's answer unprinted.
    let nowhere = dir.path().join("no/such/dir/out.json");
    let error = refused(
        &a,
        &["memory", "graph", "export", "-o", nowhere.to_str().unwrap()],
        1,
    );
    assert_eq!(error["code"], "io_error");
    assert!(refused(&a, &["memory", "graph", "export"], 2)["code"] == "invalid_usage");
}

#[test]
fn rebuild_computes_the_derived_edges_again() {
    let (fake, _dir, a) = world();
    two_about_restores(&a);
    remember(&a, "Nothing to derive here", &[]);
    let derived = edges(&fake, "derived");
    assert_eq!(derived, 4);
    a.run(
        &[
            "query",
            "memory",
            "DELETE FROM memoire_memory_edges WHERE origin = 'derived'",
            "--write",
        ],
        "",
    )
    .ok();
    assert_eq!(edges(&fake, "derived"), 0);
    assert_eq!(
        ok(&a, &["memory", "graph", "rebuild"]),
        json!({"memories": 3})
    );
    assert_eq!(edges(&fake, "derived"), derived);
    assert_eq!(
        text(&a, &["memory", "graph", "rebuild"]),
        "Rebuilt the links of 3 memories\n"
    );
    assert_eq!(edges(&fake, "derived"), derived);
    if !SQL_PATH {
        let sent = served(&fake, "POST", "/memory/graph/rebuild");
        assert_eq!(sent.len(), 2);
        assert_eq!(
            serde_json::from_slice::<Value>(&sent[0].body).unwrap(),
            json!({"after": 0})
        );
    }
}

#[test]
fn pending_lists_what_no_model_read_and_annotate_records_a_reading() {
    let (fake, dir, a) = world();
    let first = remember(
        &a,
        "The gateway rate limiter drops bursts",
        &[
            "--kind",
            "pitfall",
            "--body",
            "Bursts above 50 requests.",
            "--tag",
            "gateway",
        ],
    );
    let second = remember(&a, "Tuning the rate limiter of the gateway", &["--force"]);
    let other = remember(
        &a,
        "Invoices are numbered per year",
        &["--scope", "client:acme"],
    );

    let pending = ok(&a, &["memory", "graph", "pending"]);
    let listed = pending["memories"].as_array().unwrap();
    assert_eq!(
        listed.iter().map(|m| &m["id"]).collect::<Vec<_>>(),
        [&json!(first), &json!(second), &json!(other)]
    );
    assert_eq!(
        listed[0],
        json!({"id": first, "rev": 1, "kind": "pitfall", "scope": "global",
               "title": "The gateway rate limiter drops bursts",
               "body": "Bursts above 50 requests.",
               "candidates": [{"id": second, "title": "Tuning the rate limiter of the gateway"}]})
    );
    assert_eq!(listed[2]["candidates"], json!([]));
    let table = text(&a, &["memory", "graph", "pending", "--limit", "2"]);
    let lines: Vec<&str> = table.lines().collect();
    assert_eq!(lines.len(), 4, "{table}");
    assert_eq!(
        lines[0].split_whitespace().collect::<Vec<_>>(),
        ["ID", "REV", "KIND", "SCOPE", "CANDIDATES", "TITLE"]
    );
    assert_eq!(
        lines[2].split_whitespace().take(5).collect::<Vec<_>>(),
        [first.as_str(), "1", "pitfall", "global", "1"]
    );
    let scoped = ok(
        &a,
        &["memory", "graph", "pending", "--scope", "client:acme"],
    );
    assert_eq!(scoped["memories"].as_array().unwrap().len(), 1);
    assert_eq!(scoped["memories"][0]["id"], other.as_str());

    // By flags.
    let annotated = ok(
        &a,
        &[
            "memory",
            "graph",
            "annotate",
            &first,
            "--rev",
            "1",
            "--entity",
            "Rate Limiter",
            "--entity",
            "gateway",
            "--link",
            &format!("elaborates=mem_{}@0.9", second[4..].to_lowercase()),
        ],
    );
    assert_eq!(annotated, json!({"id": first, "rev": 1, "edges": 3}));
    let around = ok(&a, &["memory", "graph", "explain", &first]);
    let said: Vec<_> = links(&around)
        .into_iter()
        .filter(|(.., origin)| *origin == "model")
        .collect();
    assert_eq!(
        said,
        [
            (first.as_str(), "elaborates", second.as_str(), "model"),
            (first.as_str(), "about", "ent:rate-limiter", "model"),
            (first.as_str(), "about", "ent:gateway", "model"),
        ]
    );
    assert_eq!(around["edges"][0]["score"], 0.9);
    // An entity is its id alone: the id is its name.
    let printed = text(&a, &["memory", "graph", "explain", &first]);
    assert!(printed.contains("  ent:rate-limiter\n"), "{printed}");
    let left = ok(&a, &["memory", "graph", "pending"]);
    assert_eq!(
        left["memories"]
            .as_array()
            .unwrap()
            .iter()
            .map(|m| &m["id"])
            .collect::<Vec<_>>(),
        [&json!(second), &json!(other)]
    );

    // From a file, here standard input; it replaces the earlier reading.
    let answer = json!({"entities": ["Bursts"],
                        "links": [{"to": second, "relation": "same_topic"}]});
    let run = a
        .run(
            &[
                "memory", "graph", "annotate", &first, "--rev", "1", "--file", "-",
            ],
            &answer.to_string(),
        )
        .ok();
    assert_eq!(run.stdout, format!("Annotated {first} at rev 1: 2 edges\n"));
    assert_eq!(edges(&fake, "model"), 2);
    assert_eq!(
        count(
            &fake,
            "SELECT count(*) FROM memoire_memory_nodes WHERE sort = 'entity'"
        ),
        1
    );
    let file = write_json(dir.path(), "answer.json", &json!({"entities": ["Gateway"]}));
    assert_eq!(
        ok(
            &a,
            &[
                "memory", "graph", "annotate", &first, "--rev", "1", "--file", &file
            ]
        )["edges"],
        1
    );

    // By hand, an annotation is taken whole or refused: an entity the
    // memory's own text does not name is not one.
    let error = refused(
        &a,
        &[
            "memory",
            "graph",
            "annotate",
            &first,
            "--rev",
            "1",
            "--entity",
            "Gateway",
            "--entity",
            "Token Bucket",
        ],
        2,
    );
    assert_eq!(error["code"], "invalid_argument");
    assert!(
        error["message"].as_str().unwrap().starts_with("entity 2 "),
        "{error}"
    );
    assert_eq!(edges(&fake, "model"), 1);

    // A model's relation is one of a few, so that nothing of what it read
    // beside the memory travels in it.
    let free = write_json(
        dir.path(),
        "free.json",
        &json!({"links": [{"to": second, "relation": "refines"}]}),
    );
    let error = refused(
        &a,
        &[
            "memory", "graph", "annotate", &first, "--rev", "1", "--file", &free,
        ],
        2,
    );
    assert_eq!(error["code"], "invalid_argument");
    assert_eq!(
        refused(
            &a,
            &[
                "memory",
                "graph",
                "annotate",
                &first,
                "--rev",
                "1",
                "--link",
                &format!("refines={second}"),
            ],
            2
        )["code"],
        "invalid_usage"
    );
    assert_eq!(edges(&fake, "model"), 1);

    // Flags and a file together, and what is no annotation.
    let requests = fake.requests().len();
    for bad in [
        &["--file", "-", "--entity", "Gateway"][..],
        &["--file", "-", "--link", &format!("elaborates={second}")],
        &["--link", "elaborates=tag:gateway"],
        &["--link", &format!("elaborates={second}@1.5")],
        &["--link", second.as_str()],
    ] {
        let mut args = vec!["memory", "graph", "annotate", first.as_str(), "--rev", "1"];
        args.extend_from_slice(bad);
        assert_eq!(refused(&a, &args, 2)["code"], "invalid_usage", "{bad:?}");
    }
    assert_eq!(
        refused(&a, &["memory", "graph", "annotate", &first], 2)["code"],
        "invalid_usage"
    );
    let run = a.run(
        &[
            "memory", "graph", "annotate", &first, "--rev", "1", "--file", "-", "--json",
        ],
        "entities: Gateway",
    );
    assert_eq!(run.code, 2, "{}", run.stderr);
    assert_eq!(run.error()["error"]["code"], "invalid_argument");
    let many: Vec<String> = (0..13).map(|i| format!("thing {i}")).collect();
    let mut args = vec!["memory", "graph", "annotate", first.as_str(), "--rev", "1"];
    for name in &many {
        args.extend_from_slice(&["--entity", name]);
    }
    assert_eq!(refused(&a, &args, 7)["code"], "memory_too_large");
    assert_eq!(fake.requests().len(), requests);

    // The text changed after the rev that was read.
    ok(
        &a,
        &[
            "memory",
            "revise",
            &first,
            "--title",
            "The gateway rate limiter drops bursts above 50",
            "--reason",
            "precise",
        ],
    );
    let error = refused(
        &a,
        &[
            "memory", "graph", "annotate", &first, "--rev", "1", "--entity", "Gateway",
        ],
        6,
    );
    assert_eq!(
        (&error["code"], &error["current_rev"]),
        (&json!("memory_conflict"), &json!(2))
    );
    // A rev the memory never had.
    let error = refused(
        &a,
        &[
            "memory", "graph", "annotate", &first, "--rev", "9", "--entity", "Gateway",
        ],
        2,
    );
    assert_eq!(error["code"], "invalid_argument");
    assert!(
        error["message"].as_str().unwrap().contains("rev 2"),
        "{error}"
    );
    // It is pending again, at its new rev.
    let pending = ok(&a, &["memory", "graph", "pending"]);
    assert_eq!(
        (
            &pending["memories"][0]["id"],
            &pending["memories"][0]["rev"]
        ),
        (&json!(first), &json!(2))
    );
    assert_eq!(ok(&a, &["memory", "graph", "status"])["pending"], 3);
    let error = refused(
        &a,
        &[
            "memory", "graph", "annotate", MISSING, "--rev", "1", "--entity", "Gateway",
        ],
        5,
    );
    assert_eq!(error["code"], "memory_not_found");
}

/// The members named `name` of the lines of standard error, each a JSON
/// object.
fn said(run: &Run, name: &str) -> Vec<Value> {
    run.stderr
        .lines()
        .map(|line| serde_json::from_str::<Value>(line).unwrap())
        .filter_map(|line| line.get(name).cloned())
        .collect()
}

/// The error envelopes on standard error.
fn errors(run: &Run) -> Vec<Value> {
    said(run, "error")
}

/// The notes on standard error.
fn notes(run: &Run) -> Vec<Value> {
    said(run, "note")
}

#[test]
fn annotate_keeps_invalid_input_out_of_errors() {
    let (_fake, _dir, cli) = world();
    let id = remember(&cli, "A synthetic memory to annotate", &[]);
    for json in [false, true] {
        let mut args = vec![
            "memory", "graph", "annotate", &id, "--rev", "1", "--file", "-",
        ];
        if json {
            args.push("--json");
        }
        let run = cli.run(&args, r#"{"entities":"private-annotation"}"#);
        assert_eq!(run.code, 2);
        if json {
            assert_eq!(run.error()["error"]["code"], "invalid_argument");
        }
        assert!(run.stderr.contains("line 1, column"));
        assert!(!run.stderr.contains("private-annotation"));
    }
}

#[test]
fn extract_keeps_model_output_out_of_errors() {
    let (_fake, _dir, a) = world();
    remember(&a, "A synthetic memory for the model", &[]);
    for (script, code) in [
        (
            "echo private-diagnostic >&2; exit 3",
            "extract_command_failed",
        ),
        (
            r#"echo '{"entities":"private-diagnostic"}'"#,
            "extract_invalid_answer",
        ),
    ] {
        let run = a.run(
            &["memory", "graph", "extract", "--exec", script, "--json"],
            "",
        );
        assert_eq!(run.code, 1);
        assert_eq!(errors(&run)[0]["code"], code);
        assert!(!run.stderr.contains("private-diagnostic"));
    }
}

#[test]
fn extract_keeps_the_key_in_the_cli() {
    let (_fake, _dir, a) = world();
    let a = a
        .env("MEMOIRE_API_KEY", MEMBER_KEY)
        .env("MEMOIRE_DATABASE_URL", "synthetic")
        .env("MODEL_NAME", "test");
    remember(&a, "A synthetic memory for the model", &[]);
    let script = r#"test -z "$MEMOIRE_API_KEY" && test -z "$MEMOIRE_DATABASE_URL" && test "$MODEL_NAME" = test && echo '{}'"#;
    assert_eq!(
        ok(&a, &["memory", "graph", "extract", "--exec", script]),
        json!({"annotated": 1, "failed": 0})
    );
}

#[test]
fn extract_runs_a_command_on_each_pending_memory() {
    let (fake, dir, a) = world();
    let first = remember(
        &a,
        "The gateway rate limiter drops bursts",
        &["--body", "Bursts above 50 requests.", "--tag", "gateway"],
    );
    let second = remember(&a, "Tuning the rate limiter of the gateway", &["--force"]);
    let third = remember(&a, "Invoices are numbered per year", &[]);

    // A command that fails, and one that answers without JSON: reported
    // with the memory, and nothing is stored.
    let run = a.run(
        &[
            "memory",
            "graph",
            "extract",
            "--exec",
            "echo 'no model here' >&2; exit 3",
            "--limit",
            "1",
        ],
        "",
    );
    assert_eq!(run.code, 1, "{}", run.stderr);
    assert_eq!(run.stdout, "Annotated 0, failed 1\n");
    let said: Vec<&str> = run.stderr.lines().collect();
    assert_eq!(said.len(), 2, "{}", run.stderr);
    assert!(
        said[0].starts_with(&format!("memoire: {first}: the command failed"))
            && said[0].contains("exit status: 3")
            && !said[0].contains("no model here"),
        "{}",
        run.stderr
    );
    assert_eq!(said[1], "memoire: 1 of 1 memories were not annotated");
    let run = a.run(
        &[
            "memory", "graph", "extract", "--exec", "exit 3", "--limit", "1", "--json",
        ],
        "",
    );
    assert_eq!(run.code, 1, "{}", run.stderr);
    assert_eq!(
        (&errors(&run)[0]["code"], &errors(&run)[0]["memory_id"]),
        (&json!("extract_command_failed"), &json!(first))
    );
    let run = a.run(
        &[
            "memory",
            "graph",
            "extract",
            "--exec",
            "cat > /dev/null; echo 'I cannot say.'",
            "--json",
        ],
        "",
    );
    assert_eq!(run.code, 1, "{}", run.stderr);
    assert_eq!(run.json(), json!({"annotated": 0, "failed": 3}));
    let failures = errors(&run);
    assert_eq!(failures.len(), 4);
    assert_eq!(
        failures[..3]
            .iter()
            .map(|e| (&e["code"], &e["memory_id"]))
            .collect::<Vec<_>>(),
        [
            (&json!("extract_invalid_answer"), &json!(first)),
            (&json!("extract_invalid_answer"), &json!(second)),
            (&json!("extract_invalid_answer"), &json!(third)),
        ]
    );
    assert!(
        failures[0]["message"]
            .as_str()
            .unwrap()
            .contains("no JSON object"),
        "{}",
        failures[0]
    );
    assert_eq!(failures[3]["code"], "extract_failed");
    assert_eq!(edges(&fake, "model"), 0);
    assert_eq!(ok(&a, &["memory", "graph", "status"])["pending"], 3);

    // One memory's failure does not stop the others. What the store
    // would refuse of an answer is left out and said, not a failure.
    let script = "if grep -q 'Title: Invoices'; then exit 4; \
                  else echo '{\"entities\": [\"Rate Limiter\", \"Bastion\"]}'; fi";
    let run = a.run(
        &["memory", "graph", "extract", "--exec", script, "--json"],
        "",
    );
    assert_eq!(run.code, 1, "{}", run.stderr);
    assert_eq!(run.json(), json!({"annotated": 2, "failed": 1}));
    assert_eq!(
        notes(&run),
        [
            json!({"code": "extract_dropped", "memory_id": first, "entities": 1, "links": 0}),
            json!({"code": "extract_dropped", "memory_id": second, "entities": 1, "links": 0}),
        ]
    );
    let failures = errors(&run);
    assert_eq!(failures.len(), 2);
    assert_eq!(
        (&failures[0]["memory_id"], &failures[0]["code"]),
        (&json!(third), &json!("extract_command_failed")),
        "{}",
        failures[0]
    );
    assert_eq!(ok(&a, &["memory", "graph", "status"])["pending"], 1);

    // A fixed answer wrapped in prose, read from `MEMOIRE_EXTRACT_CMD`:
    // the prompt arrives on standard input, with what a model reads of
    // the memory, its kind, title and body. Each memory keeps what of the
    // answer is about itself: the names its own text holds, the links to
    // its own candidates.
    ok(
        &a,
        &[
            "memory",
            "revise",
            &first,
            "--body",
            "Bursts above 60 requests.",
            "--reason",
            "measured again",
        ],
    );
    ok(
        &a,
        &[
            "memory",
            "revise",
            &second,
            "--body",
            "Raise the bucket size.",
            "--reason",
            "how",
        ],
    );
    let prompts = dir.path().join("prompts.txt");
    let answer = json!({
        "entities": ["Rate Limiter", "Token Bucket", "rate limiter"],
        "links": [
            {"to": second, "relation": "same_topic", "score": 0.9},
            {"to": third, "relation": "same_topic"},
            {"to": "mem_nowhere", "relation": "same_topic"},
            {"to": second, "relation": "Same Topic"},
            {"to": second, "relation": "refines"},
            {"to": second, "relation": "caused_by", "score": 7},
        ],
    });
    let script = format!(
        "cat >> \"$PROMPTS\"; printf 'Here is my reading:\\n```json\\n%s\\n```\\nDone.\\n' '{answer}'"
    );
    let with_command = agent(&fake, dir.path(), "agent-a", "s-1")
        .env("MEMOIRE_EXTRACT_CMD", &script)
        .env("PROMPTS", prompts.to_str().unwrap());
    let run = with_command
        .run(&["memory", "graph", "extract", "--scope", "global"], "")
        .ok();
    assert_eq!(run.stdout, "Annotated 3, failed 0\n");
    let left_out = |id: &str, entities: usize, links: usize| {
        format!(
            "memoire: {id}: left out of the answer, which the store would refuse: \
             entities {entities}, links {links}"
        )
    };
    assert_eq!(
        run.stderr.lines().collect::<Vec<_>>(),
        [
            left_out(&first, 1, 5),
            left_out(&second, 1, 6),
            left_out(&third, 3, 6)
        ]
    );
    let prompt = std::fs::read_to_string(&prompts).unwrap();
    assert!(
        prompt.starts_with("You read one memory from a team's shared memory"),
        "{prompt}"
    );
    assert!(
        prompt.contains(&format!(
            "\n\nMemory {first} (fact)\n\
             Title: The gateway rate limiter drops bursts\n\
             Body:\nBursts above 60 requests.\n\n\
             Candidates:\n- {second}: Tuning the rate limiter of the gateway\n"
        )),
        "{prompt}"
    );
    assert!(
        prompt.contains("Title: Invoices are numbered per year\nBody:\n\n\nCandidates:\nnone\n"),
        "{prompt}"
    );
    assert!(
        !prompt.contains("Tags") && !prompt.contains("global"),
        "{prompt}"
    );
    assert_eq!(prompt.matches("You read one memory").count(), 3);
    let said = |id: &str| -> Vec<(String, String)> {
        let around = ok(&a, &["memory", "graph", "explain", id]);
        links(&around)
            .into_iter()
            .filter(|(src, .., origin)| *origin == "model" && *src == id)
            .map(|(_, relation, dst, _)| (relation.to_owned(), dst.to_owned()))
            .collect()
    };
    assert_eq!(
        said(&first),
        [
            ("same_topic".to_owned(), second.clone()),
            ("about".to_owned(), "ent:rate-limiter".to_owned()),
        ]
    );
    assert_eq!(
        said(&second),
        [("about".to_owned(), "ent:rate-limiter".to_owned())]
    );
    // Nothing of the answer was about the third: read all the same, so
    // it is not given to the model again.
    assert_eq!(said(&third), []);
    assert_eq!(
        ok(&a, &["memory", "graph", "pending"]),
        json!({"memories": []})
    );
    let log = ok(&a, &["memory", "log", "--limit", "1"]);
    assert_eq!(
        (&log["events"][0]["verb"], &log["events"][0]["agent"]),
        (&json!("annotate"), &json!("agent-a"))
    );

    // Nothing is pending: the command does not run.
    assert_eq!(
        ok(&a, &["memory", "graph", "extract", "--exec", "exit 9"]),
        json!({"annotated": 0, "failed": 0})
    );
    // No command is a usage error, as an empty one.
    for bad in [
        &["memory", "graph", "extract"][..],
        &["memory", "graph", "extract", "--exec", " "],
        &[
            "memory", "graph", "extract", "--exec", "true", "--limit", "51",
        ],
    ] {
        assert_eq!(refused(&a, bad, 2)["code"], "invalid_usage", "{bad:?}");
    }
}

#[test]
fn a_link_to_a_cited_file_is_to_the_file_without_its_line() {
    let (_fake, _dir, a) = world();
    let from = remember(
        &a,
        "The purge erases the history",
        &["--evidence", "src/retire.rs:120"],
    );
    // The stored id: one node for the file, however it is cited.
    assert_eq!(
        text(
            &a,
            &[
                "memory",
                "link",
                &from,
                "ref:src/retire.rs:14",
                "--relation",
                "explains"
            ]
        ),
        format!("Linked {from} -explains-> ref:src/retire.rs\n")
    );
    let around = ok(&a, &["memory", "graph", "explain", &from]);
    assert_eq!(ids(&around), [&from, "ref:src/retire.rs"]);
    assert_eq!(
        links(&around),
        [
            (from.as_str(), "explains", "ref:src/retire.rs", "declared"),
            (from.as_str(), "cites", "ref:src/retire.rs", "derived"),
        ]
    );
    assert_eq!(
        ok(&a, &["memory", "unlink", &from, "ref:src/retire.rs:99"]),
        json!({"removed": 1})
    );
    // Already gone: nothing to do, and nothing written.
    let events = ok(&a, &["memory", "log"])["events"]
        .as_array()
        .unwrap()
        .len();
    assert_eq!(
        ok(&a, &["memory", "unlink", &from, "ref:src/retire.rs"]),
        json!({"removed": 0})
    );
    assert_eq!(
        ok(&a, &["memory", "log"])["events"]
            .as_array()
            .unwrap()
            .len(),
        events
    );
}

#[test]
fn init_finishes_what_an_interrupted_migration_left() {
    let (fake, dir, a) = world();
    two_about_restores(&a);
    let derived = edges(&fake, "derived");
    assert_eq!(derived, 4);
    // A migration to version 2 that stopped before its last step: the
    // store is at its version, the derived edges are not all there, and
    // the marker says so.
    let db = rusqlite::Connection::open(fake.database_path("memory")).unwrap();
    db.execute(
        "INSERT INTO memoire_memory_meta (key, value) VALUES ('graph_derive', 'pending')",
        [],
    )
    .unwrap();
    db.execute("DELETE FROM memoire_memory_edges", []).unwrap();
    drop(db);
    let marker = || {
        count(
            &fake,
            "SELECT count(*) FROM memoire_memory_meta WHERE key = 'graph_derive'",
        )
    };
    let inits = || served(&fake, "POST", "/memory/init").len();

    // A key that only reads is told the store as it is, and what is left
    // to do with one that may write: the same on either path.
    fake.add_key_as(
        "mzk_fake_reader_key",
        "key_fake_reader",
        Some(TEAM),
        &["memoire.databases.read", "memoire.memory.read"],
    );
    let reader = agent_with(&fake, dir.path(), "mzk_fake_reader_key", "reader", "r-1");
    let before = inits();
    let run = reader.run(&["memory", "init", "--json"], "").ok();
    let seen = run.json();
    assert_eq!(
        (
            &seen["created"],
            &seen["schema_version"],
            &seen["migrated_from"],
            &seen["init_pending"]
        ),
        (&json!(false), &json!(2), &json!(2), &json!(true))
    );
    let note = "note: the links of the memories written before the graph are not all computed \
                yet; run `memoire memory init` with a key that may write\n";
    assert_eq!(run.stderr, note);
    let run = reader.run(&["memory", "init"], "").ok();
    assert!(
        run.stdout
            .contains("memory store     schema 2, init not finished (mst_"),
        "{}",
        run.stdout
    );
    assert_eq!(run.stderr, note);
    if !SQL_PATH {
        assert_eq!(inits(), before + 2, "it asked, and was refused");
    }
    assert_eq!((marker(), edges(&fake, "derived")), (1, 0));
    // What the reader may not do for another reason stays a failure.
    let error = refused(
        &reader,
        &["memory", "remember", "--title", "Readers cannot write"],
        4,
    );
    assert_eq!(error["code"], "unauthorized");

    let before = inits();
    let run = a.run(&["memory", "init", "--json"], "").ok();
    let done = run.json();
    assert_eq!(
        (
            &done["created"],
            &done["schema_version"],
            &done["migrated_from"]
        ),
        (&json!(false), &json!(2), &json!(2))
    );
    assert_eq!((done.get("init_pending"), run.stderr.as_str()), (None, ""));
    assert_eq!((marker(), edges(&fake, "derived")), (0, derived));
    if !SQL_PATH {
        assert_eq!(inits(), before + 1);
    }
    // Nothing is left: the next init writes nothing.
    let (before, writes) = (inits(), write_queries(&fake));
    ok(&a, &["memory", "init"]);
    assert_eq!((inits(), write_queries(&fake)), (before, writes));
    assert_eq!(edges(&fake, "derived"), derived);
}

#[test]
fn a_graph_of_long_names_fits_the_request_limit() {
    let (fake, dir, a) = world();
    // What the SQL path adds to a request is largest here: the longest
    // graph name before every id, and nodes that stand for their file, so
    // each label travels twice.
    let name = "g".repeat(48);
    let nodes: Vec<Value> = (0..999)
        .map(|i| {
            let label = format!("{i:w>200}");
            json!({"id": format!("n{i}"), "label": label, "source_file": label})
        })
        .collect();
    let links: Vec<Value> = (0..2_000)
        .map(|i| {
            let from = i % 999;
            json!({"source": format!("n{from}"), "relation": "calls",
                   "target": format!("n{}", (from + 1 + i / 999) % 999)})
        })
        .collect();
    let file = write_json(
        dir.path(),
        "long.json",
        &json!({"nodes": nodes, "links": links}),
    );
    let before = fake.requests().len();
    let imported = ok(&a, &["memory", "graph", "import", &file, "--as", &name]);
    assert_eq!(
        imported,
        json!({"graph": name, "nodes": 999, "edges": 2_000, "located": 0,
               "skipped_nodes": 0, "skipped_edges": 0})
    );
    let requests = fake.requests();
    let largest = requests[before..]
        .iter()
        .map(|r| r.body.len())
        .max()
        .unwrap();
    assert!(largest <= 1 << 20, "{largest}");
    // In more than one part: as one, it would pass the limit over SQL.
    let parts = if SQL_PATH {
        requests[before..]
            .iter()
            .filter(|r| {
                r.path.ends_with("/query")
                    && serde_json::from_slice::<Value>(&r.body).is_ok_and(|b| b["mode"] == "write")
            })
            .count()
    } else {
        requests[before..]
            .iter()
            .filter(|r| r.path.ends_with("/memory/graph/import"))
            .count()
    };
    assert!(parts > 1, "{parts}");
    let status = ok(&a, &["memory", "graph", "status"]);
    assert_eq!(status["graphs"][0]["nodes"], 999);
    assert!(status["graphs"][0]["imported_at"].is_string());
}

/// A `graph.json` of one file and a function in it, the file written as
/// graphify writes it: `source_file`.
fn file_graph(source_file: &str) -> Value {
    json!({
        "nodes": [
            {"id": "a_rs", "label": "a.rs", "file_type": "code", "source_file": source_file},
            {"id": "a_parse", "label": "parse()", "file_type": "code",
             "source_file": source_file, "source_location": "L3"},
        ],
        "links": [{"source": "a_rs", "target": "a_parse", "relation": "contains"}],
    })
}

/// Writes `graph` as `graphify-out/graph.json` under `dir`.
fn graphify_out(dir: &Path, graph: &Value) {
    std::fs::create_dir_all(dir.join("graphify-out")).unwrap();
    std::fs::write(dir.join("graphify-out/graph.json"), graph.to_string()).unwrap();
}

#[test]
fn import_puts_back_the_directory_graphify_dropped() {
    let (_fake, dir, a) = world();
    // graphify ran on a repository whose code is all under `src/`: it
    // wrote `a.rs`, where the memory cites the file from the root.
    std::fs::create_dir_all(dir.path().join("src")).unwrap();
    std::fs::write(dir.path().join("src/a.rs"), "fn parse() {}\n").unwrap();
    graphify_out(dir.path(), &file_graph("a.rs"));
    let cites = remember(
        &a,
        "The parser keeps comments",
        &["--evidence", "src/a.rs:3"],
    );
    let import = ["memory", "graph", "import", "graphify-out/graph.json"];
    let with = |extra: &[&'static str]| {
        let mut args = import.to_vec();
        args.extend_from_slice(&["--as", "app"]);
        args.extend_from_slice(extra);
        args
    };

    // Found: the one directory that holds the graph's files.
    assert_eq!(
        ok(&a, &with(&[])),
        json!({"graph": "app", "nodes": 2, "edges": 1, "located": 1,
               "skipped_nodes": 0, "skipped_edges": 0, "prefix": "src"})
    );
    assert_eq!(
        text(&a, &with(&[])),
        "Imported graph app: nodes 2, edges 1, located 1; skipped: nodes 0, edges 0; \
         source files under src/\n"
    );
    let reached = format!(
        "{cites} fact inferred [global] The parser keeps comments\n  \
         -locates-> g:app:a_rs a.rs (src/a.rs)\n"
    );
    let path = ["memory", "graph", "path", cites.as_str(), "g:app:a_rs"];
    assert_eq!(text(&a, &path), reached);

    // None, when told so: the bare name matches no citation.
    assert_eq!(
        ok(&a, &with(&["--prefix", ""])),
        json!({"graph": "app", "nodes": 2, "edges": 1, "located": 0,
               "skipped_nodes": 0, "skipped_edges": 0})
    );
    assert_eq!(
        text(&a, &with(&["--prefix", ""])),
        "Imported graph app: nodes 2, edges 1, located 0; skipped: nodes 0, edges 0\n"
    );
    assert_eq!(ok(&a, &path)["found"], false);
    // The one given, whatever is on the disk.
    assert_eq!(ok(&a, &with(&["--prefix", "lib/"]))["prefix"], json!("lib"));
    assert_eq!(
        ok(&a, &["memory", "graph", "explain", "g:app:a_rs"])["nodes"][0]["source_file"],
        "lib/a.rs"
    );
    let given = ok(&a, &with(&["--prefix", "src"]));
    assert_eq!(
        (&given["located"], &given["prefix"]),
        (&json!(1), &json!("src"))
    );
    assert_eq!(text(&a, &path), reached);

    // Found without a word; a prefix that is given is not looked for.
    assert_eq!(a.run(&with(&[]), "").ok().stderr, "");
    std::fs::remove_file(dir.path().join("src/a.rs")).unwrap();
    assert_eq!(a.run(&with(&["--prefix", "src"]), "").ok().stderr, "");
    assert_eq!(a.run(&with(&["--prefix", ""]), "").ok().stderr, "");
    // Deeper than one directory.
    std::fs::create_dir_all(dir.path().join("crates/parser/src")).unwrap();
    std::fs::write(dir.path().join("crates/parser/src/a.rs"), "").unwrap();
    assert_eq!(ok(&a, &with(&[]))["prefix"], "crates/parser/src");

    // Nothing found: the files are in two directories, or in none. The
    // graph is imported as it is, and a note says what may be missing.
    std::fs::create_dir_all(dir.path().join("docs")).unwrap();
    std::fs::write(dir.path().join("docs/a.rs"), "").unwrap();
    std::fs::write(dir.path().join("src/a.rs"), "").unwrap();
    let not_found = "note: the files the graph names were not found around \
                     graphify-out/graph.json, so memories that cite paths may not reach it; \
                     --prefix DIR says where they are\n";
    let run = a.run(&with_json(&with(&[])), "").ok();
    let unsure = run.json();
    assert_eq!(
        (&unsure["located"], unsure.get("prefix")),
        (&json!(0), None)
    );
    assert_eq!(run.stderr, not_found);
    graphify_out(dir.path(), &file_graph("gone/b.rs"));
    let run = a.run(&with(&[]), "").ok();
    assert_eq!(run.stderr, not_found);
    assert!(!run.stdout.contains("source files under"), "{}", run.stdout);
    // As written from the root: nothing was dropped.
    graphify_out(dir.path(), &file_graph("src/a.rs"));
    let whole = ok(&a, &with(&[]));
    assert_eq!((&whole["located"], whole.get("prefix")), (&json!(1), None));
    assert_eq!(text(&a, &path), reached);
}

#[test]
fn an_import_in_a_checkout_names_files_from_its_top() {
    let fake = Fake::start();
    let repo = checkout();
    // graphify ran in `svc/`, a directory of the checkout, whose code is
    // under `svc/src/`; memories cite files from the checkout's top.
    let service = repo.path().join("svc");
    std::fs::create_dir_all(service.join("src")).unwrap();
    std::fs::write(service.join("src/a.rs"), "fn parse() {}\n").unwrap();
    graphify_out(&service, &file_graph("a.rs"));
    let a = agent(&fake, repo.path(), "agent-a", "s-1");
    ok(&a, &["memory", "init"]);
    let cites = remember(
        &a,
        "The parser keeps comments",
        &["--evidence", "svc/src/a.rs:3"],
    );
    let imported = ok(
        &a,
        &["memory", "graph", "import", "svc/graphify-out/graph.json"],
    );
    assert_eq!(
        imported,
        json!({"graph": "widgets", "nodes": 2, "edges": 1, "located": 1,
               "skipped_nodes": 0, "skipped_edges": 0, "prefix": "svc/src",
               "scope": "project:github.com/acme/widgets"})
    );
    let path = ok(
        &a,
        &["memory", "graph", "path", &cites, "g:widgets:a_parse"],
    );
    assert_eq!(
        ids(&path),
        [cites.as_str(), "g:widgets:a_rs", "g:widgets:a_parse"]
    );
    // Written whole from graphify's directory: only its place in the
    // checkout is missing.
    graphify_out(&service, &file_graph("src/a.rs"));
    let from_service = agent(&fake, &service, "agent-a", "s-2");
    assert_eq!(
        text(
            &from_service,
            &["memory", "graph", "import", "graphify-out/graph.json"]
        ),
        "Imported graph widgets: nodes 2, edges 1, located 1; skipped: nodes 0, edges 0; \
         for project:github.com/acme/widgets; source files under svc/\n"
    );
}

/// What `graph status` says of the graph `name`.
fn graph_named(memoire: &Memoire, name: &str) -> Option<Value> {
    ok(memoire, &["memory", "graph", "status"])["graphs"]
        .as_array()
        .unwrap()
        .iter()
        .find(|g| g["name"] == name)
        .cloned()
}

/// A `graph.json` of `count` nodes and one edge: more than one request
/// carries from 1 001 nodes on.
fn many_nodes(dir: &Path, count: usize) -> String {
    let nodes: Vec<Value> = (0..count)
        .map(|i| json!({"id": format!("n{i}"), "label": format!("node {i}")}))
        .collect();
    let links = json!([{"source": "n0", "target": "n1", "relation": "calls"}]);
    write_json(dir, "many.json", &json!({"nodes": nodes, "links": links}))
}

#[test]
fn a_part_that_fails_leaves_a_partial_graph_and_says_so() {
    let (fake, dir, a) = world();
    let file = many_nodes(dir.path(), 1_001);
    let import = ["memory", "graph", "import", file.as_str(), "--as", "app"];
    ok(&a, &import);
    let whole = graph_named(&a, "app").unwrap();
    assert_eq!(whole["nodes"], 1_001);

    // The gateway is busy when the second part of two arrives.
    let busy = json!({"error": {"code": "sqlite_busy", "classification": "transient"}});
    let refuse_next = {
        let fake = fake.clone();
        move |path: &'static str| {
            fake.answer_once(
                "POST",
                &format!("/v1/memoire/databases/memory/{path}"),
                503,
                busy,
            );
        }
    };
    if SQL_PATH {
        // Before the first part's write, wait for the second's: the
        // answer set aside there is the one that write gets.
        let later = fake.clone();
        fake.before_next_write(move || later.before_next_write(move || refuse_next("query")));
    } else {
        // Before the first part's write: the next import request is the
        // second part's.
        fake.before_next_write(move || refuse_next("memory/graph/import"));
    }
    let error = refused(&a, &import, 8);
    assert_eq!(
        (
            &error["code"],
            &error["classification"],
            &error["graph"],
            &error["part"],
            &error["parts"],
            &error["cause"]["code"],
        ),
        (
            &json!("graph_import_partial"),
            &json!("transient"),
            &json!("app"),
            &json!(2),
            &json!(2),
            &json!("sqlite_busy"),
        )
    );
    assert_eq!(
        error["message"],
        "part 2 of 2 of the import failed (the database's writer is busy); the graph app is \
         left partial, `graph status` says \"import under way\": import it again"
    );
    // What the first part stored is there, and said to be unfinished.
    let partial = graph_named(&a, "app").unwrap();
    assert_eq!(
        (&partial["nodes"], &partial["imported_at"]),
        (&json!(1_000), &Value::Null)
    );
    assert!(
        text(&a, &["memory", "graph", "status"])
            .contains("graph     app: nodes 1000, edges 0, import under way\n")
    );
    // Importing it again makes it whole.
    ok(&a, &import);
    let again = graph_named(&a, "app").unwrap();
    assert_eq!(again["nodes"], 1_001);
    assert!(again["imported_at"].is_string());

    // A first part that fails wrote nothing: the failure is its own.
    fake.answer_once(
        "POST",
        if SQL_PATH {
            "/v1/memoire/databases/memory/query"
        } else {
            "/v1/memoire/databases/memory/memory/graph/import"
        },
        503,
        json!({"error": {"code": "sqlite_busy", "classification": "transient"}}),
    );
    let error = refused(&a, &import, 8);
    assert_eq!(error["code"], "sqlite_busy");
    assert_eq!(graph_named(&a, "app").unwrap()["nodes"], 1_001);
}

#[test]
fn an_import_that_another_one_replaced_stops() {
    let (fake, dir, a) = world();
    let file = many_nodes(dir.path(), 1_001);
    let other = agent(&fake, dir.path(), "agent-b", "s-2");
    let small = write_json(dir.path(), "small.json", &graph_json());
    // Between the two parts of one import, another import of the graph
    // starts and finishes.
    let later = fake.clone();
    fake.before_next_write(move || {
        later.before_next_write(move || {
            ok(
                &other,
                &["memory", "graph", "import", &small, "--as", "app"],
            );
        });
    });
    let error = refused(&a, &["memory", "graph", "import", &file, "--as", "app"], 6);
    assert_eq!(
        (&error["code"], &error["classification"], &error["graph"]),
        (
            &json!("memory_graph_conflict"),
            &json!("conflict"),
            &json!("app")
        )
    );
    // The other import's graph is whole; nothing of the first is in it.
    let kept = graph_named(&a, "app").unwrap();
    assert_eq!((&kept["nodes"], &kept["edges"]), (&json!(2), &json!(1)));
    assert!(kept["imported_at"].is_string());
}

#[test]
fn extract_kills_a_command_that_runs_past_its_timeout() {
    let (fake, dir, a) = world();
    let hangs = remember(&a, "The gateway rate limiter drops bursts", &[]);
    // A model behind a pipeline, as a wrapper script starts one: it would
    // write a file three seconds on, were it left running.
    let marker = dir.path().join("late");
    let a = a.env("MARKER", marker.to_str().unwrap());
    let started = std::time::Instant::now();
    let run = a.run(
        &[
            "memory",
            "graph",
            "extract",
            "--exec",
            "(sleep 3; touch \"$MARKER\") | cat & sleep 60",
            "--timeout",
            "1",
            "--json",
        ],
        "",
    );
    assert!(started.elapsed() < std::time::Duration::from_secs(20));

    assert_eq!(run.code, 1, "{}", run.stderr);
    assert_eq!(run.json(), json!({"annotated": 0, "failed": 1}));
    let failures = errors(&run);
    assert_eq!(
        (&failures[0]["code"], &failures[0]["memory_id"]),
        (&json!("extract_command_timeout"), &json!(hangs))
    );
    assert!(
        failures[0]["message"]
            .as_str()
            .unwrap()
            .contains("--timeout"),
        "{}",
        failures[0]
    );
    assert_eq!(edges(&fake, "model"), 0);
    // A command that answers and ends, leaving a process behind: the
    // answer is recorded at once, and the process ends with the command.
    let left = dir.path().join("left");
    let a = a.env("LEFT", left.to_str().unwrap());
    let answered = std::time::Instant::now();
    let run = a.run(
        &[
            "memory",
            "graph",
            "extract",
            "--exec",
            "cat > /dev/null; (sleep 3; touch \"$LEFT\") & echo '{\"entities\": [\"gateway\"]}'",
            "--json",
        ],
        "",
    );
    assert!(answered.elapsed() < std::time::Duration::from_secs(3));
    assert_eq!(run.code, 0, "{}", run.stderr);
    assert_eq!(run.json(), json!({"annotated": 1, "failed": 0}));
    assert_eq!(edges(&fake, "model"), 1);
    // Past the moment either would have written its file.
    std::thread::sleep(std::time::Duration::from_secs(4));
    for late in [&marker, &left] {
        assert!(
            !late.exists(),
            "{}: a process of the command outlived it",
            late.display()
        );
    }
    for bad in ["0", "3601"] {
        let error = refused(
            &a,
            &[
                "memory",
                "graph",
                "extract",
                "--exec",
                "true",
                "--timeout",
                bad,
            ],
            2,
        );
        assert_eq!(error["code"], "invalid_usage", "{bad}");
    }
}

#[test]
fn a_graph_is_imported_for_the_scope_of_its_checkout() {
    let fake = Fake::start();
    let (repo, elsewhere) = (checkout(), tempfile::tempdir().unwrap());
    let project = "project:github.com/acme/widgets";
    std::fs::create_dir_all(repo.path().join("src")).unwrap();
    std::fs::write(repo.path().join("src/a.rs"), "fn parse() {}\n").unwrap();
    graphify_out(repo.path(), &file_graph("src/a.rs"));
    let inside = agent(&fake, repo.path(), "agent-a", "s-1");
    let outside = agent(&fake, elsewhere.path(), "agent-b", "s-2");
    ok(&inside, &["memory", "init"]);
    // Two memories cite `src/a.rs`: the project's, and another scope's,
    // where the path names another repository's file.
    let ours = remember(
        &inside,
        "The parser keeps comments",
        &["--evidence", "src/a.rs:3"],
    );
    let theirs = remember(
        &inside,
        "The client's parser strips comments",
        &["--scope", "client:acme", "--evidence", "src/a.rs:9"],
    );
    let import = ["memory", "graph", "import", "graphify-out/graph.json"];
    // Whether the memory is linked to the file it cites in the graph.
    let reaches = |memory: &str| {
        let around = ok(&inside, &["memory", "graph", "explain", memory]);
        links(&around).contains(&(memory, "locates", "g:widgets:a_rs", "derived"))
    };
    let scope_of = || graph_named(&inside, "widgets").unwrap()["scope"].clone();

    // Unless told, the scope `remember` writes to in this checkout.
    assert_eq!(
        ok(&inside, &import),
        json!({"graph": "widgets", "nodes": 2, "edges": 1, "located": 1,
               "skipped_nodes": 0, "skipped_edges": 0, "scope": project})
    );
    assert_eq!(
        text(&inside, &import),
        format!(
            "Imported graph widgets: nodes 2, edges 1, located 1; skipped: nodes 0, edges 0; \
             for {project}\n"
        )
    );
    assert_eq!((reaches(&ours), reaches(&theirs)), (true, false));
    assert_eq!(scope_of(), project);
    let status = text(&inside, &["memory", "graph", "status"]);
    assert!(
        status.contains(&format!(
            "graph     widgets [{project}]: nodes 2, edges 1, imported "
        )),
        "{status}"
    );

    // Another scope, by name.
    // It takes the name from the project's graph only when told to.
    let mut named = import.to_vec();
    named.extend_from_slice(&["--scope", "client:acme"]);
    let error = refused(&inside, &named, 6);
    assert_eq!(
        (&error["code"], &error["graph"], &error["scope"]),
        (
            &json!("memory_graph_owned"),
            &json!("widgets"),
            &json!(project)
        )
    );
    assert_eq!(scope_of(), project);
    named.push("--replace");
    let imported = ok(&inside, &named);
    assert_eq!(
        (&imported["located"], &imported["scope"]),
        (&json!(1), &json!("client:acme"))
    );
    assert_eq!((reaches(&ours), reaches(&theirs)), (false, true));

    // No scope: every scope's citations.
    let mut any = import.to_vec();
    any.push("--any-scope");
    assert_eq!(
        refused(&inside, &any, 6)["scope"],
        "client:acme",
        "a graph of no scope is not a scoped one's"
    );
    any.push("--replace");
    let imported = ok(&inside, &any);
    assert_eq!(
        (&imported["located"], imported.get("scope")),
        (&json!(2), None)
    );
    // Its own again: nothing to take over.
    any.pop();
    assert_eq!(
        text(&inside, &any),
        "Imported graph widgets: nodes 2, edges 1, located 2; skipped: nodes 0, edges 0\n"
    );
    assert_eq!((reaches(&ours), reaches(&theirs)), (true, true));
    assert_eq!(scope_of(), Value::Null);
    let status = text(&inside, &["memory", "graph", "status"]);
    assert!(status.contains("graph     widgets: nodes 2,"), "{status}");

    // Outside a checkout there is no scope to send.
    let file = repo.path().join("graphify-out/graph.json");
    let imported = ok(
        &outside,
        &[
            "memory",
            "graph",
            "import",
            file.to_str().unwrap(),
            "--as",
            "widgets",
        ],
    );
    assert_eq!(
        (&imported["located"], imported.get("scope")),
        (&json!(2), None)
    );
    let requests = fake.requests().len();
    for bad in [
        &["--scope", "client:acme", "--any-scope"][..],
        &["--scope", "Not A Scope"],
    ] {
        let mut args = import.to_vec();
        args.extend_from_slice(bad);
        assert_eq!(refused(&inside, &args, 2)["code"], "invalid_usage");
    }
    assert_eq!(fake.requests().len(), requests);
}

#[test]
fn a_graph_keeps_its_name_from_another_project_of_that_name() {
    let fake = Fake::start();
    // Two repositories called `service`: both name their graph after it.
    let (ours, theirs) = (
        checkout_of("git@github.com:Acme/Service.git"),
        checkout_of("git@github.com:Other/Service.git"),
    );
    let first = agent(&fake, ours.path(), "agent-a", "s-1");
    let second = agent(&fake, theirs.path(), "agent-b", "s-2");
    ok(&first, &["memory", "init"]);
    let (our_scope, their_scope) = (
        "project:github.com/acme/service",
        "project:github.com/other/service",
    );
    for (repo, source) in [(&ours, "ours.rs"), (&theirs, "theirs.rs")] {
        std::fs::write(repo.path().join(source), "").unwrap();
        let mut graph = file_graph(source);
        graph["nodes"][0]["label"] = json!(source);
        graphify_out(repo.path(), &graph);
    }
    let import = ["memory", "graph", "import", "graphify-out/graph.json"];
    let held = || {
        let graph = graph_named(&first, "service").unwrap();
        let file = ok(&first, &["memory", "graph", "explain", "g:service:a_rs"]);
        (graph["scope"].clone(), file["nodes"][0]["label"].clone())
    };
    assert_eq!(ok(&first, &import)["scope"], our_scope);
    // A memory declares a link to a node of the first project's graph.
    let memory = remember(&first, "The parser keeps comments", &[]);
    ok(
        &first,
        &[
            "memory",
            "link",
            &memory,
            "g:service:a_parse",
            "--relation",
            "explains",
        ],
    );

    // What the memory declares, as `graph status` counts it and `graph
    // explain` shows it.
    let declared = || {
        let status = ok(&first, &["memory", "graph", "status"]);
        let around = ok(&first, &["memory", "graph", "explain", &memory]);
        let shown: Vec<String> = links(&around)
            .into_iter()
            .filter(|(.., origin)| *origin == "declared")
            .map(|(_, relation, to, _)| format!("{relation} {to}"))
            .collect();
        (status["declared"].clone(), shown)
    };
    let linked = (json!(1), vec!["explains g:service:a_parse".to_owned()]);
    assert_eq!(declared(), linked);

    // The second project's import would put its code under that link:
    // refused, and the first graph is as it was.
    let writes = edges(&fake, "imported");
    let error = refused(&second, &import, 6);
    assert_eq!(
        (
            &error["code"],
            &error["classification"],
            &error["graph"],
            &error["scope"]
        ),
        (
            &json!("memory_graph_owned"),
            &json!("conflict"),
            &json!("service"),
            &json!(our_scope)
        )
    );
    let message = error["message"].as_str().unwrap();
    assert!(
        message.contains("--as") && message.contains("--replace"),
        "{message}"
    );
    assert_eq!(held(), (json!(our_scope), json!("ours.rs")));
    assert_eq!(edges(&fake, "imported"), writes);
    assert_eq!(declared(), linked);

    // Under a name of its own, both are kept.
    let mut other = import.to_vec();
    other.extend_from_slice(&["--as", "other-service"]);
    let imported = ok(&second, &other);
    assert_eq!(
        (&imported["graph"], &imported["scope"]),
        (&json!("other-service"), &json!(their_scope))
    );
    assert_eq!(held(), (json!(our_scope), json!("ours.rs")));
    // Its own project imports it again without a word, and the link to
    // a node that is still there is kept.
    ok(&first, &import);
    ok(&second, &other);
    assert_eq!(declared(), linked);

    // Told to, it takes the name.
    let mut replace = import.to_vec();
    replace.push("--replace");
    assert_eq!(
        text(&second, &replace),
        format!(
            "Imported graph service: nodes 2, edges 1, located 0; skipped: nodes 0, edges 0; \
             for {their_scope}\n"
        )
    );
    assert_eq!(held(), (json!(their_scope), json!("theirs.rs")));
    // The link was to a node of the first project's graph: the node of
    // that id is now another project's code, and the link is gone.
    assert_eq!(declared(), (json!(0), Vec::new()));
    assert_eq!(edges(&fake, "declared"), 0);
    if !SQL_PATH {
        let sent = served(&fake, "POST", "/memory/graph/import");
        let body: Value = serde_json::from_slice(&sent.last().unwrap().body).unwrap();
        assert_eq!(
            (&body["replace"], &body["reset"], &body["scope"]),
            (&json!(true), &json!(true), &json!(their_scope))
        );
    }
    // Now the first project is the one refused.
    assert_eq!(refused(&first, &import, 6)["scope"], their_scope);

    // Removing a graph asks nothing of its scope, wherever it is run.
    assert_eq!(
        ok(&first, &["memory", "graph", "remove", "service"]),
        json!({"graph": "service", "removed": true})
    );
    assert_eq!(
        text(&first, &["memory", "graph", "remove", "other-service"]),
        "Removed graph other-service\n"
    );
    assert_eq!(
        ok(&first, &["memory", "graph", "status"])["graphs"],
        json!([])
    );
    // The name is free again.
    assert_eq!(ok(&first, &import)["scope"], our_scope);
}
