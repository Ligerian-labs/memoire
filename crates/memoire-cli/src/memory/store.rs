//! Which way a verb reaches the store: the gateway's memory API, or the
//! engine here over the query route (the SQL convention) when the gateway
//! has no memory routes or `MEMOIRE_MEMORY_SQL=1` asks for it. Both return
//! the same values and fail with the same errors, so the caller prints
//! without knowing which ran.
use super::api::{Api, Path, Verb, no_route};
use super::backend::{Gateway, block_on};
use crate::error::Result;
use memoire_api::graph::{MAX_GRAPH_PAGE, MAX_REBUILD_PAGE};
use memoire_api::{QueryMode, StatementResult};
use memoire_memory::graph::extract::{self, Annotate};
use memoire_memory::graph::import::{self, Import};
use memoire_memory::graph::walk::{self, Explain, Query};
use memoire_memory::graph::{
    Annotated, GraphPath, GraphStatus, Imported, LinkInput, Pending, Rebuilt, StoredEdge,
    StoredNode, Subgraph, derive, links,
};
use memoire_memory::history::{self, ExportPage, Unseen};
use memoire_memory::model::{Event, Memory};
use memoire_memory::store::{Batch, Cursor};
use memoire_memory::verbs::{self, Recall, Remember, Revise, Shown};
use memoire_memory::{Backend, BackendError, Labels, SqlFailure, retire, schema, trust};
use std::cell::Cell;

/// The store in one database, and the path this command takes to it.
pub struct Store {
    pub gateway: Gateway,
    path: Cell<Path>,
}

impl Store {
    /// `sql`: `Some(true)` takes the SQL path without asking, `Some(false)`
    /// the API without ever falling back; `None` asks.
    pub fn new(gateway: Gateway, sql: Option<bool>) -> Self {
        let path = match sql {
            Some(true) => Path::Sql,
            Some(false) => Path::Api,
            None => Path::Ask,
        };
        Self {
            gateway,
            path: Cell::new(path),
        }
    }

    /// Runs one verb: `api` through the memory API, unless this command
    /// takes the SQL path; `sql`, the engine over the query route, when it
    /// does, or when the command's first API call finds no route (nothing
    /// was written then).
    fn either<T, F>(
        &self,
        api: impl FnOnce(&Api<'_>) -> Verb<T>,
        sql: impl FnOnce() -> F,
    ) -> Result<T>
    where
        F: Future<Output = Verb<T>>,
    {
        let result = if self.path.get() == Path::Sql {
            block_on(sql())
        } else {
            match api(&Api {
                gateway: &self.gateway,
                path: &self.path,
            }) {
                // No memory route has answered: an older gateway.
                Err(memoire_memory::Error::Backend(e))
                    if self.path.get() == Path::Ask && no_route(&e) =>
                {
                    self.path.set(Path::Sql);
                    block_on(sql())
                }
                result => result,
            }
        };
        result.map_err(|e| self.gateway.error(e))
    }

    /// `init` on a database that exists: the store's version (through the
    /// API the gateway's engine's, else this CLI's), the version it had and
    /// its id. A key that may not write is told the store as it is when
    /// only the last step of an earlier init is left, with `pending`.
    pub fn init(&self) -> Result<Initialized> {
        self.either(
            |api| api.init(),
            || async {
                let from = match schema::migrate(&self.gateway).await {
                    Ok(from) => from,
                    Err(memoire_memory::Error::Backend(e)) if may_not_write(&e) => {
                        return self.as_it_is(e).await;
                    }
                    Err(e) => return Err(e),
                };
                Ok(Initialized {
                    version: schema::SCHEMA_VERSION,
                    from,
                    store_id: schema::store_id(&self.gateway).await?,
                    pending: false,
                })
            },
        )
    }

    /// The store a refused `init` leaves, over SQL: at this version with
    /// its last step pending, which is no failure of a key that only
    /// reads; else `refusal`, the failure it is.
    async fn as_it_is(&self, refusal: crate::error::Error) -> Verb<Initialized> {
        let backend = &self.gateway;
        let version = memoire_memory::store::Store { backend }.version().await?;
        if version != schema::SCHEMA_VERSION || !schema::init_pending(backend).await? {
            return Err(memoire_memory::Error::Backend(refusal));
        }
        Ok(Initialized {
            version,
            from: version,
            store_id: schema::store_id(backend).await?,
            pending: true,
        })
    }

    /// `remember`; `default_scope` is asked only when the memory gets no
    /// scope otherwise, on the API path when neither `--scope` nor
    /// `--supersedes` is given.
    pub fn remember(
        &self,
        labels: &Labels,
        input: Remember,
        default_scope: fn() -> Option<String>,
    ) -> Result<Memory> {
        self.either(
            |api| {
                // The scope to send, known before the check, so the check
                // scans it too.
                let scope = match (&input.scope, &input.supersedes) {
                    (Some(scope), _) => Some(scope.clone()),
                    (None, None) => default_scope(),
                    (None, Some(_)) => None,
                };
                local(verbs::remember(&Local, labels, input.clone(), || {
                    scope.clone()
                }))?;
                api.remember(labels, input.clone(), scope)
            },
            || verbs::remember(&self.gateway, labels, input.clone(), default_scope),
        )
    }

    pub fn show(&self, id: &str, history: bool) -> Result<Shown> {
        self.either(
            |api| {
                local(verbs::show(&Local, id, history))?;
                api.show(id, history)
            },
            || verbs::show(&self.gateway, id, history),
        )
    }

    pub fn revise(&self, labels: &Labels, input: Revise) -> Result<Memory> {
        self.either(
            |api| {
                local(verbs::revise(&Local, labels, input.clone()))?;
                api.revise(labels, input.clone())
            },
            || verbs::revise(&self.gateway, labels, input.clone()),
        )
    }

    pub fn recall(&self, args: Recall<'_>) -> Result<Vec<(Memory, Option<f64>)>> {
        self.either(
            |api| {
                local(verbs::recall(&Local, args))?;
                api.recall(args)
            },
            || verbs::recall(&self.gateway, args),
        )
    }

    pub fn confirm(
        &self,
        labels: &Labels,
        id: &str,
        evidence: Vec<String>,
        rev: Option<i64>,
    ) -> Result<Memory> {
        self.either(
            |api| {
                local(trust::confirm(&Local, labels, id, evidence.clone(), rev))?;
                api.confirm(labels, id, evidence.clone(), rev)
            },
            || trust::confirm(&self.gateway, labels, id, evidence.clone(), rev),
        )
    }

    pub fn dispute(
        &self,
        labels: &Labels,
        id: &str,
        reason: &str,
        evidence: Vec<String>,
        rev: Option<i64>,
    ) -> Result<Memory> {
        self.either(
            |api| {
                local(trust::dispute(
                    &Local,
                    labels,
                    id,
                    reason,
                    evidence.clone(),
                    rev,
                ))?;
                api.dispute(labels, id, reason, evidence.clone(), rev)
            },
            || trust::dispute(&self.gateway, labels, id, reason, evidence.clone(), rev),
        )
    }

    pub fn resolve(&self, labels: &Labels, id: &str, reason: &str) -> Result<Memory> {
        self.either(
            |api| {
                local(trust::resolve(&Local, labels, id, reason))?;
                api.resolve(labels, id, reason)
            },
            || trust::resolve(&self.gateway, labels, id, reason),
        )
    }

    pub fn supersede(
        &self,
        labels: &Labels,
        id: &str,
        by: &str,
        reason: &str,
    ) -> Result<(Memory, Memory)> {
        self.either(
            |api| {
                local(retire::supersede(&Local, labels, id, by, reason))?;
                api.supersede(labels, id, by, reason)
            },
            || retire::supersede(&self.gateway, labels, id, by, reason),
        )
    }

    pub fn forget(&self, labels: &Labels, id: &str, reason: &str) -> Result<Memory> {
        self.either(
            |api| {
                local(retire::forget(&Local, labels, id, reason))?;
                api.forget(labels, id, reason)
            },
            || retire::forget(&self.gateway, labels, id, reason),
        )
    }

    pub fn purge(&self, labels: &Labels, id: &str, reason: &str) -> Result<()> {
        self.either(
            |api| {
                local(retire::purge(&Local, labels, id, reason))?;
                api.purge(labels, id, reason)
            },
            || retire::purge(&self.gateway, labels, id, reason),
        )
    }

    pub fn log(
        &self,
        scopes: Option<&[String]>,
        since_seconds: Option<u64>,
        limit: i64,
    ) -> Result<Vec<Event>> {
        self.either(
            |api| {
                local(history::log(&Local, scopes, since_seconds, limit))?;
                api.log(scopes, since_seconds, limit)
            },
            || history::log(&self.gateway, scopes, since_seconds, limit),
        )
    }

    pub fn unseen(
        &self,
        scopes: Option<&[String]>,
        saved: Option<&Cursor>,
        limit: i64,
    ) -> Result<Unseen> {
        self.either(
            |api| {
                local(history::unseen(&Local, scopes, saved, limit))?;
                api.unseen(scopes, saved, limit)
            },
            || history::unseen(&self.gateway, scopes, saved, limit),
        )
    }

    pub fn export_page(&self, scopes: Option<&[String]>, after: i64) -> Result<ExportPage> {
        self.either(
            |api| {
                local(history::export_page(&Local, scopes, after))?;
                api.export_page(scopes, after)
            },
            || history::export_page(&self.gateway, scopes, after),
        )
    }

    pub fn link(&self, labels: &Labels, id: &str, input: &LinkInput) -> Result<StoredEdge> {
        self.either(
            |api| {
                local(links::link(&Local, labels, id, input))?;
                api.link(labels, id, input)
            },
            || links::link(&self.gateway, labels, id, input),
        )
    }

    /// `unlink`: how many declared links went.
    pub fn unlink(
        &self,
        labels: &Labels,
        id: &str,
        to: &str,
        relation: Option<&str>,
    ) -> Result<i64> {
        self.either(
            |api| {
                local(links::unlink(&Local, labels, id, to, relation))?;
                api.unlink(labels, id, to, relation)
            },
            || links::unlink(&self.gateway, labels, id, to, relation),
        )
    }

    pub fn annotate(&self, labels: &Labels, args: Annotate) -> Result<Annotated> {
        self.either(
            |api| {
                local(extract::annotate(&Local, labels, args.clone()))?;
                api.annotate(labels, args.clone())
            },
            || extract::annotate(&self.gateway, labels, args.clone()),
        )
    }

    pub fn pending(&self, scopes: Option<&[String]>, limit: i64) -> Result<Vec<Pending>> {
        self.either(
            |api| {
                local(extract::pending(&Local, scopes, limit))?;
                api.pending(scopes, limit)
            },
            || extract::pending(&self.gateway, scopes, limit),
        )
    }

    pub fn graph_status(&self) -> Result<GraphStatus> {
        self.either(|api| api.graph_status(), || import::status(&self.gateway))
    }

    pub fn graph_query(&self, args: Query<'_>) -> Result<Subgraph> {
        self.either(
            |api| {
                local(walk::query(&Local, args))?;
                api.graph_query(args)
            },
            || walk::query(&self.gateway, args),
        )
    }

    pub fn graph_explain(&self, args: Explain<'_>) -> Result<Subgraph> {
        self.either(
            |api| {
                local(walk::explain(&Local, args))?;
                api.graph_explain(args)
            },
            || walk::explain(&self.gateway, args),
        )
    }

    pub fn graph_path(&self, from: &str, to: &str, max_depth: i64) -> Result<GraphPath> {
        self.either(
            |api| {
                local(walk::path(&Local, from, to, max_depth))?;
                api.graph_path(from, to, max_depth)
            },
            || walk::path(&self.gateway, from, to, max_depth),
        )
    }

    /// What the engine refuses in one part of an import before it reaches
    /// the store, on either path: a caller checks every part of a graph
    /// before it sends the first, which removes the graph's earlier
    /// import.
    pub fn check_import(&self, labels: &Labels, part: &Import) -> Result<()> {
        let mut part = part.clone();
        if !part.reset {
            // The store names the import when it takes the first part;
            // any name passes the check of the others.
            part.generation.get_or_insert_with(|| "unsent".to_owned());
        }
        local(import::import(&Local, labels, part)).map_err(|e| self.gateway.error(e))
    }

    /// Stores one part of an imported graph, which [`Store::check_import`]
    /// passed.
    pub fn graph_import(&self, labels: &Labels, part: &Import) -> Result<Imported> {
        self.either(
            |api| api.graph_import(labels, part.clone()),
            || import::import(&self.gateway, labels, part.clone()),
        )
    }

    /// One page of the stored nodes after `after`, and where the next
    /// starts when there may be one.
    pub fn nodes_page(&self, after: i64) -> Result<(Vec<StoredNode>, Option<i64>)> {
        self.either(
            |api| api.nodes_page(after, MAX_GRAPH_PAGE),
            || import::nodes_page(&self.gateway, after, MAX_GRAPH_PAGE),
        )
    }

    /// One page of the stored edges after `after`.
    pub fn edges_page(&self, after: i64) -> Result<(Vec<StoredEdge>, Option<i64>)> {
        self.either(
            |api| api.edges_page(after, MAX_GRAPH_PAGE),
            || import::edges_page(&self.gateway, after, MAX_GRAPH_PAGE),
        )
    }

    /// Computes again the derived edges of one page of memories after
    /// `after`.
    pub fn rebuild_page(&self, after: i64) -> Result<Rebuilt> {
        self.either(
            |api| api.rebuild(after),
            || derive::rebuild(&self.gateway, after, MAX_REBUILD_PAGE),
        )
    }
}

/// What `init` found or made of a store.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Initialized {
    /// The store's version now.
    pub version: i64,
    /// The version it had.
    pub from: i64,
    pub store_id: String,
    /// Whether the derived edges of the memories written before the graph
    /// are still to compute, by an `init` with a key that may write.
    pub pending: bool,
}

/// Whether the gateway refused `error`'s request for lack of a
/// permission.
pub fn may_not_write(error: &crate::error::Error) -> bool {
    error.code() == "unauthorized"
}

/// A backend that stops a verb at its first read: running a verb on it
/// runs every check the engine makes of the input before it reads, in the
/// engine's order, and sends nothing.
struct Local;

/// A verb that passed its input checks.
#[derive(Debug)]
struct Checked;

impl BackendError for Checked {
    fn sql(&self) -> Option<SqlFailure<'_>> {
        None
    }
}

impl Backend for Local {
    type Error = Checked;

    async fn run(&self, _: QueryMode, _: Batch) -> Result<Vec<StatementResult>, Checked> {
        Err(Checked)
    }

    async fn principal(&self) -> Result<String, Checked> {
        Err(Checked)
    }
}

/// Runs a verb on [`Local`]: its refusal of the input, if any. A malformed
/// input is reported as the SQL path reports it, and an input the guards
/// refuse (a secret, a field too large) never leaves this machine.
fn local<T>(verb: impl Future<Output = Result<T, memoire_memory::Error<Checked>>>) -> Verb<()> {
    match block_on(verb) {
        Err(memoire_memory::Error::Refused(refusal)) => Err(refusal.into()),
        _ => Ok(()),
    }
}
