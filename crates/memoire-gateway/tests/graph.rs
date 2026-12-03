//! The memory graph routes through the gateway: links, an imported graph,
//! a model's annotations and the traversals over them, with their
//! refusals and who may call them, on a real host and PostgreSQL.
mod common;

use common::*;
use serde_json::{Value, json};

const SETTINGS: &str = r#"data_dir = "data""#;

/// A caller: a key's `Authorization` header.
struct Key<'a> {
    gateway: &'a Gateway,
    auth: String,
}

impl Key<'_> {
    fn call(&self, method: &str, path: &str, body: Option<Value>) -> (u16, Value) {
        self.gateway.request(
            method,
            &format!("/v1/memoire{path}"),
            &[("authorization", self.auth.as_str())],
            body.as_ref(),
        )
    }

    /// A read route of the store's memory.
    fn get(&self, path: &str) -> (u16, Value) {
        self.call("GET", &format!("/databases/mem/memory{path}"), None)
    }

    /// A write route of the store's memory.
    fn post(&self, path: &str, body: Value) -> (u16, Value) {
        self.call("POST", &format!("/databases/mem/memory{path}"), Some(body))
    }

    /// Remembers `body`; the memory's id.
    fn remember(&self, body: Value) -> String {
        let (status, memory) = self.post("/memories", body);
        assert_eq!(status, 201, "{memory}");
        memory["id"].as_str().unwrap().to_owned()
    }
}

/// A key of `team` with `permissions`.
fn key<'a>(gateway: &'a Gateway, owner: &Member, team: &str, permissions: &[&str]) -> Key<'a> {
    let (status, body) = api_key(gateway, owner, team, permissions, None);
    assert_eq!(status, 201, "{body}");
    Key {
        gateway,
        auth: format!("Bearer {}", body["key"].as_str().unwrap()),
    }
}

const MEMORY: &[&str] = &["memoire.memory.read", "memoire.memory.write"];

/// An id no store holds.
const MISSING: &str = "mem_01JD0Q7ZQ5Y8W1N3K4M5P6R7S8";

/// A gateway's owner and team, with a persistent database `mem` whose
/// store is not initialised.
fn team_with_database(gateway: &Gateway, email: &str, slug: &str) -> (Member, String) {
    let owner = register(gateway, email);
    let team = create_team(gateway, &owner, slug);
    let creator = key(gateway, &owner, &team, &["memoire.databases.create"]);
    let (status, body) = creator.call(
        "POST",
        "/databases",
        Some(json!({"name": "mem", "kind": "persistent"})),
    );
    assert_eq!(status, 201, "{body}");
    (owner, team)
}

/// [`team_with_database`], with the store initialised.
fn setup(gateway: &Gateway, email: &str, slug: &str) -> (Member, String) {
    let (owner, team) = team_with_database(gateway, email, slug);
    let writer = key(gateway, &owner, &team, MEMORY);
    let (status, body) = writer.call("POST", "/databases/mem/memory/init", None);
    assert_eq!(status, 200, "{body}");
    (owner, team)
}

fn code(body: &Value) -> &str {
    body["error"]["code"].as_str().unwrap_or("")
}

/// The details a refused request answers, each a path and a code.
type Details = Vec<(&'static str, &'static str)>;

/// `validation_failed` with `details`, each a path and a code.
fn invalid(details: &[(&str, &str)]) -> Value {
    let details: Vec<Value> = details
        .iter()
        .map(|(path, code)| json!({"path": path, "code": code}))
        .collect();
    json!({"error": {"code": "validation_failed", "classification": "permanent",
                     "details": details}})
}

/// The values of `field` in the objects of `list`, in order.
fn each<'a>(list: &'a Value, field: &str) -> Vec<&'a str> {
    list.as_array()
        .unwrap()
        .iter()
        .map(|item| item[field].as_str().unwrap())
        .collect()
}

/// `relation dst` of the edges from `src` in `edges` whose origin is
/// `origin`, sorted.
fn edges_of(edges: &Value, src: &str, origin: &str) -> Vec<String> {
    let mut found: Vec<String> = edges
        .as_array()
        .unwrap()
        .iter()
        .filter(|e| e["src"] == src && e["origin"] == origin)
        .map(|e| {
            format!(
                "{} {}",
                e["relation"].as_str().unwrap(),
                e["dst"].as_str().unwrap()
            )
        })
        .collect();
    found.sort();
    found
}

/// Three memories: `a` and `b` cite one file, `b` mentions `c`.
fn three(key: &Key<'_>) -> (String, String, String) {
    let c = key.remember(json!({"title": "Snapshots run every six hours", "tags": ["backup"]}));
    let a = key.remember(json!({
        "title": "Restore replaces the database file in place",
        "evidence": ["crates/gateway/src/snapshot.rs:12"], "tags": ["backup"],
    }));
    let b = key.remember(json!({
        "title": "A restore closes every open reader first",
        "body": format!("Needed because of {c}."),
        "evidence": ["crates/gateway/src/snapshot.rs:90"],
    }));
    (a, b, c)
}

#[test]
fn memories_are_linked_by_their_fields_and_by_what_agents_declare() {
    let Some(db) = database() else { return };
    let dir = tempfile::tempdir().unwrap();
    let gateway = Gateway::start(&config(dir.path(), SETTINGS), &db);
    let (owner, team) = setup(&gateway, "links@memoire.test", "links-team");
    let writer = key(&gateway, &owner, &team, MEMORY);
    let reader = key(&gateway, &owner, &team, &["memoire.memory.read"]);

    // The derived edges, written with the memory.
    let a = writer.remember(json!({
        "title": "The gateway keeps one writer per database",
        "tags": ["gateway"], "evidence": ["crates/gateway/src/data.rs:40"],
    }));
    let (status, near) = reader.get(&format!("/graph/explain?node={a}"));
    assert_eq!(status, 200, "{near}");
    assert_eq!(near["seeds"], json!([a]));
    assert_eq!(
        each(&near["nodes"], "id"),
        [&a, "ref:crates/gateway/src/data.rs", "tag:gateway"]
    );
    assert_eq!(
        near["nodes"][0],
        json!({"id": a, "sort": "memory", "label": "The gateway keeps one writer per database",
               "kind": "fact", "status": "inferred", "scope": "global", "depth": 0})
    );
    assert_eq!(
        near["nodes"][1],
        json!({"id": "ref:crates/gateway/src/data.rs", "sort": "ref",
               "label": "crates/gateway/src/data.rs", "depth": 1})
    );
    assert_eq!(
        edges_of(&near["edges"], &a, "derived"),
        ["cites ref:crates/gateway/src/data.rs", "tagged tag:gateway"]
    );
    assert_eq!(near["truncated"], false);

    // A remember carries its links.
    let b = writer.remember(json!({
        "title": "Writes queue behind the single writer",
        "links": [{"to": a, "relation": "elaborates", "note": "more detail"},
                  {"to": "ent:gateway", "relation": "about", "note": null}],
        "agent": "agent-a", "session": "s-1",
    }));
    let (_, near) = reader.get(&format!("/graph/explain?node={b}"));
    assert_eq!(
        edges_of(&near["edges"], &b, "declared"),
        ["about ent:gateway".to_owned(), format!("elaborates {a}")]
    );
    let elaborates = near["edges"]
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["relation"] == "elaborates")
        .unwrap();
    assert_eq!(
        *elaborates,
        json!({"src": b, "dst": a, "relation": "elaborates", "origin": "declared",
               "score": 1.0, "note": "more detail"})
    );
    // A link to what the store does not hold refuses the whole memory.
    for (to, refusal) in [
        (
            MISSING,
            json!({"error": {"code": "memory_not_found", "classification": "permanent"},
                   "data": {"id": MISSING}}),
        ),
        (
            "g:app:x",
            json!({"error": {"code": "memory_node_not_found", "classification": "permanent"},
                   "data": {"node": "g:app:x"}}),
        ),
    ] {
        assert_eq!(
            writer.post(
                "/memories",
                json!({"title": "Never written", "links": [{"to": to, "relation": "about"}]}),
            ),
            (404, refusal),
            "{to}"
        );
    }
    let (_, all) = reader.get("/memories");
    assert_eq!(each(&all["memories"], "id"), [&b, &a]);

    // Link: the edge as stored; the same link again replaces the note.
    let link = format!("/memories/{a}/link");
    let (status, edge) = writer.post(
        &link,
        json!({"to": b, "relation": "depends_on", "note": "the reason",
               "agent": "agent-a", "session": "s-1"}),
    );
    assert_eq!(status, 201, "{edge}");
    assert_eq!(
        edge,
        json!({"src": a, "dst": b, "relation": "depends_on", "origin": "declared",
               "score": 1.0, "confidence": null, "graph": null, "note": "the reason"})
    );
    let (status, again) = writer.post(&link, json!({"to": b, "relation": "depends_on"}));
    assert_eq!(
        (status, again["note"].clone()),
        (201, Value::Null),
        "{again}"
    );
    let (status, held) = reader.get("/graph");
    assert_eq!(status, 200, "{held}");
    assert_eq!(
        held,
        json!({"memories": 2, "pending": 2, "tags": 1, "refs": 1, "entities": 1,
               "declared": 3, "derived": 2, "model": 0, "imported": 0, "graphs": []})
    );
    // The log says who linked what.
    let (_, log) = reader.get("/events");
    let linked: Vec<&Value> = log["events"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|e| e["verb"] == "link")
        .collect();
    assert_eq!(linked.len(), 2, "{log}");
    assert!(linked.iter().all(|e| e["memory_id"] == json!(a)), "{log}");

    // What a link may not reach.
    let not_found = json!({"error": {"code": "memory_not_found", "classification": "permanent"}});
    assert_eq!(
        writer.post(&link, json!({"to": MISSING, "relation": "about"})),
        (
            404,
            json!({"error": {"code": "memory_not_found", "classification": "permanent"},
                   "data": {"id": MISSING}})
        )
    );
    assert_eq!(
        writer.post(&link, json!({"to": "g:app:x", "relation": "about"})),
        (
            404,
            json!({"error": {"code": "memory_node_not_found", "classification": "permanent"},
                   "data": {"node": "g:app:x"}})
        )
    );
    let (status, body) = writer.post(
        &format!("/memories/{MISSING}/link"),
        json!({"to": b, "relation": "about"}),
    );
    assert_eq!((status, code(&body)), (404, "memory_not_found"), "{body}");
    // A path that is no memory id is no memory.
    for (verb, body) in [
        ("link", json!({"to": b, "relation": "about"})),
        ("unlink", json!({"to": b})),
        ("annotate", json!({"rev": 1})),
    ] {
        assert_eq!(
            writer.post(&format!("/memories/not-an-id/{verb}"), body),
            (404, not_found.clone()),
            "{verb}"
        );
    }
    assert_eq!(
        writer.post(&link, json!({"to": a, "relation": "is"})),
        (422, invalid(&[("/to", "invalid")]))
    );

    // A key that may only read declares nothing and removes nothing.
    for (path, body) in [
        (link.clone(), json!({"to": b, "relation": "about"})),
        (format!("/memories/{a}/unlink"), json!({"to": b})),
    ] {
        let (status, answer) = reader.post(&path, body);
        assert_eq!(
            (status, code(&answer)),
            (403, "unauthorized"),
            "{path}: {answer}"
        );
    }

    // Unlink: only the declared edges, of one relation or of all.
    let unlink = format!("/memories/{a}/unlink");
    assert_eq!(
        writer.post(&unlink, json!({"to": b, "relation": "other"})),
        (200, json!({"removed": 0}))
    );
    assert_eq!(
        writer.post(&unlink, json!({"to": b, "session": "s-1"})),
        (200, json!({"removed": 1}))
    );
    assert_eq!(
        writer.post(&unlink, json!({"to": "tag:gateway"})),
        (200, json!({"removed": 0}))
    );
    // An entity goes with the last edge that ends on it.
    assert_eq!(
        writer.post(
            &format!("/memories/{b}/unlink"),
            json!({"to": "ent:gateway", "relation": "about"}),
        ),
        (200, json!({"removed": 1}))
    );
    let (_, held) = reader.get("/graph");
    assert_eq!(
        (
            held["declared"].clone(),
            held["entities"].clone(),
            held["derived"].clone()
        ),
        (json!(1), json!(0), json!(2))
    );

    // A cited file is one node whatever line a link names in it.
    let (status, edge) = writer.post(
        &link,
        json!({"to": "ref:crates/gateway/src/data.rs:99", "relation": "about"}),
    );
    assert_eq!(
        (status, edge["dst"].clone()),
        (201, json!("ref:crates/gateway/src/data.rs")),
        "{edge}"
    );
    let (_, held) = reader.get("/graph");
    assert_eq!(
        (held["refs"].clone(), held["declared"].clone()),
        (json!(1), json!(2))
    );
    assert_eq!(
        writer.post(&unlink, json!({"to": "ref:crates/gateway/src/data.rs:7"})),
        (200, json!({"removed": 1}))
    );
    // A link that is already gone is no error, and no event.
    assert_eq!(
        writer.post(&unlink, json!({"to": "ref:crates/gateway/src/data.rs:7"})),
        (200, json!({"removed": 0}))
    );
    let (_, log) = reader.get("/events");
    let unlinked = log["events"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|e| e["verb"] == "unlink")
        .count();
    assert_eq!(unlinked, 3, "{log}");

    // A forgotten memory takes no new link, and gives none back.
    let (status, _) = writer.post(&format!("/memories/{a}/forget"), json!({"reason": "wrong"}));
    assert_eq!(status, 200);
    for (path, body) in [
        (&link, json!({"to": b, "relation": "about"})),
        (&unlink, json!({"to": b})),
    ] {
        let (status, answer) = writer.post(path, body);
        assert_eq!(
            (status, code(&answer)),
            (409, "memory_not_current"),
            "{path}: {answer}"
        );
    }
}

#[test]
fn traversals_read_the_graph_from_words_a_node_or_two() {
    let Some(db) = database() else { return };
    let dir = tempfile::tempdir().unwrap();
    let gateway = Gateway::start(&config(dir.path(), SETTINGS), &db);
    let (owner, team) = setup(&gateway, "walks@memoire.test", "walks-team");
    let writer = key(&gateway, &owner, &team, MEMORY);
    let reader = key(&gateway, &owner, &team, &["memoire.databases.read"]);
    let (a, b, c) = three(&writer);
    let other = writer.remember(json!({
        "title": "Restore drills happen monthly", "scope": "org:acme",
    }));
    let file = "ref:crates/gateway/src/snapshot.rs";

    // Query: every scope without `scope`, else those given.
    let (status, found) = reader.get("/graph/query?query=restore&depth=1");
    assert_eq!(status, 200, "{found}");
    let seeds: Vec<&str> = found["seeds"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| s.as_str().unwrap())
        .collect();
    for id in [&a, &b, &other] {
        assert!(seeds.contains(&id.as_str()), "{id}: {found}");
    }
    // One hop from `b` reaches what it mentions.
    assert!(each(&found["nodes"], "id").contains(&c.as_str()), "{found}");
    let (_, global) = reader.get("/graph/query?query=restore&scope=global");
    let reached = each(&global["nodes"], "id");
    assert!(reached.contains(&a.as_str()), "{global}");
    assert!(!reached.contains(&other.as_str()), "{global}");
    let (_, acme) = reader.get("/graph/query?query=restore&scope=org%3Aacme");
    assert_eq!(acme["seeds"], json!([other]));
    let (_, both) = reader.get("/graph/query?query=restore&scope=org%3Aacme&scope=global");
    for id in [&a, &b, &other] {
        assert!(each(&both["nodes"], "id").contains(&id.as_str()), "{both}");
    }
    // One seed, and a budget that fits little more.
    let (_, one) = reader.get("/graph/query?query=restore+replaces+file&seeds=1&budget=45");
    assert_eq!(one["seeds"].as_array().unwrap()[0], json!(a), "{one}");
    assert_eq!(one["truncated"], true, "{one}");
    // Words that find nothing give an empty answer.
    assert_eq!(
        reader.get("/graph/query?query=zebra"),
        (
            200,
            json!({"seeds": [], "nodes": [], "edges": [], "truncated": false})
        )
    );

    // Explain: by id or by label, one hop unless told.
    let (_, near) = reader.get(&format!("/graph/explain?node={a}"));
    assert_eq!(each(&near["nodes"], "id"), [&a, file, "tag:backup"]);
    let (_, far) = reader.get(&format!("/graph/explain?node={a}&depth=2"));
    let mut reached = each(&far["nodes"], "id");
    reached.sort_unstable();
    let mut expected = vec![a.as_str(), b.as_str(), c.as_str(), file, "tag:backup"];
    expected.sort_unstable();
    assert_eq!(reached, expected);
    let (_, tight) = reader.get(&format!("/graph/explain?node={a}&depth=2&budget=45"));
    assert_eq!(tight["truncated"], true, "{tight}");
    assert_eq!(tight["nodes"][0]["id"], json!(a));
    let (_, by_label) = reader.get("/graph/explain?node=the+snapshot.rs+file");
    assert_eq!(by_label["seeds"], json!([file]));
    assert_eq!(
        reader.get("/graph/explain?node=tag%3Anone"),
        (
            404,
            json!({"error": {"code": "memory_node_not_found", "classification": "permanent"},
                   "data": {"node": "tag:none"}})
        )
    );
    assert_eq!(
        reader.get(&format!("/graph/explain?node={MISSING}")),
        (
            404,
            json!({"error": {"code": "memory_not_found", "classification": "permanent"},
                   "data": {"id": MISSING}})
        )
    );

    // Path: through the file both cite, then the mention.
    let (status, path) = reader.get(&format!("/graph/path?from={a}&to={c}"));
    assert_eq!(status, 200, "{path}");
    assert_eq!(path["found"], true);
    assert_eq!(each(&path["nodes"], "id"), [&a, file, b.as_str(), &c]);
    assert_eq!(
        each(&path["edges"], "relation"),
        ["cites", "cites", "mentions"]
    );
    assert_eq!(
        reader.get(&format!("/graph/path?from={a}&to={c}&max_depth=2")),
        (200, json!({"found": false, "nodes": [], "edges": []}))
    );
    let (_, same) = reader.get(&format!("/graph/path?from={a}&to={a}"));
    assert_eq!(
        (same["found"].clone(), each(&same["nodes"], "id")),
        (json!(true), vec![a.as_str()])
    );
    let (status, body) = reader.get(&format!("/graph/path?from={a}&to=tag%3Anone"));
    assert_eq!(
        (status, code(&body)),
        (404, "memory_node_not_found"),
        "{body}"
    );

    // A tag is an end of a path, never a way through: the tag a memory
    // carries is found, and two memories that only share one, by a link
    // of any name, have no path.
    let (_, to_tag) = reader.get(&format!("/graph/path?from={a}&to=tag%3Abackup"));
    assert_eq!(to_tag["found"], true, "{to_tag}");
    assert_eq!(each(&to_tag["nodes"], "id"), [&a, "tag:backup"]);
    assert_eq!(each(&to_tag["edges"], "relation"), ["tagged"]);
    let left = writer.remember(json!({"title": "Left of a tag"}));
    let right = writer.remember(json!({"title": "Right of a tag"}));
    for memory in [&left, &right] {
        let (status, edge) = writer.post(
            &format!("/memories/{memory}/link"),
            json!({"to": "tag:shared", "relation": "related"}),
        );
        assert_eq!(status, 201, "{edge}");
    }
    assert_eq!(
        reader.get(&format!("/graph/path?from={left}&to={right}")),
        (200, json!({"found": false, "nodes": [], "edges": []}))
    );
    let (_, to_tag) = reader.get(&format!("/graph/path?from={left}&to=tag%3Ashared"));
    assert_eq!(
        (to_tag["found"].clone(), each(&to_tag["edges"], "relation")),
        (json!(true), vec!["related"])
    );

    // A star: two leaves meet at the hub, however many leaves it has.
    let leaves = 400;
    let mut nodes = vec![json!({"id": "hub", "label": "hub"})];
    nodes.extend((0..leaves).map(|i| json!({"id": format!("leaf{i}"), "label": "leaf"})));
    let edges: Vec<Value> = (0..leaves)
        .map(|i| json!({"source": "hub", "target": format!("leaf{i}"), "relation": "calls"}))
        .collect();
    assert_eq!(
        writer.post(
            "/graph/import",
            json!({"graph": "star", "reset": true, "nodes": nodes, "edges": edges, "done": true}),
        ),
        (
            200,
            json!({"graph": "star", "nodes": leaves + 1, "edges": leaves, "located": 0})
        )
    );
    let (status, across) = reader.get("/graph/path?from=g%3Astar%3Aleaf3&to=g%3Astar%3Aleaf397");
    assert_eq!(status, 200, "{across}");
    assert_eq!(across["found"], true, "{across}");
    assert_eq!(
        each(&across["nodes"], "id"),
        ["g:star:leaf3", "g:star:hub", "g:star:leaf397"]
    );
    assert_eq!(each(&across["edges"], "relation"), ["calls", "calls"]);
    assert_eq!(across["nodes"][2]["depth"], 2);
    assert!(across.get("exhausted").is_none(), "{across}");

    // A label is found whole, however short and whatever its case.
    assert_eq!(
        writer.post(
            "/graph/import",
            json!({"graph": "ui", "reset": true, "done": true,
                   "nodes": [{"id": "ui_kit", "label": "UI"}, {"id": "cafe", "label": "Café"}],
                   "edges": [{"source": "ui_kit", "target": "cafe", "relation": "calls"}]}),
        ),
        (
            200,
            json!({"graph": "ui", "nodes": 2, "edges": 1, "located": 0})
        )
    );
    for (node, found) in [
        ("UI", "g:ui:ui_kit"),
        ("ui", "g:ui:ui_kit"),
        ("CAF%C3%89", "g:ui:cafe"),
        ("caf%C3%A9", "g:ui:cafe"),
    ] {
        let (status, near) = reader.get(&format!("/graph/explain?node={node}"));
        assert_eq!(
            (status, near["seeds"].clone()),
            (200, json!([found])),
            "{node}: {near}"
        );
    }
    let (_, kit) = reader.get("/graph/explain?node=UI");
    assert_eq!(each(&kit["nodes"], "label"), ["UI", "Café"]);
    let (status, body) = reader.get("/graph/explain?node=zz");
    assert_eq!(
        (status, body),
        (
            404,
            json!({"error": {"code": "memory_node_not_found", "classification": "permanent"},
                   "data": {"node": "zz"}})
        )
    );

    // A key that reaches nothing of the team's databases reads no graph.
    let stranger = register(&gateway, "walker@memoire.test");
    let elsewhere = create_team(&gateway, &stranger, "walker-team");
    let outsider = key(&gateway, &stranger, &elsewhere, MEMORY);
    let (status, body) = outsider.get("/graph");
    assert_eq!((status, code(&body)), (404, "database_not_found"), "{body}");
}

#[test]
fn an_imported_graph_arrives_in_parts_and_is_read_in_pages() {
    let Some(db) = database() else { return };
    let dir = tempfile::tempdir().unwrap();
    let gateway = Gateway::start(&config(dir.path(), SETTINGS), &db);
    let (owner, team) = setup(&gateway, "imports@memoire.test", "imports-team");
    let writer = key(&gateway, &owner, &team, MEMORY);
    let reader = key(&gateway, &owner, &team, &["memoire.memory.read"]);
    let memory = writer.remember(json!({
        "title": "Restore replaces the database file in place",
        "evidence": ["crates/gateway/src/snapshot.rs:12"],
    }));
    let node = |id: &str, label: &str, file: &str| {
        json!({"id": id, "label": label, "file_type": "code", "source_file": file,
               "source_location": "L1", "community": 0})
    };

    // The first part resets, the last says the graph is whole.
    let first = json!({
        "graph": "app", "reset": true,
        "nodes": [node("snapshot_rs", "snapshot.rs", "crates/gateway/src/snapshot.rs"),
                  node("snapshot_restore", "restore()", "crates/gateway/src/snapshot.rs"),
                  {"id": "lib_rs", "label": "lib.rs"}],
        "agent": "importer", "session": "s-1",
    });
    // A part with `reset` starts an import and answers its generation.
    let start = |part: &Value| {
        let (status, mut answer) = writer.post("/graph/import", part.clone());
        assert_eq!(status, 200, "{answer}");
        let generation = answer["generation"].as_str().unwrap().to_owned();
        answer.as_object_mut().unwrap().remove("generation");
        assert_eq!(
            answer,
            json!({"graph": "app", "nodes": 3, "edges": 0, "located": 0})
        );
        generation
    };
    let replaced = start(&first);
    let (_, held) = reader.get("/graph");
    assert_eq!(
        held["graphs"],
        json!([{"name": "app", "nodes": 3, "edges": 0, "imported_at": null}])
    );
    let last = |generation: &Value| {
        json!({
            "graph": "app", "generation": generation, "done": true,
            "edges": [{"source": "snapshot_rs", "target": "snapshot_restore",
                       "relation": "contains", "confidence": "EXTRACTED"},
                      {"source": "lib_rs", "target": "snapshot_rs",
                       "relation": "imports", "score": 0.5}],
        })
    };
    // Every other part names the import it continues.
    let mut unnamed = last(&Value::Null);
    unnamed.as_object_mut().unwrap().remove("generation");
    for (part, why) in [
        (unnamed, "required"),
        (last(&Value::Null), "required"),
        (last(&json!(7)), "invalid"),
        (last(&json!([replaced])), "invalid"),
        (last(&json!("")), "invalid"),
    ] {
        assert_eq!(
            writer.post("/graph/import", part.clone()),
            (422, invalid(&[("/generation", why)])),
            "{part}"
        );
    }
    // A part of an import that another `reset` replaced, or of one the
    // store never started, is refused; nothing of it is stored.
    let conflict = json!({"error": {"code": "memory_graph_conflict", "classification": "conflict"},
                          "data": {"graph": "app"}});
    let generation = start(&first);
    assert_ne!(generation, replaced);
    for stale in [replaced.as_str(), "01JD0Q7ZQ5Y8W1N3K4M5P6R7S8"] {
        assert_eq!(
            writer.post("/graph/import", last(&json!(stale))),
            (409, conflict.clone()),
            "{stale}"
        );
    }
    let (_, held) = reader.get("/graph");
    assert_eq!(
        held["graphs"],
        json!([{"name": "app", "nodes": 3, "edges": 0, "imported_at": null}])
    );
    // The last part says the graph is whole, and answers no generation.
    assert_eq!(
        writer.post("/graph/import", last(&json!(generation))),
        (
            200,
            json!({"graph": "app", "nodes": 3, "edges": 2, "located": 1})
        )
    );
    // The import is over: a part that names it again is refused.
    assert_eq!(
        writer.post(
            "/graph/import",
            json!({"graph": "app", "generation": generation,
                   "nodes": [{"id": "late_rs", "label": "late.rs"}]}),
        ),
        (409, conflict)
    );
    let (status, held) = reader.get("/graph");
    assert_eq!(status, 200, "{held}");
    assert!(
        held["graphs"][0]["imported_at"].is_string(),
        "{}",
        held["graphs"]
    );
    assert_eq!(
        (
            held["memories"].clone(),
            held["refs"].clone(),
            held["derived"].clone(),
            held["imported"].clone(),
            held["graphs"][0]["edges"].clone(),
        ),
        (json!(1), json!(1), json!(2), json!(2), json!(2))
    );

    // The nodes, page by page.
    let mut nodes = Vec::new();
    let (mut after, mut pages) = (0, 0);
    loop {
        let (status, page) = reader.get(&format!("/graph/nodes?limit=3&after={after}"));
        assert_eq!(status, 200, "{page}");
        nodes.extend(page["nodes"].as_array().unwrap().clone());
        pages += 1;
        match page["next_after"].as_i64() {
            Some(next) => after = next,
            None => break,
        }
    }
    assert_eq!(pages, 2);
    let mut ids: Vec<&str> = nodes.iter().map(|n| n["id"].as_str().unwrap()).collect();
    ids.sort_unstable();
    assert_eq!(
        ids,
        [
            "g:app:lib_rs",
            "g:app:snapshot_restore",
            "g:app:snapshot_rs",
            "ref:crates/gateway/src/snapshot.rs"
        ]
    );
    let restore = nodes
        .iter()
        .find(|n| n["id"] == "g:app:snapshot_restore")
        .unwrap();
    assert_eq!(
        *restore,
        json!({"id": "g:app:snapshot_restore", "sort": "graph", "label": "restore()",
               "graph": "app", "file_type": "code",
               "source_file": "crates/gateway/src/snapshot.rs", "source_location": "L1",
               "community": 0})
    );
    let (_, whole) = reader.get("/graph/nodes");
    assert_eq!(
        (
            whole["nodes"].as_array().unwrap().len(),
            whole["next_after"].clone()
        ),
        (4, Value::Null)
    );

    // The edges, one by one: what the memory cites, the file it names in
    // the graph, and the graph's own.
    let mut edges = Vec::new();
    let mut after = 0;
    loop {
        let (status, page) = reader.get(&format!("/graph/edges?limit=1&after={after}"));
        assert_eq!(status, 200, "{page}");
        edges.extend(page["edges"].as_array().unwrap().clone());
        match page["next_after"].as_i64() {
            Some(next) => after = next,
            None => break,
        }
    }
    let mut relations: Vec<&str> = edges
        .iter()
        .map(|e| e["relation"].as_str().unwrap())
        .collect();
    relations.sort_unstable();
    assert_eq!(relations, ["cites", "contains", "imports", "locates"]);
    let contains = edges.iter().find(|e| e["relation"] == "contains").unwrap();
    assert_eq!(
        *contains,
        json!({"src": "g:app:snapshot_rs", "dst": "g:app:snapshot_restore",
               "relation": "contains", "origin": "imported", "score": 1.0,
               "confidence": "EXTRACTED", "graph": "app", "note": null})
    );
    let imports = edges.iter().find(|e| e["relation"] == "imports").unwrap();
    assert_eq!(
        (imports["score"].clone(), imports["confidence"].clone()),
        (json!(0.5), Value::Null)
    );

    // The memory that cites the file is located at the node that stands
    // for it, and from there reaches the function.
    let locates = edges.iter().find(|e| e["relation"] == "locates").unwrap();
    assert_eq!(
        *locates,
        json!({"src": memory, "dst": "g:app:snapshot_rs", "relation": "locates",
               "origin": "derived", "score": locates["score"], "confidence": null,
               "graph": "app", "note": null})
    );
    let (_, path) = reader.get(&format!(
        "/graph/path?from={memory}&to=g%3Aapp%3Asnapshot_restore"
    ));
    assert_eq!(path["found"], true, "{path}");
    assert_eq!(
        each(&path["nodes"], "id"),
        [&memory, "g:app:snapshot_rs", "g:app:snapshot_restore"]
    );
    assert_eq!(each(&path["edges"], "relation"), ["locates", "contains"]);
    assert_eq!(
        path["nodes"][2]["source_file"],
        "crates/gateway/src/snapshot.rs"
    );
    let (_, near) = reader.get(&format!("/graph/explain?node={memory}"));
    assert_eq!(
        edges_of(&near["edges"], &memory, "derived"),
        [
            "cites ref:crates/gateway/src/snapshot.rs",
            "locates g:app:snapshot_rs"
        ]
    );
    // The file says what it holds, what imports it and which memories
    // cite it.
    let (_, file) = reader.get("/graph/explain?node=g%3Aapp%3Asnapshot_rs");
    let mut around = each(&file["nodes"], "id");
    assert_eq!(around.remove(0), "g:app:snapshot_rs");
    around.sort_unstable();
    let mut expected = vec!["g:app:lib_rs", "g:app:snapshot_restore", memory.as_str()];
    expected.sort_unstable();
    assert_eq!(around, expected);
    // A declared link reaches a node of the graph, and no other.
    let link = format!("/memories/{memory}/link");
    let (status, edge) = writer.post(&link, json!({"to": "g:app:lib_rs", "relation": "about"}));
    assert_eq!(status, 201, "{edge}");
    let (status, body) = writer.post(&link, json!({"to": "g:app:main_rs", "relation": "about"}));
    assert_eq!(
        (status, code(&body)),
        (404, "memory_node_not_found"),
        "{body}"
    );

    // Rebuild computes the derived edges again, a page at a time; it
    // needs no body.
    let rebuilt = json!({"memories": 1, "next_after": null});
    let (status, _, bytes) = gateway.raw(
        "POST",
        "/v1/memoire/databases/mem/memory/graph/rebuild",
        &[("authorization", writer.auth.as_str())],
        None,
    );
    assert_eq!(
        (status, serde_json::from_slice::<Value>(&bytes).unwrap()),
        (200, rebuilt.clone())
    );
    assert_eq!(
        writer.post(
            "/graph/rebuild",
            json!({"after": 0, "agent": "a", "session": "s"})
        ),
        (200, rebuilt)
    );
    assert_eq!(
        writer.post("/graph/rebuild", json!({"after": 1_000_000})),
        (200, json!({"memories": 0, "next_after": null}))
    );
    let (_, after_rebuild) = reader.get("/graph");
    assert_eq!(
        (
            after_rebuild["derived"].clone(),
            after_rebuild["declared"].clone()
        ),
        (json!(2), json!(1))
    );

    // A key that may only read imports nothing and rebuilds nothing.
    for (path, body) in [
        ("/graph/import", first.clone()),
        ("/graph/rebuild", json!({})),
    ] {
        let (status, answer) = reader.post(path, body);
        assert_eq!(
            (status, code(&answer)),
            (403, "unauthorized"),
            "{path}: {answer}"
        );
    }

    // `reset` alone starts an import: the graph's nodes and edges go, the
    // link a memory declared to one of them stays for the node to come
    // back.
    let (status, emptied) = writer.post("/graph/import", json!({"graph": "app", "reset": true}));
    assert_eq!(status, 200, "{emptied}");
    assert!(emptied["generation"].is_string(), "{emptied}");
    assert_eq!(
        (emptied["nodes"].clone(), emptied["edges"].clone()),
        (json!(0), json!(0))
    );
    let (_, held) = reader.get("/graph");
    assert_eq!(
        (
            held["graphs"].clone(),
            held["imported"].clone(),
            held["declared"].clone()
        ),
        (
            json!([{"name": "app", "nodes": 0, "edges": 0, "imported_at": null}]),
            json!(0),
            json!(1)
        )
    );
    // The graph again, whole in one request: the link has its node back.
    let mut whole = first.clone();
    whole["edges"] = last(&Value::Null)["edges"].clone();
    whole["done"] = json!(true);
    assert_eq!(
        writer.post("/graph/import", whole),
        (
            200,
            json!({"graph": "app", "nodes": 3, "edges": 2, "located": 1})
        )
    );
    let (_, about) = reader.get(&format!("/graph/explain?node={memory}"));
    assert_eq!(
        edges_of(&about["edges"], &memory, "declared"),
        ["about g:app:lib_rs"]
    );
    let (_, held) = reader.get("/graph");
    assert_eq!(
        (
            held["declared"].clone(),
            held["derived"].clone(),
            held["imported"].clone()
        ),
        (json!(1), json!(2), json!(2))
    );
    // `reset` and `done` with no node between them remove the graph, and
    // with it the links declared to its nodes and what located its files.
    assert_eq!(
        writer.post(
            "/graph/import",
            json!({"graph": "app", "reset": true, "done": true})
        ),
        (
            200,
            json!({"graph": "app", "nodes": 0, "edges": 0, "located": 0})
        )
    );
    let (_, held) = reader.get("/graph");
    assert_eq!(
        held,
        json!({"memories": 1, "pending": 1, "tags": 0, "refs": 1, "entities": 0,
               "declared": 0, "derived": 1, "model": 0, "imported": 0, "graphs": []})
    );
    let (_, about) = reader.get(&format!("/graph/explain?node={memory}"));
    assert_eq!(
        each(&about["nodes"], "id"),
        [&memory, "ref:crates/gateway/src/snapshot.rs"]
    );

    // A part as large as the engine takes, then one node more.
    let mut nodes: Vec<Value> = (0..1_000)
        .map(|i| json!({"id": format!("n{i}"), "label": format!("node {i}")}))
        .collect();
    let edges: Vec<Value> = (0..2_000)
        .map(|i| {
            json!({"source": format!("n{}", i % 1_000), "target": format!("n{}", (i + 1) % 1_000),
                   "relation": format!("r{}", i / 1_000)})
        })
        .collect();
    assert_eq!(
        writer.post(
            "/graph/import",
            json!({"graph": "big", "reset": true, "nodes": nodes, "edges": edges, "done": true}),
        ),
        (
            200,
            json!({"graph": "big", "nodes": 1_000, "edges": 2_000, "located": 0})
        )
    );
    let (_, page) = reader.get("/graph/nodes");
    assert_eq!(page["nodes"].as_array().unwrap().len(), 1_000);
    assert!(page["next_after"].is_i64(), "{}", page["next_after"]);
    nodes.push(json!({"id": "one-more", "label": "one more"}));
    let (status, body) = writer.post(
        "/graph/import",
        json!({"graph": "big", "reset": true, "nodes": nodes}),
    );
    assert_eq!((status, code(&body)), (422, "memory_too_large"), "{body}");
    assert_eq!(
        body["data"],
        json!({"field": "nodes", "limit": 1_000, "size": 1_001})
    );
}

#[test]
fn a_graph_of_one_project_meets_that_projects_memories_only() {
    let Some(db) = database() else { return };
    let dir = tempfile::tempdir().unwrap();
    let gateway = Gateway::start(&config(dir.path(), SETTINGS), &db);
    let (owner, team) = setup(&gateway, "scopes@memoire.test", "scopes-team");
    let writer = key(&gateway, &owner, &team, MEMORY);
    let reader = key(&gateway, &owner, &team, &["memoire.memory.read"]);
    let widget = "project:example.com/acme/widget";
    let console = "project:example.com/acme/console";
    // The same relative path is a different file in each repository.
    let whole = |graph: &str, scope: Option<&str>| {
        json!({"graph": graph, "reset": true, "done": true, "scope": scope,
               "nodes": [{"id": "lib", "label": "lib.rs", "source_file": "src/lib.rs"},
                         {"id": "parse", "label": "parse_config()", "source_file": "src/lib.rs"}],
               "edges": [{"source": "lib", "target": "parse", "relation": "contains"}]})
    };
    let import = |graph: &str, scope: Option<&str>| {
        let (status, answer) = writer.post("/graph/import", whole(graph, scope));
        assert_eq!(status, 200, "{answer}");
        assert_eq!(
            (
                answer["nodes"].clone(),
                answer["edges"].clone(),
                answer.get("generation")
            ),
            (json!(2), json!(1), None),
            "{answer}"
        );
        answer["located"].as_i64().unwrap()
    };
    assert_eq!(import("widget", Some(widget)), 0);
    assert_eq!(import("console", Some(console)), 0);
    let cites = |title: &str, scope: &str| {
        writer.remember(json!({"title": title, "scope": scope, "evidence": ["src/lib.rs:7"]}))
    };
    let in_widget = cites("The widget's root", widget);
    let in_console = cites("The console's root", console);
    let elsewhere = cites("Some other root", "global");
    let located = |id: &str| -> Vec<String> {
        let (status, near) = reader.get(&format!("/graph/explain?node={id}"));
        assert_eq!(status, 200, "{near}");
        edges_of(&near["edges"], id, "derived")
            .into_iter()
            .filter(|edge| edge.starts_with("locates"))
            .collect()
    };
    let cited_by = |node: &str| -> Vec<String> {
        let (status, near) = reader.get(&format!("/graph/explain?node={node}"));
        assert_eq!(status, 200, "{near}");
        let mut memories: Vec<String> = each(&near["nodes"], "id")
            .into_iter()
            .filter(|id| id.starts_with("mem_"))
            .map(str::to_owned)
            .collect();
        memories.sort();
        memories
    };
    let sorted = |ids: &[&String]| {
        let mut ids: Vec<String> = ids.iter().map(|id| (*id).clone()).collect();
        ids.sort();
        ids
    };

    // A memory is located as it is written, in its own project's graph.
    assert_eq!(located(&in_widget), ["locates g:widget:lib"]);
    assert_eq!(located(&in_console), ["locates g:console:lib"]);
    assert!(located(&elsewhere).is_empty());
    assert_eq!(cited_by("g%3Awidget%3Alib"), sorted(&[&in_widget]));
    let (_, path) = reader.get(&format!("/graph/path?from={in_widget}&to=g%3Awidget%3Alib"));
    assert_eq!(
        (path["found"].clone(), each(&path["edges"], "relation")),
        (json!(true), vec!["locates"])
    );
    // An import finds the memories written before it, of its scope alone.
    assert_eq!(import("widget", Some(widget)), 1);
    assert_eq!(located(&in_widget), ["locates g:widget:lib"]);
    assert_eq!(located(&in_console), ["locates g:console:lib"]);
    assert!(located(&elsewhere).is_empty());

    // A graph without a scope is anyone's.
    assert_eq!(import("shared", None), 3);
    assert_eq!(
        located(&in_widget),
        ["locates g:shared:lib", "locates g:widget:lib"]
    );
    assert_eq!(
        located(&in_console),
        ["locates g:console:lib", "locates g:shared:lib"]
    );
    assert_eq!(located(&elsewhere), ["locates g:shared:lib"]);
    assert_eq!(
        cited_by("g%3Ashared%3Alib"),
        sorted(&[&in_widget, &in_console, &elsewhere])
    );
    assert_eq!(cited_by("g%3Aconsole%3Alib"), sorted(&[&in_console]));

    // A link declared to a cited text is located like a citation, and
    // taking it back takes the code with it.
    let bare = writer.remember(json!({"title": "Says nothing of files", "scope": widget}));
    let (status, edge) = writer.post(
        &format!("/memories/{bare}/link"),
        json!({"to": "ref:src/lib.rs:40", "relation": "about"}),
    );
    assert_eq!(status, 201, "{edge}");
    assert_eq!(
        located(&bare),
        ["locates g:shared:lib", "locates g:widget:lib"]
    );
    assert_eq!(
        writer.post(
            &format!("/memories/{bare}/unlink"),
            json!({"to": "ref:src/lib.rs"})
        ),
        (200, json!({"removed": 1}))
    );
    assert!(located(&bare).is_empty());
    // And it counts whatever its relation is called.
    let (status, edge) = writer.post(
        &format!("/memories/{bare}/link"),
        json!({"to": "ref:src/lib.rs", "relation": "locates"}),
    );
    assert_eq!(status, 201, "{edge}");
    assert_eq!(
        located(&bare),
        ["locates g:shared:lib", "locates g:widget:lib"]
    );
    assert_eq!(
        writer.post(
            &format!("/memories/{bare}/unlink"),
            json!({"to": "ref:src/lib.rs", "relation": "locates"})
        ),
        (200, json!({"removed": 1}))
    );
    assert!(located(&bare).is_empty());

    // Words find the code of the scopes asked for and code of no scope,
    // never another project's.
    let seeds = |scopes: &[&str]| -> Vec<String> {
        let scopes: String = scopes
            .iter()
            .map(|scope| format!("&scope={}", scope.replace(':', "%3A").replace('/', "%2F")))
            .collect();
        let (status, found) = reader.get(&format!(
            "/graph/query?query=parse_config&seeds=8&depth=1{scopes}"
        ));
        assert_eq!(status, 200, "{found}");
        let mut seeds: Vec<String> = found["seeds"]
            .as_array()
            .unwrap()
            .iter()
            .map(|seed| seed.as_str().unwrap().to_owned())
            .collect();
        seeds.sort();
        seeds
    };
    assert_eq!(seeds(&[widget]), ["g:shared:parse", "g:widget:parse"]);
    assert_eq!(seeds(&[console]), ["g:console:parse", "g:shared:parse"]);
    assert_eq!(seeds(&["global"]), ["g:shared:parse"]);
    assert_eq!(
        seeds(&[console, widget]),
        ["g:console:parse", "g:shared:parse", "g:widget:parse"]
    );
    assert_eq!(
        seeds(&[]),
        ["g:console:parse", "g:shared:parse", "g:widget:parse"]
    );

    // The store says which scope each graph is of; an import that
    // started and holds no node yet is listed too, as under way.
    let (status, open) = writer.post(
        "/graph/import",
        json!({"graph": "later", "reset": true, "scope": console}),
    );
    assert_eq!(status, 200, "{open}");
    let (status, held) = reader.get("/graph");
    assert_eq!(status, 200, "{held}");
    let graphs = held["graphs"].as_array().unwrap();
    assert_eq!(
        each(&held["graphs"], "name"),
        ["console", "later", "shared", "widget"]
    );
    assert_eq!(
        graphs[1],
        json!({"name": "later", "nodes": 0, "edges": 0, "imported_at": null, "scope": console})
    );
    assert_eq!(
        (
            graphs[0]["scope"].clone(),
            graphs[2].get("scope"),
            graphs[3]["scope"].clone()
        ),
        (json!(console), None, json!(widget))
    );
    assert!(
        graphs[2]["imported_at"].is_string() && graphs[3]["imported_at"].is_string(),
        "{held}"
    );
    // Three citations, and a place in each graph a memory may be found in.
    assert_eq!(
        (held["derived"].clone(), held["refs"].clone()),
        (json!(8), json!(1))
    );

    // A scope belongs to the part that starts an import, and is a scope.
    let part = |extra: Value| {
        let mut part = json!({"graph": "later", "generation": open["generation"],
                              "nodes": [{"id": "main", "label": "main.rs"}]});
        for (name, value) in extra.as_object().unwrap() {
            part[name] = value.clone();
        }
        part
    };
    // So does `replace`, which is a flag.
    for (body, at, why) in [
        (part(json!({"scope": widget})), "/scope", "not_allowed"),
        (part(json!({"scope": console})), "/scope", "not_allowed"),
        (part(json!({"scope": "Bad Scope"})), "/scope", "invalid"),
        (part(json!({"scope": 7})), "/scope", "invalid"),
        (part(json!({"scope": [widget]})), "/scope", "invalid"),
        (
            json!({"graph": "other", "reset": true, "scope": "Bad Scope"}),
            "/scope",
            "invalid",
        ),
        (
            json!({"graph": "other", "reset": true, "scope": true}),
            "/scope",
            "invalid",
        ),
        (part(json!({"replace": true})), "/replace", "not_allowed"),
        (
            part(json!({"replace": true, "done": true})),
            "/replace",
            "not_allowed",
        ),
        (part(json!({"replace": "yes"})), "/replace", "invalid"),
        (part(json!({"replace": 1})), "/replace", "invalid"),
        (
            json!({"graph": "other", "reset": true, "replace": "true"}),
            "/replace",
            "invalid",
        ),
    ] {
        assert_eq!(
            writer.post("/graph/import", body.clone()),
            (422, invalid(&[(at, why)])),
            "{body}"
        );
    }
    // Nothing of the refused parts was stored, and the import goes on;
    // `replace: false` is the same as none.
    assert_eq!(
        writer.post(
            "/graph/import",
            part(json!({"scope": null, "replace": false, "done": true}))
        ),
        (
            200,
            json!({"graph": "later", "nodes": 1, "edges": 0, "located": 0})
        )
    );
    let (_, held) = reader.get("/graph");
    assert_eq!(
        each(&held["graphs"], "name"),
        ["console", "later", "shared", "widget"]
    );
    assert_eq!(held["graphs"][1]["scope"], json!(console));

    // A name belongs to the scope its graph was imported for: another
    // project's graph of the same name does not take its place, nor does
    // one of no scope, and the graph and the links to it stay as they were.
    let (status, edge) = writer.post(
        &format!("/memories/{in_widget}/link"),
        json!({"to": "g:widget:parse", "relation": "about"}),
    );
    assert_eq!(status, 201, "{edge}");
    let owned = |graph: &str, scope: Value| {
        json!({"error": {"code": "memory_graph_owned", "classification": "conflict"},
               "data": {"graph": graph, "scope": scope}})
    };
    let (_, before) = reader.get("/graph");
    for (graph, scope, holder) in [
        ("widget", Some(console), json!(widget)),
        ("widget", None, json!(widget)),
        ("shared", Some(widget), Value::Null),
    ] {
        assert_eq!(
            writer.post("/graph/import", whole(graph, scope)),
            (409, owned(graph, holder.clone())),
            "{graph} for {scope:?}"
        );
        // A part alone is refused like a whole graph.
        assert_eq!(
            writer.post(
                "/graph/import",
                json!({"graph": graph, "reset": true, "scope": scope, "replace": false}),
            ),
            (409, owned(graph, holder)),
            "{graph} for {scope:?}"
        );
    }
    assert_eq!(reader.get("/graph"), (200, before));
    assert_eq!(
        located(&in_widget),
        ["locates g:shared:lib", "locates g:widget:lib"]
    );
    let (_, near) = reader.get(&format!("/graph/explain?node={in_widget}"));
    assert_eq!(
        edges_of(&near["edges"], &in_widget, "declared"),
        ["about g:widget:parse"]
    );
    // The declared edges the store holds, as `src relation dst`, sorted.
    let declared = || -> Vec<String> {
        let (status, page) = reader.get("/graph/edges");
        assert_eq!((status, page["next_after"].clone()), (200, Value::Null));
        let mut held: Vec<String> = page["edges"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|e| e["origin"] == "declared")
            .map(|e| {
                format!(
                    "{} {} {}",
                    e["src"].as_str().unwrap(),
                    e["relation"].as_str().unwrap(),
                    e["dst"].as_str().unwrap()
                )
            })
            .collect();
        held.sort();
        held
    };
    let (status, edge) = writer.post(
        &format!("/memories/{in_console}/link"),
        json!({"to": "g:console:parse", "relation": "about"}),
    );
    assert_eq!(status, 201, "{edge}");
    let mut links = vec![
        format!("{in_widget} about g:widget:parse"),
        format!("{in_console} about g:console:parse"),
    ];
    links.sort();
    // The same scope again is the same graph, imported again: the link
    // declared to its node is kept.
    assert_eq!(import("widget", Some(widget)), 1);
    assert_eq!(import("shared", None), 3);
    assert_eq!(declared(), links);
    let (_, held) = reader.get("/graph");
    assert_eq!(held["declared"], 2, "{held}");
    let (_, near) = reader.get(&format!("/graph/explain?node={in_widget}"));
    assert_eq!(
        edges_of(&near["edges"], &in_widget, "declared"),
        ["about g:widget:parse"]
    );
    assert!(
        each(&near["nodes"], "id").contains(&"g:widget:parse"),
        "{near}"
    );

    // With `replace`, the name is taken over: the graph is the other
    // project's now, and so are the memories located in it.
    let mut taken = whole("widget", Some(console));
    taken["replace"] = json!(true);
    assert_eq!(
        writer.post("/graph/import", taken),
        (
            200,
            json!({"graph": "widget", "nodes": 2, "edges": 1, "located": 1})
        )
    );
    // The link declared to the first project's node is gone, though the
    // second's graph has a node of that id; the other graph's is not.
    assert_eq!(declared(), [format!("{in_console} about g:console:parse")]);
    let (_, held) = reader.get("/graph");
    assert_eq!(held["declared"], 1, "{held}");
    let (_, near) = reader.get(&format!("/graph/explain?node={in_widget}"));
    assert!(
        edges_of(&near["edges"], &in_widget, "declared").is_empty(),
        "{near}"
    );
    assert!(
        each(&near["nodes"], "id")
            .iter()
            .all(|id| !id.starts_with("g:widget:")),
        "{near}"
    );
    let (_, code_side) = reader.get("/graph/explain?node=g%3Awidget%3Aparse");
    assert_eq!(
        each(&code_side["nodes"], "id"),
        ["g:widget:parse", "g:widget:lib"]
    );
    assert_eq!(located(&in_widget), ["locates g:shared:lib"]);
    assert_eq!(
        located(&in_console),
        [
            "locates g:console:lib",
            "locates g:shared:lib",
            "locates g:widget:lib"
        ]
    );
    let (_, held) = reader.get("/graph");
    assert_eq!(held["graphs"][3]["name"], "widget");
    assert_eq!(held["graphs"][3]["scope"], json!(console));
    assert_eq!(seeds(&[widget]), ["g:shared:parse"]);
    // And a graph of no scope may take a scoped one's name the same way.
    let mut anyones = whole("widget", None);
    anyones["replace"] = json!(true);
    assert_eq!(
        writer.post("/graph/import", anyones),
        (
            200,
            json!({"graph": "widget", "nodes": 2, "edges": 1, "located": 3})
        )
    );
    let (_, held) = reader.get("/graph");
    assert!(held["graphs"][3].get("scope").is_none(), "{held}");
}

#[test]
fn a_model_annotates_the_memories_it_has_not_read() {
    let Some(db) = database() else { return };
    let dir = tempfile::tempdir().unwrap();
    let gateway = Gateway::start(&config(dir.path(), SETTINGS), &db);
    let (owner, team) = setup(&gateway, "models@memoire.test", "models-team");
    let writer = key(&gateway, &owner, &team, MEMORY);
    let reader = key(&gateway, &owner, &team, &["memoire.memory.read"]);
    let (a, b, c) = three(&writer);
    let other = writer.remember(json!({
        "title": "Restore drills happen monthly", "scope": "org:acme",
    }));

    // Pending: oldest first, each with the memories closest to its title.
    let (status, pending) = reader.get("/graph/pending");
    assert_eq!(status, 200, "{pending}");
    assert_eq!(each(&pending["memories"], "id"), [&c, &a, &b, &other]);
    let of_a = &pending["memories"][1];
    assert_eq!(
        (
            of_a["rev"].clone(),
            of_a["kind"].clone(),
            of_a["scope"].clone(),
            of_a["title"].clone(),
            of_a["body"].clone(),
        ),
        (
            json!(1),
            json!("fact"),
            json!("global"),
            json!("Restore replaces the database file in place"),
            json!(""),
        )
    );
    // What a model reads: the tags are not part of it.
    let mut members: Vec<&str> = of_a
        .as_object()
        .unwrap()
        .keys()
        .map(String::as_str)
        .collect();
    members.sort_unstable();
    assert_eq!(
        members,
        ["body", "candidates", "id", "kind", "rev", "scope", "title"]
    );
    let candidates = each(&of_a["candidates"], "id");
    assert!(candidates.contains(&b.as_str()), "{of_a}");
    assert!(!candidates.contains(&a.as_str()), "{of_a}");
    assert!(of_a["candidates"][0]["title"].is_string(), "{of_a}");
    let (_, scoped) = reader.get("/graph/pending?scope=org%3Aacme&scope=client%3Anone");
    assert_eq!(each(&scoped["memories"], "id"), [&other]);
    let (_, first) = reader.get("/graph/pending?limit=1");
    assert_eq!(each(&first["memories"], "id"), [&c]);

    // Annotate: the entities by name, the links to other memories.
    let annotate = format!("/memories/{a}/annotate");
    let reading = json!({
        "rev": 1, "entities": ["Restore", "Database file", "restore"],
        "links": [{"to": b, "relation": "same_topic", "score": 0.9},
                  {"to": c, "relation": "elaborates", "score": null}],
        "agent": "model-x", "session": "s-9",
    });
    let (status, answer) = reader.post(&annotate, reading.clone());
    assert_eq!((status, code(&answer)), (403, "unauthorized"), "{answer}");
    assert_eq!(
        writer.post(&annotate, reading),
        (200, json!({"id": a, "rev": 1, "edges": 4}))
    );
    let (_, near) = reader.get(&format!("/graph/explain?node={a}"));
    assert_eq!(
        edges_of(&near["edges"], &a, "model"),
        [
            "about ent:database-file".to_owned(),
            "about ent:restore".to_owned(),
            format!("elaborates {c}"),
            format!("same_topic {b}"),
        ]
    );
    let scores: Vec<(&str, f64)> = near["edges"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|e| e["origin"] == "model" && e["dst"].as_str().unwrap().starts_with("mem_"))
        .map(|e| {
            (
                e["relation"].as_str().unwrap(),
                e["score"].as_f64().unwrap(),
            )
        })
        .collect();
    assert!(scores.contains(&("same_topic", 0.9)), "{near}");
    assert!(scores.contains(&("elaborates", 0.7)), "{near}");
    let entity = near["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|n| n["id"] == "ent:database-file")
        .unwrap();
    assert_eq!(
        (entity["sort"].clone(), entity["label"].clone()),
        (json!("entity"), json!("database-file"))
    );
    let (_, held) = reader.get("/graph");
    assert_eq!(
        (
            held["pending"].clone(),
            held["entities"].clone(),
            held["model"].clone()
        ),
        (json!(3), json!(2), json!(4))
    );
    let (_, left) = reader.get("/graph/pending");
    assert_eq!(each(&left["memories"], "id"), [&c, &b, &other]);

    // A second reading replaces the first.
    assert_eq!(
        writer.post(&annotate, json!({"rev": 1, "entities": ["Database"]})),
        (200, json!({"id": a, "rev": 1, "edges": 1}))
    );
    let (_, near) = reader.get(&format!("/graph/explain?node={a}"));
    assert_eq!(
        edges_of(&near["edges"], &a, "model"),
        ["about ent:database"]
    );
    // An entity is named by the memory's own title or body: one taken
    // from a candidate's title is refused, and the reading stays as it was.
    for (entities, at) in [
        (json!(["Snapshots"]), "/entities/0"),
        (json!(["Restore", "Open reader"]), "/entities/1"),
        // Its own words, put together in another order.
        (json!(["File database"]), "/entities/0"),
        (json!(["Database file", "Restore file"]), "/entities/1"),
    ] {
        assert_eq!(
            writer.post(&annotate, json!({"rev": 1, "entities": entities})),
            (422, invalid(&[(at, "not_allowed")])),
            "{entities}"
        );
    }
    // A model's link has one of the known relations, never one of its
    // own making.
    for (relation, why) in [("follows", "not_allowed"), ("Same topic", "invalid")] {
        assert_eq!(
            writer.post(
                &annotate,
                json!({"rev": 1, "links": [{"to": b, "relation": relation}]}),
            ),
            (422, invalid(&[("/links/0/relation", why)])),
            "{relation}"
        );
    }
    let (_, near) = reader.get(&format!("/graph/explain?node={a}"));
    assert_eq!(
        edges_of(&near["edges"], &a, "model"),
        ["about ent:database"]
    );
    // A plural names what the text names in the singular.
    assert_eq!(
        writer.post(&annotate, json!({"rev": 1, "entities": ["Database files"]})),
        (200, json!({"id": a, "rev": 1, "edges": 1}))
    );

    // A changed text is pending again, and a reading of the old one is
    // refused.
    let (status, revised) = writer.post(
        &format!("/memories/{a}/revise"),
        json!({"reason": "detail", "body": "New text."}),
    );
    assert_eq!(
        (status, revised["rev"].clone()),
        (200, json!(2)),
        "{revised}"
    );
    let (_, again) = reader.get("/graph/pending");
    let of_a = again["memories"]
        .as_array()
        .unwrap()
        .iter()
        .find(|m| m["id"] == json!(a))
        .unwrap();
    assert_eq!(
        (of_a["rev"].clone(), of_a["body"].clone()),
        (json!(2), json!("New text."))
    );
    assert_eq!(
        writer.post(&annotate, json!({"rev": 1, "entities": ["Database"]})),
        (
            409,
            json!({"error": {"code": "memory_conflict", "classification": "conflict"},
                   "data": {"id": a, "current_rev": 2, "since_rev": 1}})
        )
    );
    // The new text names what the old one did not.
    assert_eq!(
        writer.post(&annotate, json!({"rev": 2, "entities": ["New text"]})),
        (200, json!({"id": a, "rev": 2, "edges": 1}))
    );
    assert_eq!(
        writer.post(&annotate, json!({"rev": 2})),
        (200, json!({"id": a, "rev": 2, "edges": 0}))
    );
    assert_eq!(
        writer.post(&annotate, json!({"rev": 3})),
        (
            422,
            json!({"error": {"code": "validation_failed", "classification": "permanent",
                             "details": [{"path": "/rev", "code": "out_of_range"}]},
                   "data": {"id": a, "rev": 3, "current_rev": 2}})
        )
    );
    let (status, body) = writer.post(
        &format!("/memories/{MISSING}/annotate"),
        json!({"rev": 1, "entities": ["Old"]}),
    );
    assert_eq!((status, code(&body)), (404, "memory_not_found"), "{body}");
}

#[test]
fn malformed_graph_requests_are_refused_field_by_field() {
    let Some(db) = database() else { return };
    let dir = tempfile::tempdir().unwrap();
    let gateway = Gateway::start(&config(dir.path(), SETTINGS), &db);
    let (owner, team) = setup(&gateway, "shapes@memoire.test", "shapes-team");
    let writer = key(&gateway, &owner, &team, MEMORY);
    let a = writer.remember(json!({"title": "The first of two"}));
    let b = writer.remember(json!({"title": "Something else entirely"}));

    // The bodies: the JSON shape here, the values in the engine.
    let link = format!("/memories/{a}/link");
    let unlink = format!("/memories/{a}/unlink");
    let annotate = format!("/memories/{a}/annotate");
    let edge = |extra: Value| {
        let mut edge = json!({"source": "a", "target": "b", "relation": "calls"});
        for (name, value) in extra.as_object().unwrap() {
            edge[name] = value.clone();
        }
        edge
    };
    let cases: Vec<(&str, Value, Details)> = vec![
        // Remember's links.
        (
            "/memories",
            json!({"title": "x", "links": "tag:x"}),
            vec![("/links", "invalid")],
        ),
        (
            "/memories",
            json!({"title": "x", "links": [{"to": "tag:x"}, "tag:x",
                                           {"to": 1, "relation": "about", "why": "?"}]}),
            vec![
                ("/links/0/relation", "required"),
                ("/links/1", "invalid"),
                ("/links/2/why", "unknown_field"),
                ("/links/2/to", "invalid"),
            ],
        ),
        (
            "/memories",
            json!({"title": "x", "links": [{"to": "tag:x", "relation": "about"},
                                           {"to": "nope", "relation": "about"}]}),
            vec![("/links/1/to", "invalid")],
        ),
        (
            "/memories",
            json!({"title": "x", "links": [{"to": "tag:x", "relation": "about", "note": " "}]}),
            vec![("/links/0/note", "invalid")],
        ),
        // Link and unlink.
        (
            &link,
            json!({}),
            vec![("/to", "required"), ("/relation", "required")],
        ),
        (
            &link,
            json!({"to": "tag:x", "relation": "about", "note": 3}),
            vec![("/note", "invalid")],
        ),
        (
            &link,
            json!({"to": "tag:x", "relation": "about", "score": 1}),
            vec![("/score", "unknown_field")],
        ),
        (
            &link,
            json!({"to": "nope", "relation": "about"}),
            vec![("/to", "invalid")],
        ),
        (
            &link,
            json!({"to": "tag:x", "relation": "Bad"}),
            vec![("/relation", "invalid")],
        ),
        (
            &link,
            json!({"to": "tag:x", "relation": "about", "session": "s\u{1}"}),
            vec![("/session", "invalid")],
        ),
        (
            &unlink,
            json!({"relation": "about"}),
            vec![("/to", "required")],
        ),
        (
            &unlink,
            json!({"to": "tag:x", "relation": 1}),
            vec![("/relation", "invalid")],
        ),
        (
            &unlink,
            json!({"to": "tag:x", "note": "n"}),
            vec![("/note", "unknown_field")],
        ),
        // Annotate.
        (&annotate, json!({}), vec![("/rev", "required")]),
        (
            &annotate,
            json!({"rev": "1", "entities": "Restore"}),
            vec![("/rev", "invalid"), ("/entities", "invalid")],
        ),
        (
            &annotate,
            json!({"rev": 1.5, "entities": ["ok", 2]}),
            vec![("/rev", "invalid"), ("/entities/1", "invalid")],
        ),
        (
            &annotate,
            json!({"rev": 1, "links": [{"to": b, "relation": "same_topic", "score": "high"},
                                       {"to": b, "relation": "same_topic", "note": "n"}]}),
            vec![
                ("/links/0/score", "invalid"),
                ("/links/1/note", "unknown_field"),
            ],
        ),
        (
            &annotate,
            json!({"rev": 1, "links": [{"to": b, "relation": "same_topic", "score": 1.5}]}),
            vec![("/links/0/score", "out_of_range")],
        ),
        (
            &annotate,
            json!({"rev": 1, "links": [{"to": "tag:x", "relation": "same_topic"}]}),
            vec![("/links/0/to", "invalid")],
        ),
        (
            &annotate,
            json!({"rev": 1, "entities": ["ok", "--"]}),
            vec![("/entities/1", "invalid")],
        ),
        (&annotate, json!({"rev": 0}), vec![("/rev", "out_of_range")]),
        // Import.
        (
            "/graph/import",
            json!({"nodes": [], "done": 1}),
            vec![("/graph", "required"), ("/done", "invalid")],
        ),
        (
            "/graph/import",
            json!({"graph": "app", "reset": "yes", "nodes": {}, "edges": "none", "part": 2}),
            vec![
                ("/part", "unknown_field"),
                ("/reset", "invalid"),
                ("/nodes", "invalid"),
                ("/edges", "invalid"),
            ],
        ),
        (
            "/graph/import",
            json!({"graph": "app", "nodes": [
                {"id": "a", "label": "A"}, {"id": "b"},
                {"id": "c", "label": "C", "community": "x", "source_file": 4},
                {"id": "d", "label": 7, "norm_label": "d"}, null,
            ]}),
            vec![
                ("/nodes/1/label", "required"),
                ("/nodes/2/source_file", "invalid"),
                ("/nodes/2/community", "invalid"),
                ("/nodes/3/norm_label", "unknown_field"),
                ("/nodes/3/label", "invalid"),
                ("/nodes/4", "invalid"),
            ],
        ),
        (
            "/graph/import",
            json!({"graph": "app", "edges": [
                edge(json!({})), edge(json!({"score": "x"})), edge(json!({"weight": 1})),
                {"source": "a", "relation": 1, "confidence": true},
            ]}),
            vec![
                ("/edges/1/score", "invalid"),
                ("/edges/2/weight", "unknown_field"),
                ("/edges/3/target", "required"),
                ("/edges/3/relation", "invalid"),
                ("/edges/3/confidence", "invalid"),
            ],
        ),
        (
            "/graph/import",
            json!({"graph": "Bad"}),
            vec![("/graph", "invalid")],
        ),
        (
            "/graph/import",
            json!({"graph": "app", "nodes": [{"id": "a", "label": "A"},
                                             {"id": "x", "label": "a\nb"}]}),
            vec![("/nodes/1/label", "invalid")],
        ),
        (
            "/graph/import",
            json!({"graph": "app", "edges": [edge(json!({"confidence": "MAYBE"}))]}),
            vec![("/edges/0/confidence", "invalid")],
        ),
        (
            "/graph/import",
            json!({"graph": "app", "edges": [edge(json!({})), edge(json!({"score": 2}))]}),
            vec![("/edges/1/score", "out_of_range")],
        ),
        // Rebuild.
        (
            "/graph/rebuild",
            json!({"after": "0", "limit": 5, "agent": 1}),
            vec![
                ("/limit", "unknown_field"),
                ("/after", "invalid"),
                ("/agent", "invalid"),
            ],
        ),
    ];
    for (path, body, details) in cases {
        assert_eq!(
            writer.post(path, body.clone()),
            (422, invalid(&details)),
            "{path}: {body}"
        );
    }
    // Nothing of a refused import was stored.
    let (_, held) = writer.get("/graph");
    assert_eq!(held["graphs"], json!([]));

    // A body that is no object, and one that is no JSON.
    assert_eq!(
        writer.post(&link, json!(["tag:x", "about"])),
        (422, invalid(&[("", "invalid")]))
    );
    for path in [link.as_str(), "/graph/import", "/graph/rebuild"] {
        let (status, _, _) = gateway.raw(
            "POST",
            &format!("/v1/memoire/databases/mem/memory{path}"),
            &[("authorization", writer.auth.as_str())],
            Some(("text/plain", b"{}")),
        );
        assert_eq!(status, 415, "{path}");
    }

    // The query strings.
    let path = format!("/graph/path?from={a}&to={b}");
    let queries: Vec<(String, Details)> = vec![
        ("/graph?depth=1".into(), vec![("/depth", "unknown_field")]),
        ("/graph/query".into(), vec![("/query", "required")]),
        (
            "/graph/query?scope=global&seeds=x&depth=1.5&budget=".into(),
            vec![
                ("/query", "required"),
                ("/seeds", "invalid"),
                ("/depth", "invalid"),
                ("/budget", "invalid"),
            ],
        ),
        (
            "/graph/query?query=a&limit=3".into(),
            vec![("/limit", "unknown_field")],
        ),
        (
            "/graph/query?query=a&seeds=0".into(),
            vec![("/seeds", "out_of_range")],
        ),
        (
            "/graph/query?query=a&seeds=21".into(),
            vec![("/seeds", "out_of_range")],
        ),
        (
            "/graph/query?query=a&depth=5".into(),
            vec![("/depth", "out_of_range")],
        ),
        (
            "/graph/query?query=a&budget=50001".into(),
            vec![("/budget", "out_of_range")],
        ),
        (
            "/graph/query?query=a&scope=global&scope=Bad".into(),
            vec![("/scope/1", "invalid")],
        ),
        (
            "/graph/query?query=%2B%2B".into(),
            vec![("/query", "invalid")],
        ),
        ("/graph/explain".into(), vec![("/node", "required")]),
        (
            "/graph/explain?node=tag%3Ax&depth=one".into(),
            vec![("/depth", "invalid")],
        ),
        (
            format!("/graph/explain?node={a}&depth=9"),
            vec![("/depth", "out_of_range")],
        ),
        (
            format!("/graph/explain?node={a}&budget=0"),
            vec![("/budget", "out_of_range")],
        ),
        (
            format!("/graph/explain?node={a}&seeds=2"),
            vec![("/seeds", "unknown_field")],
        ),
        ("/graph/explain?node=".into(), vec![("/node", "invalid")]),
        (
            "/graph/path".into(),
            vec![("/from", "required"), ("/to", "required")],
        ),
        (format!("/graph/path?from={a}"), vec![("/to", "required")]),
        (
            format!("{path}&max_depth=x"),
            vec![("/max_depth", "invalid")],
        ),
        (
            format!("{path}&max_depth=9"),
            vec![("/max_depth", "out_of_range")],
        ),
        (format!("{path}&depth=2"), vec![("/depth", "unknown_field")]),
        ("/graph/nodes?limit=x".into(), vec![("/limit", "invalid")]),
        (
            "/graph/nodes?limit=1001".into(),
            vec![("/limit", "out_of_range")],
        ),
        (
            "/graph/nodes?after=-1".into(),
            vec![("/after", "out_of_range")],
        ),
        (
            "/graph/nodes?scope=global".into(),
            vec![("/scope", "unknown_field")],
        ),
        ("/graph/edges?after=x".into(), vec![("/after", "invalid")]),
        (
            "/graph/edges?limit=0".into(),
            vec![("/limit", "out_of_range")],
        ),
        (
            "/graph/edges?cursor=1".into(),
            vec![("/cursor", "unknown_field")],
        ),
        ("/graph/pending?limit=x".into(), vec![("/limit", "invalid")]),
        (
            "/graph/pending?limit=51".into(),
            vec![("/limit", "out_of_range")],
        ),
        (
            "/graph/pending?scope=Bad".into(),
            vec![("/scope/0", "invalid")],
        ),
        (
            "/graph/pending?after=1".into(),
            vec![("/after", "unknown_field")],
        ),
    ];
    for (query, details) in queries {
        assert_eq!(writer.get(&query), (422, invalid(&details)), "{query}");
    }

    // What is too large says which field and its limit.
    let many: Vec<Value> = (0..13)
        .map(|i| json!({"to": format!("tag:t{i}"), "relation": "about"}))
        .collect();
    let (status, body) = writer.post(
        "/memories",
        json!({"title": "Too many links", "links": many}),
    );
    assert_eq!((status, code(&body)), (422, "memory_too_large"), "{body}");
    assert_eq!(
        body["data"],
        json!({"field": "links", "limit": 12, "size": 13})
    );
}

#[test]
fn a_store_from_before_the_graph_is_refused_until_init_migrates_it() {
    let Some(db) = database() else { return };
    let dir = tempfile::tempdir().unwrap();
    let gateway = Gateway::start(&config(dir.path(), SETTINGS), &db);
    let (owner, team) = team_with_database(&gateway, "older@memoire.test", "older-team");
    let memory = key(&gateway, &owner, &team, MEMORY);
    let sql = key(
        &gateway,
        &owner,
        &team,
        &["memoire.databases.read", "memoire.databases.write"],
    );

    // Version 1, as the previous engine left it, with one memory.
    let id = MISSING;
    let mut statements: Vec<Value> = memoire_memory::schema::MIGRATIONS[0]
        .iter()
        .map(|sql| json!({"sql": sql}))
        .collect();
    statements.push(json!({"sql":
        "INSERT INTO memoire_memory_meta (key, value) VALUES \
           ('schema_version', '1'), ('store_id', 'mst_01JD0Q7ZQ5Y8W1N3K4M5P6R7S8')"}));
    statements.push(json!({
        "sql": "INSERT INTO memoire_memory_memories (id, rev, content_rev, content_principal, \
                  content_session, kind, scope, title, body, tags, evidence, status, \
                  author_principal, author_agent, author_session, created_at, updated_at) \
                VALUES (?1, 1, 1, 'key_a', '', 'fact', 'global', 'Old', '', '[\"legacy\"]', \
                  '[\"src/old.rs:3\"]', 'inferred', 'key_a', '', '', \
                  '2026-11-19T10:00:00.000Z', '2026-11-19T10:00:00.000Z')",
        "params": [id],
    }));
    let (status, body) = sql.call(
        "POST",
        "/databases/mem/query",
        Some(json!({"mode": "write", "transaction": true, "statements": statements})),
    );
    assert_eq!(status, 200, "{body}");

    // Every route but `init` refuses the store, with both versions.
    let older = json!({"error": {"code": "memory_schema_older", "classification": "conflict"},
                       "data": {"store_version": 1, "supported_version": 2}});
    for path in [
        "/graph".to_owned(),
        "/graph/query?query=old".to_owned(),
        format!("/graph/explain?node={id}"),
        format!("/graph/path?from={id}&to=tag%3Alegacy"),
        "/graph/nodes".to_owned(),
        "/graph/edges".to_owned(),
        "/graph/pending".to_owned(),
        "/memories".to_owned(),
    ] {
        assert_eq!(memory.get(&path), (409, older.clone()), "{path}");
    }
    for (path, body) in [
        (
            format!("/memories/{id}/link"),
            json!({"to": "tag:x", "relation": "about"}),
        ),
        (format!("/memories/{id}/unlink"), json!({"to": "tag:x"})),
        (format!("/memories/{id}/annotate"), json!({"rev": 1})),
        (
            "/graph/import".to_owned(),
            json!({"graph": "app", "reset": true}),
        ),
        (
            "/graph/import".to_owned(),
            json!({"graph": "app", "generation": "01JD0Q7ZQ5Y8W1N3K4M5P6R7S8", "done": true}),
        ),
        ("/graph/rebuild".to_owned(), json!({})),
    ] {
        assert_eq!(memory.post(&path, body), (409, older.clone()), "{path}");
    }

    // Init migrates it, and gives the old memory the edges of its fields.
    assert_eq!(
        memory.post("/init", json!({})),
        (
            200,
            json!({"schema_version": 2, "migrated_from": 1,
                   "store_id": "mst_01JD0Q7ZQ5Y8W1N3K4M5P6R7S8"})
        )
    );
    let (status, held) = memory.get("/graph");
    assert_eq!(status, 200, "{held}");
    assert_eq!(
        held,
        json!({"memories": 1, "pending": 1, "tags": 1, "refs": 1, "entities": 0,
               "declared": 0, "derived": 2, "model": 0, "imported": 0, "graphs": []})
    );
    let (_, near) = memory.get(&format!("/graph/explain?node={id}"));
    assert_eq!(
        edges_of(&near["edges"], id, "derived"),
        ["cites ref:src/old.rs", "tagged tag:legacy"]
    );
    assert_eq!(memory.post("/init", json!({})).1["migrated_from"], json!(2));

    // A version 1 engine that read before the migration cannot write
    // after it: its statements name the column version 2 renamed.
    let (status, body) = sql.call(
        "POST",
        "/databases/mem/query",
        Some(json!({"mode": "write", "statements": [
            {"sql": "UPDATE memoire_memory_events SET summary = NULL WHERE 0"},
        ]})),
    );
    assert_eq!((status, code(&body)), (422, "sql_error"), "{body}");

    // An init that stopped before the old memories had all their edges
    // left its marker: the store says so, and the next init finishes.
    let store = json!({"schema_version": 2, "supported_version": 2,
                       "store_id": "mst_01JD0Q7ZQ5Y8W1N3K4M5P6R7S8"});
    assert_eq!(memory.get(""), (200, store.clone()));
    let (status, body) = sql.call(
        "POST",
        "/databases/mem/query",
        Some(json!({"mode": "write", "transaction": true, "statements": [
            {"sql": "DELETE FROM memoire_memory_edges WHERE origin = 'derived'"},
            {"sql": "DELETE FROM memoire_memory_nodes"},
            {"sql": "INSERT INTO memoire_memory_meta (key, value) \
                     VALUES ('graph_derive', 'pending')"},
        ]})),
    );
    assert_eq!(status, 200, "{body}");
    let mut unfinished = store.clone();
    unfinished["init_pending"] = json!(true);
    assert_eq!(memory.get(""), (200, unfinished));
    let (_, held) = memory.get("/graph");
    assert_eq!(
        (held["derived"].clone(), held["tags"].clone()),
        (json!(0), json!(0))
    );
    assert_eq!(memory.post("/init", json!({})).1["migrated_from"], json!(2));
    let (_, near) = memory.get(&format!("/graph/explain?node={id}"));
    assert_eq!(
        edges_of(&near["edges"], id, "derived"),
        ["cites ref:src/old.rs", "tagged tag:legacy"]
    );
    assert_eq!(memory.get(""), (200, store));
}
