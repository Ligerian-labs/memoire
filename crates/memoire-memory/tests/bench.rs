//! The benchmark harness for the recall hot paths: measures the verbs and
//! their statements against a real SQLite, the way tests/graph.rs runs them.
//! Every test is ignored; run them explicitly, in release mode, e.g.
//! `cargo test -p memoire-memory --release --test bench -- --ignored --nocapture --exact profile`.
//! It compiles against main too, so the same commands measure the baseline.
use memoire_api::graph::{ImportEdge, ImportNode};
use memoire_api::{Column, Params, QueryMode, SqlValue, StatementResult};
use memoire_memory::graph::import::{self, Import};
use memoire_memory::graph::walk::{self, Explain, Query};
use memoire_memory::history;
use memoire_memory::store::Batch;
use memoire_memory::verbs::{self, Recall, Remember};
use memoire_memory::{Backend, BackendError, Labels, SqlFailure, schema, search, secrets, store};
use rusqlite::Connection;
use rusqlite::types::{Value as Bound, ValueRef};
use std::pin::pin;
use std::task::{Context, Poll, Waker};
use std::time::Instant;

/// The confirmers subquery, named in store.rs on the branch under test and
/// inlined in MEMORY_COLUMNS on main; kept here so this harness compiles
/// against both and the baseline can be measured the same way.
const CONFIRMERS_SQL: &str = "(SELECT count(DISTINCT json_array(c.principal, c.session)) \
     FROM memoire_memory_confirmations c \
     WHERE c.memory_id = m.id AND c.rev >= m.content_rev \
       AND NOT (c.principal = m.content_principal AND c.session = m.content_session))";

struct Db {
    conn: Connection,
    /// When `Some`, every statement's SQL (first 90 chars) and its
    /// duration are pushed here.
    log: std::cell::RefCell<Option<Vec<(String, std::time::Duration)>>>,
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
        let _ = mode;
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
        Ok("key_a".to_owned())
    }
}

impl Db {
    fn new() -> Self {
        let db = Self {
            conn: Connection::open_in_memory().unwrap(),
            log: None.into(),
        };
        ready(schema::migrate(&db)).unwrap();
        db
    }

    fn one(&self, i: usize, sql: &str, params: &Params) -> Result<StatementResult, Failed> {
        let start = Instant::now();
        let mut stmt = self.conn.prepare(sql).map_err(|e| failed(i, &e))?;
        let Params::Positional(values) = params else {
            panic!("the engine binds by position");
        };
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
            rows_affected: 0,
            last_insert_rowid: None,
            columns,
            rows,
        })
        .inspect(|_| {
            if let Some(log) = self.log.borrow_mut().as_mut() {
                let key: String = sql.chars().take(90).collect();
                log.push((key, start.elapsed()));
            }
        })
    }

    /// Runs one read batch and keeps its results (for decode micro-benchmarks).
    fn read(&self, batch: Batch) -> Vec<StatementResult> {
        ready(store::Store { backend: self }.read(batch)).unwrap()
    }
}

fn ready<T>(future: impl std::future::Future<Output = T>) -> T {
    match pin!(future)
        .as_mut()
        .poll(&mut Context::from_waker(Waker::noop()))
    {
        Poll::Ready(output) => output,
        Poll::Pending => panic!("the bench backend never waits"),
    }
}

fn labels() -> Labels {
    Labels {
        agent: "bench-model".into(),
        session: "s-1".into(),
    }
}

/// Sixty distinct content words in three disjoint pools of twenty: no
/// stopwords, none ending in `s` (so the plural fold cannot merge two of
/// them), and `runbook` among none.
const TOPICS: [&str; 60] = [
    // Pool A, indices 0..20.
    "deploy",
    "vpn",
    "migration",
    "pnpm",
    "cargo",
    "sqlite",
    "valkey",
    "container",
    "terraform",
    "nginx",
    "graphql",
    "grpc",
    "kafka",
    "elastic",
    "sentry",
    "datadog",
    "cloudflare",
    "fastly",
    "webpack",
    "vite",
    // Pool B, indices 20..40.
    "eslint",
    "prettier",
    "rustfmt",
    "clippy",
    "backup",
    "restore",
    "failover",
    "latency",
    "throughput",
    "sharding",
    "replication",
    "snapshot",
    "archive",
    "gateway",
    "proxy",
    "tunnel",
    "firewall",
    "certificate",
    "rotation",
    "audit",
    // Pool C, indices 40..60.
    "billing",
    "invoice",
    "subscription",
    "webhook",
    "queue",
    "worker",
    "scheduler",
    "cache",
    "session",
    "token",
    "password",
    "vault",
    "secret",
    "monitor",
    "alert",
    "dashboard",
    "handbook",
    "playbook",
    "manifest",
    "policy",
];

/// A title whose content tokens are one word of each pool plus `runbook`
/// and the entry number: five distinct tokens, and the word trio is unique
/// for `i` under 8000. Two titles therefore share at most `runbook` and
/// two pool words, so their Dice coefficient stays at 0.6, under the 0.65
/// duplicate threshold.
fn title(i: usize) -> String {
    assert!(i < 8000);
    let a = TOPICS[i % 20];
    let b = TOPICS[20 + (i / 20) % 20];
    let c = TOPICS[40 + (i / 400) % 20];
    format!("{a} {b} {c} runbook {i}")
}

fn body(i: usize) -> String {
    let topic = TOPICS[i % TOPICS.len()];
    format!(
        "When the {topic} pipeline fails, check the gateway logs first. \
         The deploy host reaches the database through the private subnet only, \
         so a laptop on the office wifi cannot run the migrations directly. \
         Rotate the staging credentials every ninety days and keep the production \
         ones in the vault. See crates/memoire-memory/src/store.rs:42 for the \
         transaction helper and docs/api.md for the query contract. \
         Entry number {i} of the runbook."
    )
}

fn evidence(i: usize) -> Vec<String> {
    vec![
        format!("crates/memoire-memory/src/store.rs:{}", 10 + i % 900),
        format!("docs/api.md#{}", 100 + i % 500),
        "cargo test --locked --workspace".to_owned(),
        format!(
            "https://github.com/Ligerian-labs/memoire/pull/{}",
            20 + i % 60
        ),
    ]
}

fn tags(i: usize) -> Vec<String> {
    vec![
        TOPICS[i % TOPICS.len()].to_owned(),
        format!("team-{}", i % 5),
        "runbook".to_owned(),
    ]
}

fn remember_input(i: usize, force: bool) -> Remember {
    Remember {
        title: title(i),
        body: body(i),
        kind: None,
        scope: Some("global".into()),
        tags: tags(i),
        evidence: evidence(i),
        force,
        supersedes: None,
        reason: None,
        links: Vec::new(),
    }
}

fn seed_memories(db: &Db, count: usize, from: usize) {
    for i in from..from + count {
        ready(verbs::remember(
            db,
            &labels(),
            remember_input(i, true),
            || None,
        ))
        .unwrap();
    }
}

fn import_graph(db: &Db, name: &str, nodes: usize) {
    let page_nodes = 1_000;
    let page_edges = 2_000;
    let mut generation: Option<String> = None;
    let mut made_nodes = 0;
    let mut made_edges = 0;
    let total_edges = nodes * 2;
    loop {
        let remaining_nodes = nodes - made_nodes;
        let remaining_edges = total_edges - made_edges;
        if remaining_nodes == 0 && remaining_edges == 0 {
            break;
        }
        let take_nodes = remaining_nodes.min(page_nodes);
        let take_edges = remaining_edges.min(page_edges);
        let part_nodes: Vec<ImportNode> = (0..take_nodes)
            .map(|k| {
                let i = made_nodes + k;
                ImportNode {
                    id: format!("n{i}"),
                    label: format!("module_{i}.rs"),
                    file_type: Some("rust".into()),
                    source_file: Some(format!("crates/app/src/module_{i}.rs")),
                    source_location: None,
                    community: Some((i / 50) as i64),
                }
            })
            .collect();
        let part_edges: Vec<ImportEdge> = (0..take_edges)
            .map(|k| {
                let i = made_edges + k;
                ImportEdge {
                    source: format!("n{}", i % nodes),
                    target: format!("n{}", (i * 7 + 3) % nodes),
                    relation: "calls".into(),
                    confidence: None,
                    score: None,
                }
            })
            .collect();
        let done = made_nodes + take_nodes == nodes && made_edges + take_edges == total_edges;
        let part = Import {
            graph: name.into(),
            reset: generation.is_none(),
            generation: generation.clone(),
            scope: None,
            replace: false,
            nodes: part_nodes,
            edges: part_edges,
            done,
        };
        let imported = ready(import::import(db, &labels(), part)).unwrap();
        generation = imported.generation;
        made_nodes += take_nodes;
        made_edges += take_edges;
        if done {
            break;
        }
    }
}

struct Stats {
    min: f64,
    median: f64,
    mean: f64,
    max: f64,
}

fn measure(name: &str, warmup: usize, iterations: usize, mut work: impl FnMut(usize)) {
    for i in 0..warmup {
        work(i);
    }
    let mut samples = Vec::with_capacity(iterations);
    for i in 0..iterations {
        let start = Instant::now();
        work(i);
        samples.push(start.elapsed().as_secs_f64() * 1000.0);
    }
    samples.sort_by(f64::total_cmp);
    let stats = Stats {
        min: samples[0],
        median: samples[samples.len() / 2],
        mean: samples.iter().sum::<f64>() / samples.len() as f64,
        max: samples[samples.len() - 1],
    };
    println!(
        "{name:<28} min {:>9.3} ms  median {:>9.3} ms  mean {:>9.3} ms  max {:>9.3} ms",
        stats.min, stats.median, stats.mean, stats.max
    );
}

#[test]
#[ignore]
fn profile5() {
    let db = Db::new();
    seed_memories(&db, 3000, 0);
    let terms = search::terms("deploy pipeline runbook");
    let match_any = search::match_any(&terms);

    // c1: the FTS subquery with bm25, as the ranking statement reads it.
    let c1 = "SELECT rowid AS seq, -bm25(memoire_memory_fts, 4.0, 1.0, 2.0, 0.5) AS relevance \
         FROM memoire_memory_fts WHERE memoire_memory_fts MATCH ?1"
        .to_owned();
    // c2: the same match without bm25.
    let c2 = "SELECT rowid AS seq FROM memoire_memory_fts WHERE memoire_memory_fts MATCH ?1";
    // c3: bm25 over a match of one rare term only.
    let rare = search::match_any(&search::terms("zipper"));
    for (name, sql, m) in [
        ("c1_fts_bm25_broad", c1.as_str(), match_any.as_str()),
        ("c2_fts_match_only", c2, match_any.as_str()),
        ("c3_fts_bm25_rare", c1.as_str(), rare.as_str()),
    ] {
        measure(name, 3, 20, |_| {
            let mut batch = Batch::new();
            batch.push(sql, vec![SqlValue::Text(m.to_owned())]);
            db.read(batch);
        });
    }

    // c4: the confirmers subquery alone over all memories.
    let c4 = format!(
        "SELECT m.id, {} AS confirmers FROM memoire_memory_memories m",
        CONFIRMERS_SQL
    );
    measure("c4_confirmers_all", 3, 20, |_| {
        let mut batch = Batch::new();
        batch.push(c4.clone(), vec![]);
        db.read(batch);
    });

    // c5: the whole new ranked statement, for reference.
    let statuses = memoire_memory::model::Status::RECALLED;
    let filter = search::Filter {
        scopes: None,
        statuses: &statuses,
        kinds: &[],
        tags: &[],
        limit: 100,
    };
    let mut batch = Batch::new();
    let index = search::ranked(&mut batch, &terms, &filter);
    let (statements, _) = batch.into_parts();
    let statement = &statements[index];
    let Params::Positional(values) = &statement.params else {
        panic!();
    };
    let values = values.clone();
    let sql = statement.sql.clone();
    measure("c5_ranked_new", 3, 20, |_| {
        let mut batch = Batch::new();
        batch.push(sql.clone(), values.clone());
        db.read(batch);
    });
}

#[test]
#[ignore]
fn profile4() {
    let graph_db = Db::new();
    seed_memories(&graph_db, 300, 0);
    import_graph(&graph_db, "app", 20_000);

    let report = |name: &str, db: &Db, work: &dyn Fn()| {
        *db.log.borrow_mut() = Some(Vec::new());
        let start = Instant::now();
        work();
        let total = start.elapsed();
        let log = db.log.borrow_mut().take().unwrap();
        let mut by_sql: std::collections::HashMap<String, (usize, f64)> =
            std::collections::HashMap::new();
        for (sql, duration) in &log {
            let entry = by_sql.entry(sql.clone()).or_insert((0, 0.0));
            entry.0 += 1;
            entry.1 += duration.as_secs_f64() * 1000.0;
        }
        let mut rows: Vec<_> = by_sql.into_iter().collect();
        rows.sort_by(|a, b| b.1.1.total_cmp(&a.1.1));
        println!(
            "== {name}: total {:.2} ms, {} statements",
            total.as_secs_f64() * 1000.0,
            log.len()
        );
        for (sql, (count, ms)) in rows.iter().take(8) {
            println!("   {ms:>8.2} ms x{count:<3} {sql}");
        }
    };

    report("graph_query_20k", &graph_db, &|| {
        ready(walk::query(
            &graph_db,
            Query {
                query: "deploy pipeline runbook",
                scopes: None,
                seeds: 5,
                depth: 2,
                budget: 2_000,
            },
        ))
        .unwrap();
    });
    report("graph_explain_label_20k", &graph_db, &|| {
        ready(walk::explain(
            &graph_db,
            Explain {
                node: "module 15000 rs",
                depth: 1,
                budget: 2_000,
            },
        ))
        .unwrap();
    });

    let db = Db::new();
    seed_memories(&db, 3000, 0);
    report("recall_query", &db, &|| {
        ready(verbs::recall(
            &db,
            Recall {
                query: Some("deploy pipeline runbook"),
                scopes: None,
                statuses: &[],
                kinds: &[],
                tags: &[],
                limit: 100,
            },
        ))
        .unwrap();
    });
    report("recall_newest", &db, &|| {
        ready(verbs::recall(
            &db,
            Recall {
                query: None,
                scopes: None,
                statuses: &[],
                kinds: &[],
                tags: &[],
                limit: 100,
            },
        ))
        .unwrap();
    });
    let n = std::cell::Cell::new(3000);
    report("remember", &db, &|| {
        n.set(n.get() + 1);
        ready(verbs::remember(
            &db,
            &labels(),
            remember_input(n.get(), false),
            || None,
        ))
        .unwrap();
    });
    report("export_page_500", &db, &|| {
        ready(history::export(&db, None, 0, 500)).unwrap();
    });
}

#[test]
#[ignore]
fn profile() {
    // Workload store: 3000 memories.
    let db = Db::new();
    let start = Instant::now();
    seed_memories(&db, 3000, 0);
    println!(
        "seeding 3000 memories took {:.1} s",
        start.elapsed().as_secs_f64()
    );

    // The measured `remember` titles must not trip the duplicate guard:
    // verify their Dice coefficient against every seeded title and each
    // other.
    {
        let seeded: Vec<_> = (0..3000).map(|i| search::title_tokens(&title(i))).collect();
        let measured: Vec<_> = (3000..3064)
            .map(|i| search::title_tokens(&title(i)))
            .collect();
        for (i, tokens) in measured.iter().enumerate() {
            for other in seeded.iter().chain(measured[..i].iter()) {
                let s = search::similarity(tokens, other);
                assert!(
                    s < search::DUPLICATE_THRESHOLD,
                    "title {} collides at {s:.3}",
                    3000 + i
                );
            }
        }
        println!("title distinctness verified");
    }

    // 1. remember (duplicate check active), on the 3000-memory store.
    let mut n = 3000;
    measure("remember", 3, 30, |_| {
        n += 1;
        ready(verbs::remember(
            &db,
            &labels(),
            remember_input(n, false),
            || None,
        ))
        .unwrap();
    });

    // 2. recall with a query (FTS + ranking + decode), limit 100.
    measure("recall_query", 3, 30, |_| {
        let found = ready(verbs::recall(
            &db,
            Recall {
                query: Some("deploy pipeline runbook"),
                scopes: None,
                statuses: &[],
                kinds: &[],
                tags: &[],
                limit: 100,
            },
        ))
        .unwrap();
        assert!(!found.is_empty());
    });

    // 3. recall newest (no query), limit 100.
    measure("recall_newest", 3, 30, |_| {
        let found = ready(verbs::recall(
            &db,
            Recall {
                query: None,
                scopes: None,
                statuses: &[],
                kinds: &[],
                tags: &[],
                limit: 100,
            },
        ))
        .unwrap();
        assert_eq!(found.len(), 100);
    });

    // 4. export page of 500 (decode-heavy).
    measure("export_page_500", 3, 30, |_| {
        let page = ready(history::export(&db, None, 0, 500)).unwrap();
        assert_eq!(page.memories.len(), 500);
    });

    // 5. decode micro: re-decode one export page result 200 times.
    let mut batch = Batch::new();
    let index = store::select_export_page(&mut batch, None, 0, 500);
    let results = db.read(batch);
    let result = &results[index];
    measure("decode_500_rows_x200", 1, 5, |_| {
        for _ in 0..200 {
            let memories = store::all(result, |row| row.memory()).unwrap();
            assert_eq!(memories.len(), 500);
        }
    });

    // 6. secrets::scan micro over realistic bodies.
    let corpus: Vec<String> = (0..200).map(body).collect();
    measure("secrets_scan_x1000", 2, 5, |_| {
        for _ in 0..5 {
            for text in &corpus {
                assert_eq!(secrets::scan(text), None);
            }
        }
    });

    // 7. graph query over an imported graph of 20k nodes / 40k edges.
    let graph_db = Db::new();
    seed_memories(&graph_db, 300, 0);
    let start = Instant::now();
    import_graph(&graph_db, "app", 20_000);
    println!(
        "importing 20k nodes / 40k edges took {:.1} s",
        start.elapsed().as_secs_f64()
    );
    measure("graph_query_20k", 2, 10, |_| {
        let sub = ready(walk::query(
            &graph_db,
            Query {
                query: "deploy pipeline runbook",
                scopes: None,
                seeds: 5,
                depth: 2,
                budget: 2_000,
            },
        ))
        .unwrap();
        assert!(!sub.nodes.is_empty());
    });

    // 8. graph explain resolving a node by label words (select_labelled scan).
    measure("graph_explain_label_20k", 2, 10, |_| {
        let sub = ready(walk::explain(
            &graph_db,
            Explain {
                node: "module 15000 rs",
                depth: 1,
                budget: 2_000,
            },
        ))
        .unwrap();
        assert!(!sub.nodes.is_empty());
    });

    // 9. graph nodes page of 1000 (decode).
    measure("graph_nodes_page_1000", 3, 20, |_| {
        let (nodes, _) = ready(import::nodes_page(&graph_db, 0, 1_000)).unwrap();
        assert_eq!(nodes.len(), 1_000);
    });
}
