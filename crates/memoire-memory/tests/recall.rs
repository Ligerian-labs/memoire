//! The recall reads against a real SQLite, the way tests/graph.rs runs the
//! verbs. The two-phase `ranked` and `newest` statements must answer exactly
//! what the flat statements they replace answered — the same rows, in the
//! same order, with the same score bits — on a store exercising every
//! status, age, confirmer and filter; the flat statements are inlined below
//! as the golden reference. The verb's ordering, trust, recency and limit
//! edges are tested against the documented semantics.
use memoire_api::{Column, Params, QueryMode, SqlValue, StatementResult};
use memoire_memory::model::{Memory, Status};
use memoire_memory::store::Batch;
use memoire_memory::verbs::{self, Recall, Remember};
use memoire_memory::{Backend, BackendError, Labels, SqlFailure, schema, search, store};
use rusqlite::Connection;
use rusqlite::types::{Value as Bound, ValueRef};
use std::pin::pin;
use std::task::{Context, Poll, Waker};

struct Db {
    conn: Connection,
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
        Ok("p1".to_owned())
    }
}

impl Db {
    fn new() -> Self {
        let db = Self {
            conn: Connection::open_in_memory().unwrap(),
        };
        ready(schema::migrate(&db)).unwrap();
        db
    }

    fn one(&self, i: usize, sql: &str, params: &Params) -> Result<StatementResult, Failed> {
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
    }

    /// One read batch through the store, version check included.
    fn read(&self, batch: Batch) -> Vec<StatementResult> {
        ready(store::Store { backend: self }.read(batch)).unwrap()
    }

    /// Direct SQL for crafting store states the verbs would not write:
    /// ages, statuses and confirmation rows at the edges of the score
    /// expression. Synthetic values only.
    fn sql(&self, sql: &str) {
        self.conn.execute_batch(sql).unwrap();
    }
}

fn ready<T>(future: impl std::future::Future<Output = T>) -> T {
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
        agent: "recall-test".into(),
        session: "s-1".into(),
    }
}

fn remember(db: &Db, title: &str, body: &str) -> Memory {
    ready(verbs::remember(
        db,
        &labels(),
        Remember {
            title: title.to_owned(),
            body: body.to_owned(),
            force: true,
            ..Default::default()
        },
        || None,
    ))
    .unwrap()
}

#[allow(clippy::too_many_arguments)]
fn recall(
    db: &Db,
    query: Option<&str>,
    scopes: Option<&[String]>,
    statuses: &[Status],
    kinds: &[String],
    tags: &[String],
    limit: i64,
) -> Vec<(Memory, Option<f64>)> {
    ready(verbs::recall(
        db,
        Recall {
            query,
            scopes,
            statuses,
            kinds,
            tags,
            limit,
        },
    ))
    .unwrap()
}

/// `julianday('now')` frozen to one constant, so two executions of two
/// statements read the same clock and their scores are comparable bit for
/// bit.
const FROZEN_NOW: &str = "2460311.5";

/// The filter conditions of a statement, between its `WHERE (` and the
/// given order marker.
fn conditions_of<'a>(sql: &'a str, order_marker: &str) -> &'a str {
    let start = sql.find("WHERE (").expect("conditions") + "WHERE ".len();
    let end = sql.find(order_marker).expect("order marker");
    &sql[start..end]
}

/// The flat ranking statement this branch's two-phase `ranked` replaces,
/// as main wrote it. Kept as the golden reference: the equivalence test
/// below runs it against the new statement on the same store.
fn flat_ranked(conditions: &str) -> String {
    let span = 1.0 - search::RECENCY_FLOOR;
    format!(
        "SELECT x.*, x.relevance \
           * (CASE x.status \
                WHEN 'confirmed' THEN 1.0 + {:?} * min(x.confirmers, {}) \
                WHEN 'disputed' THEN {:?} ELSE 1.0 END) \
           * ({:?} + {:?} / (1.0 + max(julianday('now') - julianday(x.updated_at), 0.0) \
                                                / {:?})) AS score \
         FROM (SELECT {}, h.relevance \
               FROM (SELECT rowid AS seq, \
                       -bm25(memoire_memory_fts, {:?}, {:?}, {:?}, {:?}) AS relevance \
                     FROM memoire_memory_fts WHERE memoire_memory_fts MATCH ?1) h \
               JOIN memoire_memory_memories m ON m.seq = h.seq \
               WHERE {}) x \
         ORDER BY score DESC, x.updated_at DESC, x.id ASC LIMIT ?6",
        search::CONFIRMER_BOOST,
        search::CONFIRMERS_COUNTED,
        search::DISPUTED_TRUST,
        search::RECENCY_FLOOR,
        span,
        search::RECENCY_HALF_LIFE_DAYS,
        store::MEMORY_COLUMNS,
        search::TITLE_WEIGHT,
        search::BODY_WEIGHT,
        search::TAGS_WEIGHT,
        search::SCOPE_WEIGHT,
        conditions,
    )
}

/// The flat newest statement this branch's two-phase `newest` replaces.
fn flat_newest(conditions: &str) -> String {
    format!(
        "SELECT {} FROM memoire_memory_memories m WHERE {} \
         ORDER BY m.updated_at DESC, m.id LIMIT ?5",
        store::MEMORY_COLUMNS,
        conditions
    )
}

/// Runs one statement with `now` frozen, through the store's read.
fn run_frozen(db: &Db, sql: &str, params: &[SqlValue]) -> StatementResult {
    let sql = sql.replace("julianday('now')", FROZEN_NOW);
    let mut batch = Batch::new();
    batch.push(sql, params.to_vec());
    db.read(batch).remove(0)
}

/// The two results must hold the same rows in the same order, value for
/// value — scores bit for bit — with `old` carrying only the extra columns
/// named in `extra_in_old` (the dropped relevance column).
fn assert_same_rows(
    new: &StatementResult,
    old: &StatementResult,
    extra_in_old: &[&str],
    case: &str,
) {
    let old_names: Vec<&str> = old.columns.iter().map(|c| c.name.as_str()).collect();
    let new_names: Vec<&str> = new.columns.iter().map(|c| c.name.as_str()).collect();
    let kept: Vec<&str> = old_names
        .iter()
        .copied()
        .filter(|n| !extra_in_old.contains(n))
        .collect();
    assert_eq!(kept, new_names, "{case}: column sets differ");
    assert_eq!(
        new.rows.len(),
        old.rows.len(),
        "{case}: row counts differ ({} vs {})",
        new.rows.len(),
        old.rows.len()
    );
    let index: Vec<usize> = new_names
        .iter()
        .map(|n| {
            old_names
                .iter()
                .position(|o| o == n)
                .unwrap_or_else(|| panic!("{case}: no column {n} in the flat result"))
        })
        .collect();
    for (i, (rn, ro)) in new.rows.iter().zip(old.rows.iter()).enumerate() {
        for (j, &oi) in index.iter().enumerate() {
            match (&rn[j], &ro[oi]) {
                (SqlValue::Real(a), SqlValue::Real(b)) => assert_eq!(
                    a.to_bits(),
                    b.to_bits(),
                    "{case}: row {i} column {} differs in bits",
                    new_names[j]
                ),
                (a, b) => assert_eq!(a, b, "{case}: row {i} column {}", new_names[j]),
            }
        }
    }
}

/// A store exercising every branch of the score expression: two scopes,
/// two kinds, three tags, every status, ages from now to far past the
/// recency half-life, confirmations at the counting edges (the author's
/// own pair, a stale rev, a repeated pair), open and resolved disputes,
/// and four identical twins under a term nothing else matches.
fn rich_store() -> Db {
    let db = Db::new();
    let mut ids = Vec::new();
    for i in 0..18 {
        let scope = if i % 3 == 0 { "global" } else { "project:x" };
        let kind = if i % 2 == 0 { "fact" } else { "note" };
        let memory = ready(verbs::remember(
            &db,
            &labels(),
            Remember {
                title: format!("deploy runbook entry {i}"),
                body: format!("the deploy pipeline runbook body {i}"),
                kind: Some(kind.to_owned()),
                scope: Some(scope.to_owned()),
                tags: vec![format!("t{}", i % 3), "runbook".to_owned()],
                evidence: vec![format!("evidence {i}")],
                force: true,
                ..Default::default()
            },
            || None,
        ))
        .unwrap();
        ids.push(memory.id);
    }
    // Four identical twins: same words, same updated_at, same status, so
    // their scores tie exactly and the tie-breaks decide.
    let mut twins = Vec::new();
    for _ in 0..4 {
        twins.push(remember(&db, "zxqwv twin", "zxqwv twin body").id);
    }
    let stamp = "2024-05-01T12:00:00.000Z";
    for id in &twins {
        db.sql(&format!(
            "UPDATE memoire_memory_memories SET updated_at = '{stamp}' WHERE id = '{id}'"
        ));
    }
    // One memory far past the recency half-life.
    db.sql(&format!(
        "UPDATE memoire_memory_memories SET updated_at = '2000-01-01T00:00:00.000Z' WHERE id = '{}'",
        ids[0]
    ));
    // Confirmations on ids[1]: two distinct pairs count, the author's own
    // pair and a stale rev do not, a repeated pair counts once.
    let (author_principal, author_session, content_rev) = db
        .conn
        .query_row(
            "SELECT content_principal, content_session, content_rev \
             FROM memoire_memory_memories WHERE id = ?1",
            [&ids[1]],
            |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, i64>(2)?,
                ))
            },
        )
        .unwrap();
    let confirmation = |rev: i64, principal: &str, session: &str| {
        format!(
            "INSERT INTO memoire_memory_confirmations \
             (memory_id, rev, principal, agent, session, evidence, created_at) VALUES \
             ('{}', {rev}, '{principal}', 'agent', '{session}', '[]', '2024-01-01T00:00:00.000Z')",
            ids[1]
        )
    };
    db.sql(&confirmation(content_rev, "p2", "s-2"));
    db.sql(&confirmation(content_rev, "p3", "s-3"));
    db.sql(&confirmation(content_rev, "p2", "s-2"));
    db.sql(&confirmation(
        content_rev,
        &author_principal,
        &author_session,
    ));
    db.sql(&confirmation(content_rev - 1, "p4", "s-4"));
    db.sql(&format!(
        "UPDATE memoire_memory_memories SET status = 'confirmed' WHERE id = '{}'",
        ids[1]
    ));
    // An open dispute on ids[2], a resolved one on ids[3] (which stays
    // inferred), and the two statuses no recall asks for by default.
    let dispute = |id: &str, resolved_at: &str| {
        format!(
            "INSERT INTO memoire_memory_disputes \
             (memory_id, rev, principal, agent, session, reason, evidence, created_at, resolved_at) \
             VALUES ('{id}', 1, 'p9', 'agent', 's-9', 'reason', '[]', \
             '2024-01-01T00:00:00.000Z', {resolved_at})"
        )
    };
    db.sql(&dispute(&ids[2], "NULL"));
    db.sql(&format!(
        "UPDATE memoire_memory_memories SET status = 'disputed' WHERE id = '{}'",
        ids[2]
    ));
    db.sql(&dispute(&ids[3], "'2024-02-01T00:00:00.000Z'"));
    db.sql(&format!(
        "UPDATE memoire_memory_memories SET status = 'superseded' WHERE id = '{}'",
        ids[4]
    ));
    db.sql(&format!(
        "UPDATE memoire_memory_memories SET status = 'forgotten' WHERE id = '{}'",
        ids[5]
    ));
    db
}

/// One ranked case: query, scopes, statuses, kinds, tags, limit.
type RankedCase<'a> = (
    &'a str,
    Option<&'a [String]>,
    &'a [Status],
    &'a [String],
    &'a [String],
    i64,
);

/// One newest case: scopes, statuses, kinds, tags, limit.
type NewestCase<'a> = (
    Option<&'a [String]>,
    &'a [Status],
    &'a [String],
    &'a [String],
    i64,
);

/// Runs the new `ranked` statement and the flat golden reference on the
/// same params and asserts they answer identically.
#[allow(clippy::too_many_arguments)]
fn check_ranked(
    db: &Db,
    query: &str,
    scopes: Option<&[String]>,
    statuses: &[Status],
    kinds: &[String],
    tags: &[String],
    limit: i64,
) {
    let terms = search::terms(query);
    let filter = search::Filter {
        scopes,
        statuses,
        kinds,
        tags,
        limit,
    };
    let mut batch = Batch::new();
    search::ranked(&mut batch, &terms, &filter);
    let (statements, _) = batch.into_parts();
    let new_sql = statements[0].sql.clone();
    let Params::Positional(params) = &statements[0].params else {
        panic!("the engine binds by position");
    };
    let conditions = conditions_of(&new_sql, " ORDER BY score");
    let old_sql = flat_ranked(conditions);
    let case = format!(
        "query {query:?} scopes {scopes:?} statuses {statuses:?} kinds {kinds:?} tags {tags:?} limit {limit}"
    );
    let new_result = run_frozen(db, &new_sql, params);
    let old_result = run_frozen(db, &old_sql, params);
    assert_same_rows(&new_result, &old_result, &["relevance"], &case);
}

/// The same for `newest`, which carries no score and no extra column.
fn check_newest(
    db: &Db,
    scopes: Option<&[String]>,
    statuses: &[Status],
    kinds: &[String],
    tags: &[String],
    limit: i64,
) {
    let filter = search::Filter {
        scopes,
        statuses,
        kinds,
        tags,
        limit,
    };
    let mut batch = Batch::new();
    search::newest(&mut batch, &filter);
    let (statements, _) = batch.into_parts();
    let new_sql = statements[0].sql.clone();
    let Params::Positional(params) = &statements[0].params else {
        panic!("the engine binds by position");
    };
    let conditions = conditions_of(&new_sql, " ORDER BY m.updated_at DESC");
    let old_sql = flat_newest(conditions);
    let case = format!(
        "newest scopes {scopes:?} statuses {statuses:?} kinds {kinds:?} tags {tags:?} limit {limit}"
    );
    let new_result = run_frozen(db, &new_sql, params);
    let old_result = run_frozen(db, &old_sql, params);
    assert_same_rows(&new_result, &old_result, &[], &case);
}

#[test]
fn ranked_matches_the_flat_statement_it_replaces() {
    let db = rich_store();
    let global = vec!["global".to_owned()];
    let project = vec!["project:x".to_owned()];
    let nowhere = vec!["nowhere".to_owned()];
    let fact = vec!["fact".to_owned()];
    let both_kinds = vec!["fact".to_owned(), "note".to_owned()];
    let runbook = vec!["runbook".to_owned()];
    let two_tags = vec!["t1".to_owned(), "runbook".to_owned()];
    let no_tag = vec!["nope".to_owned()];
    let recalled = Status::RECALLED;
    let confirmed = [Status::Confirmed];
    let inferred = [Status::Inferred];
    let retired = [Status::Superseded, Status::Forgotten];
    let no_statuses: [Status; 0] = [];
    let no_list: &[String] = &[];
    // One dimension at a time, then combinations, then the tie cases: the
    // four identical twins cut by limits inside their tie group.
    let cases: Vec<RankedCase> = vec![
        ("deploy runbook", None, &recalled, no_list, no_list, 100),
        ("deploy runbook", None, &recalled, no_list, no_list, 1),
        ("deploy runbook", None, &recalled, no_list, no_list, 7),
        ("deploy runbook", None, &recalled, no_list, no_list, 1000),
        ("deploy", Some(&global), &recalled, no_list, no_list, 100),
        ("deploy", Some(&project), &recalled, no_list, no_list, 100),
        ("deploy", Some(&nowhere), &recalled, no_list, no_list, 100),
        ("deploy", None, &confirmed, no_list, no_list, 100),
        ("deploy", None, &inferred, no_list, no_list, 100),
        ("deploy", None, &retired, no_list, no_list, 100),
        ("deploy", None, &no_statuses, no_list, no_list, 100),
        ("deploy", None, &recalled, &fact, no_list, 100),
        ("deploy", None, &recalled, &both_kinds, no_list, 100),
        ("deploy", None, &recalled, no_list, &runbook, 100),
        ("deploy", None, &recalled, no_list, &two_tags, 100),
        ("deploy", None, &recalled, no_list, &no_tag, 100),
        ("deploy", Some(&project), &inferred, &fact, &runbook, 5),
        ("runbook t1", None, &recalled, no_list, no_list, 100),
        ("zzznope", None, &recalled, no_list, no_list, 100),
        // The twins tie exactly; limits inside and around their group.
        ("zxqwv", None, &recalled, no_list, no_list, 1),
        ("zxqwv", None, &recalled, no_list, no_list, 2),
        ("zxqwv", None, &recalled, no_list, no_list, 3),
        ("zxqwv", None, &recalled, no_list, no_list, 4),
        ("zxqwv", None, &recalled, no_list, no_list, 5),
        ("zxqwv", Some(&global), &recalled, no_list, no_list, 2),
    ];
    for (query, scopes, statuses, kinds, tags, limit) in cases {
        check_ranked(&db, query, scopes, statuses, kinds, tags, limit);
    }
}

#[test]
fn newest_matches_the_flat_statement_it_replaces() {
    let db = rich_store();
    let global = vec!["global".to_owned()];
    let project = vec!["project:x".to_owned()];
    let fact = vec!["fact".to_owned()];
    let runbook = vec!["runbook".to_owned()];
    let two_tags = vec!["t1".to_owned(), "runbook".to_owned()];
    let recalled = Status::RECALLED;
    let confirmed = [Status::Confirmed];
    let retired = [Status::Superseded, Status::Forgotten];
    let no_list: &[String] = &[];
    let cases: Vec<NewestCase> = vec![
        (None, &recalled, no_list, no_list, 100),
        (None, &recalled, no_list, no_list, 1),
        (None, &recalled, no_list, no_list, 1000),
        (Some(&global), &recalled, no_list, no_list, 100),
        (Some(&project), &recalled, no_list, no_list, 3),
        (None, &confirmed, no_list, no_list, 100),
        (None, &retired, no_list, no_list, 100),
        (None, &recalled, &fact, no_list, 100),
        (None, &recalled, no_list, &runbook, 100),
        (None, &recalled, no_list, &two_tags, 100),
        (Some(&project), &recalled, &fact, &runbook, 4),
    ];
    for (scopes, statuses, kinds, tags, limit) in cases {
        check_newest(&db, scopes, statuses, kinds, tags, limit);
    }
}

#[test]
fn recall_breaks_score_ties_by_updated_at_then_id() {
    let db = Db::new();
    let mut ids = vec![
        remember(&db, "zxqwv tie", "zxqwv tie body").id,
        remember(&db, "zxqwv tie", "zxqwv tie body").id,
        remember(&db, "zxqwv tie", "zxqwv tie body").id,
    ];
    // Same words, same updated_at, same inferred status: the scores tie.
    let stamp = "2024-05-01T12:00:00.000Z";
    for id in &ids {
        db.sql(&format!(
            "UPDATE memoire_memory_memories SET updated_at = '{stamp}' WHERE id = '{id}'"
        ));
    }
    let found = recall(&db, Some("zxqwv"), None, &[], &[], &[], 100);
    assert_eq!(found.len(), 3);
    ids.sort();
    let got: Vec<&str> = found.iter().map(|(m, _)| m.id.as_str()).collect();
    let want: Vec<&str> = ids.iter().map(|s| s.as_str()).collect();
    assert_eq!(got, want, "equal scores break by id ascending");
    // A newer updated_at outranks the id order.
    let newest_id = ids[2].clone();
    db.sql(&format!(
        "UPDATE memoire_memory_memories SET updated_at = '2024-06-01T12:00:00.000Z' WHERE id = '{newest_id}'"
    ));
    let found = recall(&db, Some("zxqwv"), None, &[], &[], &[], 100);
    assert_eq!(found[0].0.id, newest_id, "newer updated_at wins");
    // The two left on the old stamp keep their id order.
    let rest: Vec<&str> = found[1..].iter().map(|(m, _)| m.id.as_str()).collect();
    assert_eq!(rest, vec![ids[0].as_str(), ids[1].as_str()]);
}

#[test]
fn recall_newest_orders_by_updated_at_then_id() {
    let db = Db::new();
    let a = remember(&db, "newest a", "body a").id;
    let b = remember(&db, "newest b", "body b").id;
    let c = remember(&db, "newest c", "body c").id;
    let d = remember(&db, "newest d", "body d").id;
    for (id, stamp) in [
        (&a, "2024-01-01T00:00:00.000Z"),
        (&b, "2024-03-01T00:00:00.000Z"),
        (&c, "2024-03-01T00:00:00.000Z"),
        (&d, "2024-02-01T00:00:00.000Z"),
    ] {
        db.sql(&format!(
            "UPDATE memoire_memory_memories SET updated_at = '{stamp}' WHERE id = '{id}'"
        ));
    }
    let found = recall(&db, None, None, &[], &[], &[], 100);
    let got: Vec<&str> = found.iter().map(|(m, _)| m.id.as_str()).collect();
    // b and c tie on updated_at and break by id ascending.
    let (first, second) = if b < c {
        (b.as_str(), c.as_str())
    } else {
        (c.as_str(), b.as_str())
    };
    assert_eq!(got, vec![first, second, d.as_str(), a.as_str()]);
}

#[test]
fn recall_limit_edges() {
    let db = Db::new();
    for i in 0..5 {
        remember(&db, &format!("zxqwv limit {i}"), &format!("zxqwv body {i}"));
    }
    let all = recall(&db, Some("zxqwv"), None, &[], &[], &[], 100);
    assert_eq!(all.len(), 5);
    assert_eq!(recall(&db, Some("zxqwv"), None, &[], &[], &[], 1).len(), 1);
    assert_eq!(recall(&db, Some("zxqwv"), None, &[], &[], &[], 5).len(), 5);
    // A smaller limit returns a prefix of the full order: the inner
    // LIMIT must not change which rows win.
    let two = recall(&db, Some("zxqwv"), None, &[], &[], &[], 2);
    let want: Vec<&str> = all[..2].iter().map(|(m, _)| m.id.as_str()).collect();
    let got: Vec<&str> = two.iter().map(|(m, _)| m.id.as_str()).collect();
    assert_eq!(got, want);
    // The same for a recall without a query.
    let all_newest = recall(&db, None, None, &[], &[], &[], 100);
    let two_newest = recall(&db, None, None, &[], &[], &[], 2);
    let want: Vec<&str> = all_newest[..2].iter().map(|(m, _)| m.id.as_str()).collect();
    let got: Vec<&str> = two_newest.iter().map(|(m, _)| m.id.as_str()).collect();
    assert_eq!(got, want);
}

#[test]
fn recall_without_a_match_is_empty() {
    let db = rich_store();
    assert!(recall(&db, Some("zzzqqx"), None, &[], &[], &[], 100).is_empty());
    let nowhere = vec!["nowhere".to_owned()];
    assert!(recall(&db, Some("deploy"), Some(&nowhere), &[], &[], &[], 100).is_empty());
    assert!(recall(&db, None, Some(&nowhere), &[], &[], &[], 100).is_empty());
}

#[test]
fn recall_filters_compose() {
    let db = rich_store();
    let global = vec!["global".to_owned()];
    let project = vec!["project:x".to_owned()];
    let fact = vec!["fact".to_owned()];
    let note = vec!["note".to_owned()];
    let runbook = vec!["runbook".to_owned()];
    let two_tags = vec!["t1".to_owned(), "runbook".to_owned()];
    let no_tag = vec!["t1".to_owned(), "nope".to_owned()];
    let confirmed = [Status::Confirmed];
    let disputed = [Status::Disputed];

    let found = recall(&db, Some("deploy"), Some(&global), &[], &[], &[], 100);
    assert!(!found.is_empty());
    assert!(found.iter().all(|(m, _)| m.scope == "global"));

    let found = recall(&db, Some("deploy"), None, &[], &fact, &[], 100);
    assert!(!found.is_empty());
    assert!(found.iter().all(|(m, _)| m.kind == "fact"));

    // Tags want all of them.
    let found = recall(&db, Some("deploy"), None, &[], &[], &runbook, 100);
    assert!(!found.is_empty());
    assert!(
        found
            .iter()
            .all(|(m, _)| m.tags.contains(&"runbook".to_owned()))
    );
    let found = recall(&db, Some("deploy"), None, &[], &[], &two_tags, 100);
    assert!(!found.is_empty());
    assert!(
        found
            .iter()
            .all(|(m, _)| m.tags.contains(&"t1".to_owned())
                && m.tags.contains(&"runbook".to_owned()))
    );
    assert!(recall(&db, Some("deploy"), None, &[], &[], &no_tag, 100).is_empty());

    let found = recall(&db, Some("deploy"), None, &confirmed, &[], &[], 100);
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].0.status, Status::Confirmed);
    assert_eq!(
        found[0].0.confirmers, 2,
        "two distinct non-author pairs count"
    );
    let found = recall(&db, Some("deploy"), None, &disputed, &[], &[], 100);
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].0.status, Status::Disputed);
    assert_eq!(found[0].0.open_disputes, 1);

    // All the filters at once.
    let found = recall(
        &db,
        Some("deploy"),
        Some(&project),
        &[],
        &note,
        &runbook,
        100,
    );
    assert!(!found.is_empty());
    assert!(
        found
            .iter()
            .all(|(m, _)| m.scope == "project:x" && m.kind == "note")
    );
}

/// Six twins under one term — identical words, identical updated_at —
/// differing only in their confirmations and status, so one recall call
/// reads every trust branch off the same clock.
#[test]
fn recall_score_trust_edges() {
    let db = Db::new();
    let stamp = "2024-05-01T12:00:00.000Z";
    let twin = |db: &Db| {
        let id = remember(db, "zxqwv trust", "zxqwv trust body").id;
        db.sql(&format!(
            "UPDATE memoire_memory_memories SET updated_at = '{stamp}' WHERE id = '{id}'"
        ));
        id
    };
    let confirmation = |id: &str, principal: &str, session: &str| {
        format!(
            "INSERT INTO memoire_memory_confirmations \
             (memory_id, rev, principal, agent, session, evidence, created_at) VALUES \
             ('{id}', 1, '{principal}', 'agent', '{session}', '[]', '2024-01-01T00:00:00.000Z')"
        )
    };
    let confirmed = |db: &Db, id: &str, pairs: &[(&str, &str)]| {
        for (principal, session) in pairs {
            db.sql(&confirmation(id, principal, session));
        }
        db.sql(&format!(
            "UPDATE memoire_memory_memories SET status = 'confirmed' WHERE id = '{id}'"
        ));
    };

    let inferred = twin(&db);
    // Confirmed in status but with no valid confirmation: trust stays 1.
    let hollow = twin(&db);
    db.sql(&format!(
        "UPDATE memoire_memory_memories SET status = 'confirmed' WHERE id = '{hollow}'"
    ));
    let three = twin(&db);
    confirmed(&db, &three, &[("p2", "s-2"), ("p3", "s-3"), ("p4", "s-4")]);
    let four = twin(&db);
    confirmed(
        &db,
        &four,
        &[("p2", "s-2"), ("p3", "s-3"), ("p4", "s-4"), ("p5", "s-5")],
    );
    let five = twin(&db);
    confirmed(
        &db,
        &five,
        &[
            ("p2", "s-2"),
            ("p3", "s-3"),
            ("p4", "s-4"),
            ("p5", "s-5"),
            ("p6", "s-6"),
        ],
    );
    let disputed = twin(&db);
    db.sql(&format!(
        "INSERT INTO memoire_memory_disputes \
         (memory_id, rev, principal, agent, session, reason, evidence, created_at, resolved_at) \
         VALUES ('{disputed}', 1, 'p9', 'agent', 's-9', 'reason', '[]', \
         '2024-01-01T00:00:00.000Z', NULL)"
    ));
    db.sql(&format!(
        "UPDATE memoire_memory_memories SET status = 'disputed' WHERE id = '{disputed}'"
    ));

    let found = recall(&db, Some("zxqwv"), None, &[], &[], &[], 100);
    assert_eq!(found.len(), 6);
    let score = |id: &str| {
        found
            .iter()
            .find(|(m, _)| m.id == id)
            .and_then(|(_, s)| *s)
            .unwrap_or_else(|| panic!("no score for {id}"))
    };
    // The confirmer boost caps at four: five confirmers score exactly as
    // four, bit for bit.
    assert_eq!(score(&four).to_bits(), score(&five).to_bits());
    // A confirmed status with no valid confirmation trusts as inferred.
    assert_eq!(score(&hollow).to_bits(), score(&inferred).to_bits());
    // The documented multipliers, within float rounding.
    let ratio = score(&four) / score(&three);
    assert!(
        (ratio - 1.6 / 1.45).abs() < 1e-9,
        "confirmer boost ratio {ratio}"
    );
    let ratio = score(&disputed) / score(&inferred);
    assert!((ratio - 0.5).abs() < 1e-9, "disputed trust ratio {ratio}");
    // The order: the capped pair first (id ascending between them), then
    // three, then the trusting pair, then the disputed twin.
    let got: Vec<&str> = found.iter().map(|(m, _)| m.id.as_str()).collect();
    let (first, second) = if four < five {
        (four.as_str(), five.as_str())
    } else {
        (five.as_str(), four.as_str())
    };
    let (third, fourth) = if hollow < inferred {
        (hollow.as_str(), inferred.as_str())
    } else {
        (inferred.as_str(), hollow.as_str())
    };
    assert_eq!(
        got,
        vec![
            first,
            second,
            three.as_str(),
            third,
            fourth,
            disputed.as_str()
        ]
    );
}

#[test]
fn recall_score_recency_floor() {
    let db = Db::new();
    let fresh = remember(&db, "zxqwv age", "zxqwv age body").id;
    let old = remember(&db, "zxqwv age", "zxqwv age body").id;
    db.sql(&format!(
        "UPDATE memoire_memory_memories SET updated_at = '2000-01-01T00:00:00.000Z' WHERE id = '{old}'"
    ));
    let found = recall(&db, Some("zxqwv"), None, &[], &[], &[], 100);
    assert_eq!(found.len(), 2);
    let score = |id: &str| {
        found
            .iter()
            .find(|(m, _)| m.id == id)
            .and_then(|(_, s)| *s)
            .unwrap()
    };
    // The old twin keeps the floor and a sliver of the span: far past the
    // half-life the recency nears 0.75 but never reaches it.
    assert!(score(&old) < score(&fresh));
    let ratio = score(&old) / score(&fresh);
    assert!(ratio > 0.75 && ratio < 0.76, "recency floor ratio {ratio}");
    assert_eq!(found[0].0.id, fresh, "the fresher twin ranks first");
}
