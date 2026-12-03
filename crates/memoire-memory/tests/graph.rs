//! The graph against a real SQLite: every verb's SQL runs here as the
//! gateway would run it, one transaction per batch.
use memoire_api::graph::{ImportEdge, ImportNode, LinkInput, ModelLink, Origin, Sort};
use memoire_api::{Column, Params, QueryMode, SqlValue, StatementResult};
use memoire_memory::graph::extract::{self, Annotate};
use memoire_memory::graph::import::{self, Import};
use memoire_memory::graph::walk::{self, Explain, Query};
use memoire_memory::graph::{derive, links};
use memoire_memory::store::Batch;
use memoire_memory::verbs::{self, Remember, Revise};
use memoire_memory::{Backend, BackendError, Error, Labels, Refusal, SqlFailure, retire, schema};
use rusqlite::Connection;
use rusqlite::types::{Value as Bound, ValueRef};
use std::pin::pin;
use std::task::{Context, Poll, Waker};

struct Db {
    conn: Connection,
    principal: &'static str,
    /// SQL another client commits just before the next write batch.
    before_write: std::cell::RefCell<Option<String>>,
}

#[derive(Debug)]
struct Failed {
    statement: usize,
    code: &'static str,
    message: String,
}

impl BackendError for Failed {
    fn sql(&self) -> Option<SqlFailure<'_>> {
        Some(SqlFailure {
            statement: self.statement,
            code: self.code,
            message: &self.message,
        })
    }
}

fn failed(statement: usize, error: &rusqlite::Error) -> Failed {
    let code = match error {
        rusqlite::Error::SqliteFailure(e, _)
            if e.code == rusqlite::ErrorCode::ConstraintViolation =>
        {
            "SQLITE_CONSTRAINT"
        }
        _ => "SQLITE_ERROR",
    };
    Failed {
        statement,
        code,
        message: error.to_string(),
    }
}

impl Backend for Db {
    type Error = Failed;

    async fn run(&self, mode: QueryMode, batch: Batch) -> Result<Vec<StatementResult>, Failed> {
        let (statements, _) = batch.into_parts();
        if mode == QueryMode::Write
            && let Some(sql) = self.before_write.borrow_mut().take()
        {
            self.conn.execute_batch(&sql).unwrap();
        }
        self.conn.execute_batch("BEGIN").unwrap();
        let mut results = Vec::new();
        for (i, statement) in statements.iter().enumerate() {
            match self.one(i, &statement.sql, &statement.params) {
                Ok(result) => results.push(result),
                Err(e) => {
                    self.conn.execute_batch("ROLLBACK").unwrap();
                    return Err(e);
                }
            }
        }
        self.conn.execute_batch("COMMIT").unwrap();
        Ok(results)
    }

    async fn principal(&self) -> Result<String, Failed> {
        Ok(self.principal.to_owned())
    }
}

impl Db {
    fn new() -> Self {
        let db = Self {
            conn: Connection::open_in_memory().unwrap(),
            principal: "key_a",
            before_write: None.into(),
        };
        assert_eq!(ready(schema::migrate(&db)).unwrap(), 0);
        db
    }

    fn one(&self, i: usize, sql: &str, params: &Params) -> Result<StatementResult, Failed> {
        let mut stmt = self.conn.prepare(sql).map_err(|e| failed(i, &e))?;
        let Params::Positional(values) = params else {
            panic!("the engine binds by position");
        };
        // The gateway refuses a statement whose parameters do not match.
        assert_eq!(values.len(), stmt.parameter_count(), "{sql}");
        for (j, value) in values.iter().enumerate() {
            let bound = match value {
                SqlValue::Null => Bound::Null,
                SqlValue::Integer(n) => Bound::Integer(*n),
                SqlValue::Real(x) => Bound::Real(*x),
                SqlValue::Text(s) => Bound::Text(s.clone()),
                SqlValue::Blob(b) => Bound::Blob(b.clone()),
            };
            stmt.raw_bind_parameter(j + 1, bound).unwrap();
        }
        let columns: Vec<Column> = stmt
            .column_names()
            .into_iter()
            .map(|name| Column {
                name: name.to_owned(),
                decltype: None,
            })
            .collect();
        let mut rows = Vec::new();
        {
            let mut cursor = stmt.raw_query();
            while let Some(row) = cursor.next().map_err(|e| failed(i, &e))? {
                rows.push(
                    (0..columns.len())
                        .map(|c| match row.get_ref(c).unwrap() {
                            ValueRef::Null => SqlValue::Null,
                            ValueRef::Integer(n) => SqlValue::Integer(n),
                            ValueRef::Real(x) => SqlValue::Real(x),
                            ValueRef::Text(t) => {
                                SqlValue::Text(String::from_utf8_lossy(t).into_owned())
                            }
                            ValueRef::Blob(b) => SqlValue::Blob(b.to_vec()),
                        })
                        .collect(),
                );
            }
        }
        Ok(StatementResult {
            rows_affected: if columns.is_empty() {
                self.conn.changes()
            } else {
                0
            },
            last_insert_rowid: None,
            columns,
            rows,
        })
    }

    /// The first column of the rows `sql` returns, as text.
    fn column(&self, sql: &str) -> Vec<String> {
        let mut stmt = self.conn.prepare(sql).unwrap();
        let rows = stmt
            .query_map([], |row| {
                Ok(match row.get_ref(0)? {
                    ValueRef::Null => "NULL".to_owned(),
                    ValueRef::Integer(n) => n.to_string(),
                    ValueRef::Real(x) => x.to_string(),
                    ValueRef::Text(t) => String::from_utf8_lossy(t).into_owned(),
                    ValueRef::Blob(_) => "BLOB".to_owned(),
                })
            })
            .unwrap();
        rows.map(Result::unwrap).collect()
    }

    /// `relation dst` of the edges from `src` of `origin`, sorted.
    fn edges(&self, src: &str, origin: &str) -> Vec<String> {
        self.column(&format!(
            "SELECT relation || ' ' || dst FROM memoire_memory_edges \
             WHERE src = '{src}' AND origin = '{origin}' ORDER BY 1"
        ))
    }

    fn nodes(&self) -> Vec<String> {
        self.column("SELECT id FROM memoire_memory_nodes ORDER BY id")
    }

    fn remember(&self, title: &str, input: Remember) -> String {
        let input = Remember {
            title: title.into(),
            scope: input.scope.or(Some("global".into())),
            ..input
        };
        ready(verbs::remember(self, &labels(), input, || None))
            .unwrap()
            .id
    }
}

fn ready<T>(future: impl Future<Output = T>) -> T {
    match pin!(future)
        .as_mut()
        .poll(&mut Context::from_waker(Waker::noop()))
    {
        Poll::Ready(output) => output,
        Poll::Pending => panic!("the test backend never waits"),
    }
}

fn labels() -> Labels {
    Labels {
        agent: "test-model".into(),
        session: "s-1".into(),
    }
}

fn strings(list: &[&str]) -> Vec<String> {
    list.iter().map(|s| (*s).to_owned()).collect()
}

fn refusal<T: std::fmt::Debug>(result: Result<T, Error<Failed>>) -> Refusal {
    match result {
        Err(Error::Refused(refusal)) => refusal,
        other => panic!("not refused: {other:?}"),
    }
}

fn link(to: &str, relation: &str, note: Option<&str>) -> LinkInput {
    LinkInput {
        to: to.into(),
        relation: relation.into(),
        note: note.map(str::to_owned),
    }
}

fn explain(db: &Db, node: &str, depth: i64, budget: i64) -> memoire_api::graph::Subgraph {
    ready(walk::explain(
        db,
        Explain {
            node,
            depth,
            budget,
        },
    ))
    .unwrap()
}

fn ids(graph: &memoire_api::graph::Subgraph) -> Vec<&str> {
    graph.nodes.iter().map(|n| n.id.as_str()).collect()
}

#[test]
fn a_memory_is_linked_to_what_its_fields_name_when_it_is_written() {
    let db = Db::new();
    let first = db.remember(
        "The gateway keeps one writer per database",
        Remember {
            evidence: strings(&["crates/gateway/src/data.rs:40"]),
            tags: strings(&["gateway"]),
            ..Remember::default()
        },
    );
    let second = db.remember(
        "Writes queue behind the single writer",
        Remember {
            body: format!("Follows from {first}."),
            evidence: strings(&["crates/gateway/src/data.rs:88", "cargo test -p gateway"]),
            tags: strings(&["gateway", "latency"]),
            ..Remember::default()
        },
    );
    assert_eq!(
        db.edges(&second, "derived"),
        [
            "cites ref:cargo test -p gateway".to_owned(),
            "cites ref:crates/gateway/src/data.rs".to_owned(),
            format!("mentions {first}"),
            "tagged tag:gateway".to_owned(),
            "tagged tag:latency".to_owned(),
        ]
    );
    // The two memories cite one file: one node.
    assert_eq!(
        db.nodes(),
        [
            "ref:cargo test -p gateway",
            "ref:crates/gateway/src/data.rs",
            "tag:gateway",
            "tag:latency"
        ]
    );

    // A revision replaces the derived edges, and what only they reached goes.
    ready(verbs::revise(
        &db,
        &labels(),
        Revise {
            id: second.clone(),
            body: Some("Rewritten without the reference.".into()),
            evidence: strings(&["crates/gateway/src/data.rs"]),
            tags: strings(&["gateway"]),
            reason: "simpler".into(),
            ..Revise::default()
        },
    ))
    .unwrap();
    assert_eq!(
        db.edges(&second, "derived"),
        ["cites ref:crates/gateway/src/data.rs", "tagged tag:gateway"]
    );
    assert_eq!(
        db.nodes(),
        ["ref:crates/gateway/src/data.rs", "tag:gateway"]
    );
    // A mention of a memory the store does not hold is no edge.
    let third = db.remember(
        "Unrelated",
        Remember {
            body: "See mem_01JD0Q7ZQ5Y8W1N3K4M5P6R7S8.".into(),
            ..Remember::default()
        },
    );
    assert!(db.edges(&third, "derived").is_empty());
}

#[test]
fn agents_declare_links_and_take_them_back() {
    let db = Db::new();
    let a = db.remember(
        "Deploys pin every service to the build node",
        Remember::default(),
    );
    let b = db.remember(
        "Images only exist on the node that built them",
        Remember::default(),
    );
    let edge = ready(links::link(
        &db,
        &labels(),
        &a,
        &link(&b, "depends_on", Some("the reason for the pin")),
    ))
    .unwrap();
    assert_eq!(
        (
            edge.src.as_str(),
            edge.dst.as_str(),
            edge.origin,
            edge.score
        ),
        (a.as_str(), b.as_str(), Origin::Declared, 1.0)
    );
    assert_eq!(edge.note.as_deref(), Some("the reason for the pin"));
    // The same link again replaces the note.
    let again = ready(links::link(
        &db,
        &labels(),
        &a,
        &link(&b, "depends_on", None),
    ))
    .unwrap();
    assert_eq!(again.note, None);
    assert_eq!(db.edges(&a, "declared"), [format!("depends_on {b}")]);
    // An entity is made by the link that names it.
    ready(links::link(
        &db,
        &labels(),
        &a,
        &link("ent:swarm", "about", None),
    ))
    .unwrap();
    assert_eq!(db.nodes(), ["ent:swarm"]);
    assert_eq!(
        db.column("SELECT verb || ' ' || summary FROM memoire_memory_events WHERE verb = 'link' ORDER BY seq"),
        [
            format!("link depends_on {b}: the reason for the pin"),
            format!("link depends_on {b}"),
            "link about ent:swarm".to_owned(),
        ]
    );

    assert_eq!(
        refusal(ready(links::link(
            &db,
            &labels(),
            &a,
            &link(&a, "is", None)
        )))
        .detail(),
        Some(("/to".into(), "invalid"))
    );
    let missing = "mem_01JD0Q7ZQ5Y8W1N3K4M5P6R7S8";
    assert_eq!(
        refusal(ready(links::link(
            &db,
            &labels(),
            &a,
            &link(missing, "is", None)
        )))
        .code(),
        "memory_not_found"
    );
    assert_eq!(
        refusal(ready(links::link(
            &db,
            &labels(),
            &a,
            &link("g:app:x", "is", None)
        ))),
        Refusal::NodeNotFound {
            node: "g:app:x".into()
        }
    );
    assert_eq!(
        refusal(ready(links::link(
            &db,
            &labels(),
            missing,
            &link(&b, "is", None)
        )))
        .code(),
        "memory_not_found"
    );

    assert_eq!(
        ready(links::unlink(&db, &labels(), &a, "ent:swarm", None)).unwrap(),
        1
    );
    assert!(db.nodes().is_empty());
    assert_eq!(
        ready(links::unlink(&db, &labels(), &a, &b, Some("other"))).unwrap(),
        0
    );
    assert_eq!(
        ready(links::unlink(&db, &labels(), &a, &b, Some("depends_on"))).unwrap(),
        1
    );
    assert!(db.edges(&a, "declared").is_empty());

    // A far end purged between the check and the write: no link, no note
    // and no event about it stay.
    let gone = db.remember("Purged in between", Remember::default());
    *db.before_write.borrow_mut() = Some(format!(
        "DELETE FROM memoire_memory_memories WHERE id = '{gone}'"
    ));
    let raced = ready(links::link(
        &db,
        &labels(),
        &a,
        &link(&gone, "elaborates", Some("quotes it")),
    ));
    assert_eq!(refusal(raced).code(), "memory_not_found");
    assert!(db.edges(&a, "declared").is_empty());
    assert_eq!(
        db.column("SELECT count(*) FROM memoire_memory_events WHERE summary LIKE '%quotes it%'"),
        ["0"]
    );

    // A forgotten memory takes no new link, and its own are gone.
    ready(links::link(
        &db,
        &labels(),
        &a,
        &link("ent:swarm", "about", None),
    ))
    .unwrap();
    ready(retire::forget(&db, &labels(), &a, "wrong")).unwrap();
    assert!(db.edges(&a, "declared").is_empty());
    assert!(db.nodes().is_empty());
    assert_eq!(
        refusal(ready(links::link(
            &db,
            &labels(),
            &a,
            &link(&b, "is", None)
        )))
        .code(),
        "memory_not_current"
    );
}

#[test]
fn a_remember_carries_its_links() {
    let db = Db::new();
    let a = db.remember("The first", Remember::default());
    let b = db.remember(
        "The second",
        Remember {
            links: vec![
                link(&a, "elaborates", Some("more detail")),
                link("ent:gateway", "about", None),
            ],
            ..Remember::default()
        },
    );
    assert_eq!(
        db.edges(&b, "declared"),
        ["about ent:gateway".to_owned(), format!("elaborates {a}")]
    );
    let missing = Remember {
        title: "The third".into(),
        scope: Some("global".into()),
        links: vec![link("mem_01JD0Q7ZQ5Y8W1N3K4M5P6R7S8", "elaborates", None)],
        ..Remember::default()
    };
    assert_eq!(
        refusal(ready(verbs::remember(&db, &labels(), missing, || None))).code(),
        "memory_not_found"
    );
    assert_eq!(
        db.column("SELECT count(*) FROM memoire_memory_memories"),
        ["2"]
    );
    let secret = Remember {
        title: "The fourth".into(),
        links: vec![link(
            &a,
            "elaborates",
            Some(&format!(
                "token {}{}",
                ["mz", "k_"].concat(),
                "q7Rx".repeat(6)
            )),
        )],
        ..Remember::default()
    };
    assert_eq!(
        refusal(ready(verbs::remember(&db, &labels(), secret, || None))),
        Refusal::SecretDetected {
            pattern: "memoire_api_key".into(),
            field: "note".into()
        }
    );
}

/// Three memories: `a` and `b` cite one file, `b` mentions `c`.
fn three(db: &Db) -> (String, String, String) {
    let c = db.remember(
        "Snapshots run every six hours",
        Remember {
            tags: strings(&["backup"]),
            ..Remember::default()
        },
    );
    let a = db.remember(
        "Restore replaces the database file in place",
        Remember {
            evidence: strings(&["crates/gateway/src/snapshot.rs:12"]),
            tags: strings(&["backup"]),
            ..Remember::default()
        },
    );
    let b = db.remember(
        "A restore closes every open reader first",
        Remember {
            body: format!("Needed because of {c}."),
            evidence: strings(&["crates/gateway/src/snapshot.rs:90"]),
            ..Remember::default()
        },
    );
    (a, b, c)
}

#[test]
fn explain_reads_a_neighbourhood_within_a_budget() {
    let db = Db::new();
    let (a, b, c) = three(&db);
    let near = explain(&db, &a, 1, 2_000);
    assert_eq!(near.seeds, std::slice::from_ref(&a));
    assert_eq!(
        ids(&near),
        [&a, "ref:crates/gateway/src/snapshot.rs", "tag:backup"]
    );
    assert_eq!(near.nodes[0].depth, 0);
    assert_eq!(near.nodes[0].kind.as_deref(), Some("fact"));
    assert_eq!(near.nodes[1].sort, Sort::Ref);
    assert!(!near.truncated);
    // Surest first: the citation before the tag.
    let relations: Vec<_> = near.edges.iter().map(|e| e.relation.as_str()).collect();
    assert_eq!(relations, ["cites", "tagged"]);

    // Two hops: through the file to `b`, through the tag to `c`.
    let far = explain(&db, &a, 2, 2_000);
    let mut reached = ids(&far);
    reached.sort_unstable();
    let mut expected = vec![
        a.as_str(),
        b.as_str(),
        c.as_str(),
        "ref:crates/gateway/src/snapshot.rs",
        "tag:backup",
    ];
    expected.sort_unstable();
    assert_eq!(reached, expected);
    assert_eq!(far.nodes.iter().find(|n| n.id == b).unwrap().depth, 2);

    // A budget that fits the seed and little more.
    let seed_only = explain(&db, &a, 2, 1);
    assert!(seed_only.truncated && seed_only.nodes.len() == 1);
    let tight = explain(&db, &a, 2, 45);
    assert!(tight.truncated);
    assert!(tight.nodes.len() < far.nodes.len());
    assert_eq!(tight.nodes[0].id, a);

    // A superseded memory is not reached, and nothing is reached through it.
    let replacement = db.remember(
        "A restore waits for readers to finish",
        Remember {
            evidence: strings(&["crates/gateway/src/snapshot.rs:95"]),
            supersedes: Some(b.clone()),
            reason: Some("measured".into()),
            force: true,
            ..Remember::default()
        },
    );
    let after = explain(&db, &a, 2, 2_000);
    assert!(!ids(&after).contains(&b.as_str()));
    // Its replacement is reached by its own edges, not by the old one's.
    assert!(ids(&after).contains(&replacement.as_str()));
    assert!(!ids(&explain(&db, &replacement, 2, 2_000)).contains(&c.as_str()));

    // By label, and what is not there.
    assert_eq!(explain(&db, "tag:backup", 1, 2_000).seeds, ["tag:backup"]);
    assert_eq!(
        explain(&db, "the snapshot.rs file", 1, 2_000).seeds,
        ["ref:crates/gateway/src/snapshot.rs"]
    );
    let lost = ready(walk::explain(
        &db,
        Explain {
            node: "tag:none",
            depth: 1,
            budget: 100,
        },
    ));
    assert_eq!(refusal(lost).code(), "memory_node_not_found");
    let depth = ready(walk::explain(
        &db,
        Explain {
            node: &a,
            depth: 9,
            budget: 100,
        },
    ));
    assert_eq!(
        refusal(depth).detail(),
        Some(("/depth".into(), "out_of_range"))
    );
}

#[test]
fn query_starts_from_what_the_words_find() {
    let db = Db::new();
    let (a, b, c) = three(&db);
    let other = db.remember(
        "Restore drills happen monthly",
        Remember {
            scope: Some("org:acme".into()),
            ..Remember::default()
        },
    );
    let query = |text: &'static str, scopes: Option<&[String]>, depth| {
        ready(walk::query(
            &db,
            Query {
                query: text,
                scopes,
                seeds: 5,
                depth,
                budget: 2_000,
            },
        ))
        .unwrap()
    };
    let found = query("restore", None, 1);
    assert!(found.seeds.contains(&a) && found.seeds.contains(&b));
    assert!(found.seeds.contains(&other));
    // One hop from `b` reaches what it mentions.
    assert!(ids(&found).contains(&c.as_str()));
    let global = strings(&["global"]);
    let scoped = query("restore", Some(&global), 2);
    assert!(!ids(&scoped).contains(&other.as_str()));
    assert!(ids(&scoped).contains(&a.as_str()));
    // What only a memory of another scope cites is no seed.
    db.remember(
        "Elsewhere",
        Remember {
            scope: Some("org:acme".into()),
            evidence: strings(&["docs/quarterly-zebra-report.md"]),
            ..Remember::default()
        },
    );
    assert_eq!(
        query("quarterly", None, 1).seeds,
        ["ref:docs/quarterly-zebra-report.md"]
    );
    assert!(query("quarterly", Some(&global), 1).seeds.is_empty());
    // The fan-out counts what may be reached: memories of another scope
    // under a tag do not take the slots of the three that are asked for.
    let tagged = |title: String, scope: &str| {
        db.remember(
            &title,
            Remember {
                scope: Some(scope.into()),
                tags: strings(&["rollout"]),
                force: true,
                ..Remember::default()
            },
        )
    };
    for i in 0..15 {
        tagged(format!("Unrelated note number {i}"), "org:acme");
    }
    let seed = tagged("Canary first".into(), "global");
    let peers: Vec<String> = (0..3)
        .map(|i| tagged(format!("Peer procedure {i}"), "global"))
        .collect();
    let around = ready(walk::query(
        &db,
        Query {
            query: "canary",
            scopes: Some(&global),
            seeds: 1,
            depth: 2,
            budget: 2_000,
        },
    ))
    .unwrap();
    assert_eq!(around.seeds, std::slice::from_ref(&seed));
    for peer in &peers {
        assert!(ids(&around).contains(&peer.as_str()), "{peer}");
    }
    // Words that find nothing give an empty answer, not an error.
    let nothing = query("okapi", None, 2);
    assert!(nothing.seeds.is_empty() && nothing.nodes.is_empty());
    let empty = ready(walk::query(
        &db,
        Query {
            query: " -- ",
            scopes: None,
            seeds: 5,
            depth: 2,
            budget: 100,
        },
    ));
    assert_eq!(refusal(empty), Refusal::InvalidQuery);
}

#[test]
fn path_finds_the_fewest_hops_and_ignores_shared_tags() {
    let db = Db::new();
    let (a, b, c) = three(&db);
    let path = ready(walk::path(&db, &a, &c, 6)).unwrap();
    assert!(path.found);
    // Through the file both cite, then the mention: never the shared tag.
    let hops: Vec<_> = path.nodes.iter().map(|n| n.id.as_str()).collect();
    assert_eq!(
        hops,
        [&a, "ref:crates/gateway/src/snapshot.rs", b.as_str(), &c]
    );
    let relations: Vec<_> = path.edges.iter().map(|e| e.relation.as_str()).collect();
    assert_eq!(relations, ["cites", "cites", "mentions"]);
    let depths: Vec<_> = path.nodes.iter().map(|n| n.depth).collect();
    assert_eq!(depths, [0, 1, 2, 3]);

    assert!(!ready(walk::path(&db, &a, &c, 2)).unwrap().found);
    // A tag is reached as an end, never passed through.
    let to_tag = ready(walk::path(&db, &a, "tag:backup", 6)).unwrap();
    assert!(to_tag.found && to_tag.edges.len() == 1);
    assert_eq!(to_tag.edges[0].relation, "tagged");
    let same = ready(walk::path(&db, &a, &a, 6)).unwrap();
    assert!(same.found && same.edges.is_empty() && same.nodes.len() == 1);
    let lonely = db.remember("Nothing links here", Remember::default());
    let none = ready(walk::path(&db, &a, &lonely, 6)).unwrap();
    assert!(!none.found && none.nodes.is_empty());
}

fn import_node(id: &str, label: &str, file: &str) -> ImportNode {
    ImportNode {
        id: id.into(),
        label: label.into(),
        file_type: Some("code".into()),
        source_file: Some(file.into()),
        source_location: Some("L1".into()),
        community: Some(0),
    }
}

fn app_graph() -> Import {
    Import {
        graph: "app".into(),
        reset: true,
        nodes: vec![
            import_node(
                "snapshot_rs",
                "snapshot.rs",
                "crates/gateway/src/snapshot.rs",
            ),
            import_node(
                "snapshot_restore",
                "restore()",
                "crates/gateway/src/snapshot.rs",
            ),
            import_node("lib_rs", "lib.rs", "lib.rs"),
        ],
        edges: vec![ImportEdge {
            source: "snapshot_rs".into(),
            target: "snapshot_restore".into(),
            relation: "contains".into(),
            confidence: Some("EXTRACTED".into()),
            score: None,
        }],
        done: true,
    }
}

#[test]
fn an_imported_graph_meets_the_memories_that_cite_its_files() {
    let db = Db::new();
    let (a, _, _) = three(&db);
    // `lib.rs` alone names no file of the graph.
    let vague = db.remember(
        "The crate root re-exports the verbs",
        Remember {
            evidence: strings(&["crates/memory/src/lib.rs"]),
            ..Remember::default()
        },
    );
    let imported = ready(import::import(&db, &labels(), app_graph())).unwrap();
    assert_eq!(
        (imported.nodes, imported.edges, imported.located),
        (3, 1, 1)
    );
    assert_eq!(
        db.edges("ref:crates/gateway/src/snapshot.rs", "derived"),
        ["locates g:app:snapshot_rs"]
    );
    assert!(
        db.edges("ref:crates/memory/src/lib.rs", "derived")
            .is_empty()
    );

    // From the memory to the function, through the file.
    let path = ready(walk::path(&db, &a, "g:app:snapshot_restore", 6)).unwrap();
    let relations: Vec<_> = path.edges.iter().map(|e| e.relation.as_str()).collect();
    assert_eq!(relations, ["cites", "locates", "contains"]);
    assert_eq!(
        path.nodes[3].source_file.as_deref(),
        Some("crates/gateway/src/snapshot.rs")
    );
    // A traversal reaches the file, and does not go on into the graph:
    // what the file holds is one more `explain` away.
    let around = explain(&db, &a, 3, 2_000);
    assert!(ids(&around).contains(&"g:app:snapshot_rs"));
    assert!(!ids(&around).contains(&"g:app:snapshot_restore"));
    assert_eq!(
        ids(&explain(&db, "g:app:snapshot_rs", 1, 2_000))[1..].len(),
        2
    );
    // A label given whole wins over one that only holds its words.
    ready(links::link(
        &db,
        &labels(),
        &a,
        &link("tag:restore", "about", None),
    ))
    .unwrap();
    assert_eq!(explain(&db, "restore", 1, 2_000).seeds, ["tag:restore"]);
    // And the code is found by its label.
    assert_eq!(
        explain(&db, "restore()", 1, 2_000).seeds,
        ["g:app:snapshot_restore"]
    );

    // A memory written after the import is located as it is written.
    let later = db.remember(
        "Restores are logged",
        Remember {
            evidence: strings(&["crates/gateway/src/snapshot.rs:200"]),
            ..Remember::default()
        },
    );
    assert!(
        ready(walk::path(&db, &later, "g:app:snapshot_rs", 6))
            .unwrap()
            .found
    );
    // A declared link to a node of the graph.
    ready(links::link(
        &db,
        &labels(),
        &vague,
        &link("g:app:lib_rs", "about", None),
    ))
    .unwrap();

    let status = ready(import::status(&db)).unwrap();
    assert_eq!((status.memories, status.pending), (5, 5));
    assert_eq!((status.imported, status.declared), (1, 2));
    assert_eq!(status.graphs.len(), 1);
    assert_eq!(
        (status.graphs[0].name.as_str(), status.graphs[0].nodes),
        ("app", 3)
    );
    assert!(status.graphs[0].imported_at.is_some());

    let (nodes, next) = ready(import::nodes_page(&db, 0, 1000)).unwrap();
    assert_eq!(next, None);
    assert_eq!(nodes.iter().filter(|n| n.sort == Sort::Graph).count(), 3);
    let (first, next) = ready(import::edges_page(&db, 0, 2)).unwrap();
    assert_eq!(first.len(), 2);
    let (rest, _) = ready(import::edges_page(&db, next.unwrap(), 1000)).unwrap();
    assert!(rest.iter().all(|e| e.seq > first[1].seq));

    // An import in parts replaces the graph. Until `done` it is under way.
    let mut part = app_graph();
    part.done = false;
    part.edges.clear();
    part.nodes.truncate(1);
    let first = ready(import::import(&db, &labels(), part)).unwrap();
    assert_eq!((first.nodes, first.edges, first.located), (1, 0, 0));
    assert_eq!(
        ready(import::status(&db)).unwrap().graphs[0].imported_at,
        None
    );
    // The last part names a node the graph does not hold: that edge goes,
    // and so does the link a memory had declared to a node now gone.
    assert_eq!(db.edges(&vague, "declared"), ["about g:app:lib_rs"]);
    let last = ready(import::import(
        &db,
        &labels(),
        Import {
            graph: "app".into(),
            edges: vec![ImportEdge {
                source: "snapshot_rs".into(),
                target: "gone".into(),
                relation: "contains".into(),
                confidence: None,
                score: None,
            }],
            done: true,
            ..Import::default()
        },
    ))
    .unwrap();
    assert_eq!((last.nodes, last.edges, last.located), (1, 0, 1));
    assert!(db.edges(&vague, "declared").is_empty());
    // A `reset` and a `done` with nothing between them remove the graph.
    let removed = ready(import::import(
        &db,
        &labels(),
        Import {
            graph: "app".into(),
            reset: true,
            done: true,
            ..Import::default()
        },
    ))
    .unwrap();
    assert_eq!((removed.nodes, removed.edges, removed.located), (0, 0, 0));
    assert!(ready(import::status(&db)).unwrap().graphs.is_empty());
    assert!(
        db.column("SELECT key FROM memoire_memory_meta WHERE key LIKE 'graph:%'")
            .is_empty()
    );
    assert!(
        db.edges("ref:crates/gateway/src/snapshot.rs", "derived")
            .is_empty()
    );

    // A credential is refused wherever an import would store it.
    let token = format!("{}{}", ["mz", "k_"].concat(), "q7Rx".repeat(6));
    let in_edge = Import {
        edges: vec![ImportEdge {
            source: token.clone(),
            target: "b".into(),
            relation: "calls".into(),
            confidence: None,
            score: None,
        }],
        ..app_graph()
    };
    let in_node = Import {
        nodes: vec![ImportNode {
            source_location: Some(token),
            ..import_node("x", "x", "x")
        }],
        ..app_graph()
    };
    for (part, field) in [(in_edge, "edges"), (in_node, "nodes")] {
        assert_eq!(
            refusal(ready(import::import(&db, &labels(), part))),
            Refusal::SecretDetected {
                pattern: "memoire_api_key".into(),
                field: field.into()
            }
        );
    }

    let bad = Import {
        nodes: vec![ImportNode {
            id: "x".into(),
            label: "a\nb".into(),
            ..ImportNode::default()
        }],
        ..app_graph()
    };
    assert_eq!(
        refusal(ready(import::import(&db, &labels(), bad))).detail(),
        Some(("/nodes/0/label".into(), "invalid"))
    );
    let unsure = Import {
        edges: vec![ImportEdge {
            source: "a".into(),
            target: "b".into(),
            relation: "calls".into(),
            confidence: Some("MAYBE".into()),
            score: None,
        }],
        ..app_graph()
    };
    assert_eq!(
        refusal(ready(import::import(&db, &labels(), unsure))).detail(),
        Some(("/edges/0/confidence".into(), "invalid"))
    );
}

#[test]
fn a_model_annotates_what_it_read() {
    let db = Db::new();
    let (a, b, c) = three(&db);
    let pending = ready(extract::pending(&db, None, 10)).unwrap();
    let listed: Vec<_> = pending.iter().map(|p| p.id.as_str()).collect();
    assert_eq!(listed, [&c, &a, &b]);
    // `a` and `b` share the word "restore": each is the other's candidate.
    let of_a = pending.iter().find(|p| p.id == a).unwrap();
    assert_eq!(of_a.rev, 1);
    assert!(of_a.candidates.iter().any(|c| c.id == b));
    assert!(of_a.candidates.iter().all(|c| c.id != a));

    let annotate = |id: &str, rev, entities: &[&str], links: Vec<ModelLink>| {
        ready(extract::annotate(
            &db,
            &labels(),
            Annotate {
                id: id.into(),
                rev,
                entities: strings(entities),
                links,
            },
        ))
    };
    let related = |to: &str| ModelLink {
        to: to.into(),
        relation: "same_topic".into(),
        score: Some(0.9),
    };
    let done = annotate(
        &a,
        1,
        &["Restore", "Database file", "restore"],
        vec![related(&b)],
    )
    .unwrap();
    assert_eq!((done.rev, done.edges), (1, 3));
    assert_eq!(
        db.edges(&a, "model"),
        [
            "about ent:database-file".to_owned(),
            "about ent:restore".to_owned(),
            format!("same_topic {b}"),
        ]
    );
    assert_eq!(
        db.column("SELECT label FROM memoire_memory_nodes WHERE sort = 'entity' ORDER BY id"),
        ["database-file", "restore"]
    );
    let left: Vec<_> = ready(extract::pending(&db, None, 10))
        .unwrap()
        .into_iter()
        .map(|p| p.id)
        .collect();
    assert_eq!(left, [c.clone(), b.clone()]);

    // A second reading replaces the first, and its entities with it.
    let again = annotate(&a, 1, &["Snapshot"], vec![]).unwrap();
    assert_eq!(again.edges, 1);
    assert_eq!(db.edges(&a, "model"), ["about ent:snapshot"]);
    assert_eq!(
        db.column("SELECT id FROM memoire_memory_nodes WHERE sort = 'entity'"),
        ["ent:snapshot"]
    );

    // A changed text is pending again, and its old rev is refused.
    ready(verbs::revise(
        &db,
        &labels(),
        Revise {
            id: a.clone(),
            body: Some("New text.".into()),
            reason: "detail".into(),
            ..Revise::default()
        },
    ))
    .unwrap();
    assert!(
        ready(extract::pending(&db, None, 10))
            .unwrap()
            .iter()
            .any(|p| p.id == a && p.rev == 2)
    );
    assert_eq!(
        refusal(annotate(&a, 1, &["Snapshot"], vec![])),
        Refusal::Conflict {
            id: a.clone(),
            current_rev: 2,
            since_rev: Some(1)
        }
    );
    assert_eq!(annotate(&a, 2, &[], vec![]).unwrap().edges, 0);
    assert!(db.edges(&a, "model").is_empty());

    assert_eq!(
        refusal(annotate(&a, 2, &["ok", "--"], vec![])).detail(),
        Some(("/entities/1".into(), "invalid"))
    );
    assert_eq!(
        refusal(annotate(&a, 2, &[], vec![related(&a)])).detail(),
        Some(("/links/0/to".into(), "invalid"))
    );
    assert_eq!(
        refusal(annotate(&a, 3, &[], vec![])).detail(),
        Some(("/rev".into(), "out_of_range"))
    );
}

#[test]
fn a_purge_leaves_nothing_of_the_memory_in_the_graph() {
    let db = Db::new();
    let keep = db.remember(
        "Kept",
        Remember {
            evidence: strings(&["docs/shared.md"]),
            ..Remember::default()
        },
    );
    let leak = db.remember(
        "Leaked",
        Remember {
            evidence: strings(&["docs/shared.md", "the leaked sentence"]),
            tags: strings(&["oops"]),
            ..Remember::default()
        },
    );
    ready(links::link(
        &db,
        &labels(),
        &keep,
        &link(&leak, "elaborates", Some("quotes the leaked sentence")),
    ))
    .unwrap();
    ready(extract::annotate(
        &db,
        &labels(),
        Annotate {
            id: leak.clone(),
            rev: 1,
            entities: strings(&["Leaked thing"]),
            links: vec![],
        },
    ))
    .unwrap();
    ready(retire::purge(&db, &labels(), &leak, "a leak")).unwrap();

    assert_eq!(db.nodes(), ["ref:docs/shared.md"]);
    assert_eq!(
        db.column(&format!(
            "SELECT count(*) FROM memoire_memory_edges WHERE src = '{leak}' OR dst = '{leak}'"
        )),
        ["0"]
    );
    assert_eq!(
        db.column("SELECT count(*) FROM memoire_memory_extractions"),
        ["0"]
    );
    let dump: String = [
        "SELECT coalesce(summary, '') FROM memoire_memory_events",
        "SELECT id || label FROM memoire_memory_nodes",
        "SELECT coalesce(note, '') || dst || src FROM memoire_memory_edges",
    ]
    .iter()
    .flat_map(|sql| db.column(sql))
    .collect();
    assert!(!dump.contains("leaked"), "{dump}");
    assert!(!dump.contains(&leak), "{dump}");
}

#[test]
fn a_store_from_before_the_graph_gets_its_derived_edges() {
    let db = Db {
        conn: Connection::open_in_memory().unwrap(),
        principal: "key_a",
        before_write: None.into(),
    };
    // Version 1, as the previous engine left it, with one memory.
    for sql in schema::MIGRATIONS[0] {
        db.conn.execute_batch(sql).unwrap();
    }
    let id = "mem_01JD0Q7ZQ5Y8W1N3K4M5P6R7S8";
    db.conn
        .execute_batch(&format!(
            "INSERT INTO memoire_memory_meta (key, value) VALUES \
               ('schema_version', '1'), ('store_id', 'mst_01JD0Q7ZQ5Y8W1N3K4M5P6R7S8');
             INSERT INTO memoire_memory_memories (id, rev, content_rev, content_principal, \
               content_session, kind, scope, title, body, tags, evidence, status, \
               author_principal, author_agent, author_session, created_at, updated_at) \
             VALUES ('{id}', 1, 1, 'key_a', '', 'fact', 'global', 'Old', '', '[\"legacy\"]', \
               '[\"src/old.rs:3\"]', 'inferred', 'key_a', '', '', \
               '2026-11-19T10:00:00.000Z', '2026-11-19T10:00:00.000Z');"
        ))
        .unwrap();
    assert_eq!(ready(schema::migrate(&db)).unwrap(), 1);
    assert_eq!(
        db.column("SELECT value FROM memoire_memory_meta WHERE key = 'schema_version'"),
        ["2"]
    );
    assert_eq!(
        db.edges(id, "derived"),
        ["cites ref:src/old.rs", "tagged tag:legacy"]
    );
    let marker = "SELECT key FROM memoire_memory_meta WHERE key = 'graph_derive'";
    assert!(db.column(marker).is_empty());
    // An `init` that failed before the pass ran whole left its marker:
    // the next one finishes the pass.
    db.conn
        .execute_batch(
            "DELETE FROM memoire_memory_edges; DELETE FROM memoire_memory_nodes;
             INSERT INTO memoire_memory_meta (key, value) VALUES ('graph_derive', 'pending');",
        )
        .unwrap();
    assert_eq!(ready(schema::migrate(&db)).unwrap(), 2);
    assert_eq!(db.edges(id, "derived").len(), 2);
    assert!(db.column(marker).is_empty());
    // Running it again changes nothing.
    assert_eq!(ready(derive::rebuild_all(&db)).unwrap(), 1);
    assert_eq!(db.edges(id, "derived").len(), 2);
    assert_eq!(db.nodes(), ["ref:src/old.rs", "tag:legacy"]);
    assert_eq!(ready(schema::migrate(&db)).unwrap(), 2);
}
