//! The memory verbs over the gateway's memory routes (docs/api.md,
//! "Memory routes" and "Memory graph routes"). The gateway runs the engine; this side sends the
//! verb's input and turns the answer back into the engine's values, and a
//! refusal back into the engine's [`Refusal`], so the CLI reports it as it
//! reports one the engine made here.
use super::backend::Gateway;
use super::store::{Initialized, may_not_write};
use crate::error::Error;
use memoire_api::graph::{
    AnnotateRequest, ImportRequest, LinkInput, LinkRequest, RebuildRequest, UnlinkRequest,
};
use memoire_api::memory::{
    ConfirmRequest, DisputeRequest, ForgetRequest, Labels as WireLabels, Memory, Purged,
    RememberRequest, ResolveRequest, ReviseRequest, SupersedeRequest,
};
use memoire_memory::graph::extract::Annotate;
use memoire_memory::graph::import::Import;
use memoire_memory::graph::walk::{Explain, Query};
use memoire_memory::graph::{
    Annotated, GraphPath, GraphStatus, Imported, Pending, Rebuilt, StoredEdge, StoredNode, Subgraph,
};
use memoire_memory::history::{ExportPage, Unseen};
use memoire_memory::model::{self, Event};
use memoire_memory::store::Cursor;
use memoire_memory::verbs::{Recall, Remember, Revise, Shown};
use memoire_memory::{Invalid, Labels, Refusal};
use serde_json::{Map, Value};
use std::cell::Cell;

/// What a verb returns, or how it failed, on either path.
pub type Verb<T> = Result<T, memoire_memory::Error<Error>>;

/// The refusal a memory route answered with `code`, its first `details`
/// entry (path and code) and `data`; `None` when they make none. A
/// `validation_failed` is rebuilt only for the input refusals that need
/// the store: a `rev` past the current one, to which the contract gives
/// `data`, and an entity the memory's own text does not name. The CLI
/// checks every other input before it sends, so any other field problem
/// stays the API error it is.
fn rebuild(code: &str, detail: Option<(&str, &str)>, data: &Map<String, Value>) -> Option<Refusal> {
    if code == "validation_failed"
        && let Some((path, "not_allowed")) = detail
        && path.starts_with("/entities/")
    {
        return Some(model::invalid_field(path, "not_allowed"));
    }
    if code == "validation_failed" && data.is_empty() {
        return None;
    }
    Refusal::from_wire(code, detail, data)
        .filter(|r| !matches!(r, Refusal::InvalidArgument(Invalid::Field { .. })))
}

/// The path a command takes to the store.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Path {
    /// The API, until a memory route answers.
    Ask,
    Api,
    Sql,
}

/// Whether the gateway answered that it has no such route: an older
/// gateway, without the memory API.
pub fn no_route(error: &Error) -> bool {
    matches!(error, Error::Api { status: 404, error, .. } if error.code == "not_found")
}

/// The store of one database, through its memory routes.
pub struct Api<'a> {
    pub gateway: &'a Gateway,
    /// Set to [`Path::Api`] by the first answer that is not "no route".
    pub path: &'a Cell<Path>,
}

impl Api<'_> {
    /// A route's answer as a verb's: a memory refusal rebuilt, any other
    /// error as the query route's would be reported. Any answer but a
    /// first "no route" settles the command on the API.
    fn answer<T>(&self, result: crate::error::Result<T>) -> Verb<T> {
        if !matches!(&result, Err(e) if no_route(e) && self.path.get() == Path::Ask) {
            self.path.set(Path::Api);
        }
        result.map_err(|e| {
            if let Error::Api { error, data, .. } = &e {
                let detail = error
                    .details
                    .first()
                    .map(|d| (d.path.as_str(), d.code.as_str()));
                if let Some(refusal) = rebuild(&error.code, detail, data) {
                    return memoire_memory::Error::Refused(refusal);
                }
            }
            memoire_memory::Error::Backend(self.gateway.not_found_hint(e))
        })
    }

    fn db(&self) -> &str {
        &self.gateway.db
    }

    /// `GET …/memory`, then `POST …/memory/init` unless the store is at
    /// the gateway's version with nothing left to finish: the store's
    /// version now (the gateway's engine's), the version it had and its
    /// id. A current store is not written to, so a read-only key can run
    /// this; it reads the store as it is when an init is left to finish.
    pub fn init(&self) -> Verb<Initialized> {
        let client = &self.gateway.client;
        let made = |done: memoire_api::memory::Initialized| Initialized {
            version: done.schema_version,
            from: done.migrated_from,
            store_id: done.store_id,
            pending: false,
        };
        match self.answer(client.memory_store(self.db())) {
            // At its version, but an earlier init stopped before the end:
            // this one finishes, when the key may write.
            Ok(store) => {
                let found = |pending| Initialized {
                    version: store.schema_version,
                    from: store.schema_version,
                    store_id: store.store_id.clone(),
                    pending,
                };
                if !store.init_pending {
                    return Ok(found(false));
                }
                match self.answer(client.memory_init(self.db())) {
                    Ok(done) => Ok(made(done)),
                    Err(memoire_memory::Error::Backend(e)) if may_not_write(&e) => Ok(found(true)),
                    Err(e) => Err(e),
                }
            }
            Err(memoire_memory::Error::Refused(
                Refusal::NotInitialized | Refusal::SchemaOlder { .. },
            )) => Ok(made(self.answer(client.memory_init(self.db()))?)),
            Err(e) => Err(e),
        }
    }

    /// `remember`; `scope` is the one to send: `--scope`, else the default
    /// the caller chose, else none (the gateway's default).
    pub fn remember(
        &self,
        labels: &Labels,
        input: Remember,
        scope: Option<String>,
    ) -> Verb<Memory> {
        let body = RememberRequest {
            title: input.title,
            body: (!input.body.is_empty()).then_some(input.body),
            kind: input.kind,
            scope,
            tags: input.tags,
            evidence: input.evidence,
            force: input.force,
            supersedes: input.supersedes,
            reason: input.reason,
            links: input.links,
            labels: wire(labels),
        };
        self.answer(self.gateway.client.remember(self.db(), &body))
    }

    pub fn show(&self, id: &str, history: bool) -> Verb<Shown> {
        let shown = self.answer(self.gateway.client.show(self.db(), id, history))?;
        Ok(Shown {
            memory: shown.memory,
            confirmations: shown.confirmations,
            disputes: shown.disputes,
            revisions: shown.revisions,
        })
    }

    pub fn revise(&self, labels: &Labels, input: Revise) -> Verb<Memory> {
        let body = ReviseRequest {
            reason: input.reason,
            title: input.title,
            body: input.body,
            kind: input.kind,
            scope: input.scope,
            tags: input.tags,
            add_tags: input.add_tags,
            evidence: input.evidence,
            add_evidence: input.add_evidence,
            labels: wire(labels),
        };
        self.answer(self.gateway.client.revise(self.db(), &input.id, &body))
    }

    pub fn recall(&self, args: Recall<'_>) -> Verb<Vec<(Memory, Option<f64>)>> {
        let mut query: Vec<(&str, String)> = Vec::new();
        if let Some(text) = args.query {
            query.push(("query", text.to_owned()));
        }
        push_all(&mut query, "scope", args.scopes.unwrap_or_default());
        push_all(&mut query, "kind", args.kinds);
        push_all(&mut query, "tag", args.tags);
        for status in args.statuses {
            query.push(("status", status.as_str().to_owned()));
        }
        query.push(("limit", args.limit.to_string()));
        let found = self.answer(self.gateway.client.recall(self.db(), &query))?;
        Ok(found
            .memories
            .into_iter()
            .map(|r| (r.memory, r.score))
            .collect())
    }

    pub fn confirm(
        &self,
        labels: &Labels,
        id: &str,
        evidence: Vec<String>,
        rev: Option<i64>,
    ) -> Verb<Memory> {
        let body = ConfirmRequest {
            evidence,
            rev,
            labels: wire(labels),
        };
        self.answer(self.gateway.client.confirm(self.db(), id, &body))
    }

    pub fn dispute(
        &self,
        labels: &Labels,
        id: &str,
        reason: &str,
        evidence: Vec<String>,
        rev: Option<i64>,
    ) -> Verb<Memory> {
        let body = DisputeRequest {
            reason: reason.to_owned(),
            evidence,
            rev,
            labels: wire(labels),
        };
        self.answer(self.gateway.client.dispute(self.db(), id, &body))
    }

    pub fn resolve(&self, labels: &Labels, id: &str, reason: &str) -> Verb<Memory> {
        let body = ResolveRequest {
            reason: reason.to_owned(),
            labels: wire(labels),
        };
        self.answer(self.gateway.client.resolve(self.db(), id, &body))
    }

    pub fn supersede(
        &self,
        labels: &Labels,
        id: &str,
        by: &str,
        reason: &str,
    ) -> Verb<(Memory, Memory)> {
        let body = SupersedeRequest {
            by: by.to_owned(),
            reason: reason.to_owned(),
            labels: wire(labels),
        };
        let pair = self.answer(self.gateway.client.supersede(self.db(), id, &body))?;
        Ok((pair.superseded, pair.by))
    }

    pub fn forget(&self, labels: &Labels, id: &str, reason: &str) -> Verb<Memory> {
        let body = ForgetRequest {
            reason: reason.to_owned(),
            purge: false,
            labels: wire(labels),
        };
        self.answer(self.gateway.client.forget(self.db(), id, &body))
    }

    pub fn purge(&self, labels: &Labels, id: &str, reason: &str) -> Verb<()> {
        let body = ForgetRequest {
            reason: reason.to_owned(),
            purge: true,
            labels: wire(labels),
        };
        let _: Purged = self.answer(self.gateway.client.forget(self.db(), id, &body))?;
        Ok(())
    }

    pub fn log(
        &self,
        scopes: Option<&[String]>,
        since_seconds: Option<u64>,
        limit: i64,
    ) -> Verb<Vec<Event>> {
        let mut query = Vec::new();
        push_all(&mut query, "scope", scopes.unwrap_or_default());
        if let Some(seconds) = since_seconds {
            query.push(("since_seconds", seconds.to_string()));
        }
        query.push(("limit", limit.to_string()));
        Ok(self
            .answer(self.gateway.client.events(self.db(), &query))?
            .events)
    }

    /// `log --unseen`: the events after `saved`, or a first look; what
    /// they make of the cursor is the engine's rule ([`Unseen::of`]).
    pub fn unseen(
        &self,
        scopes: Option<&[String]>,
        saved: Option<&Cursor>,
        limit: i64,
    ) -> Verb<Unseen> {
        let mut query = Vec::new();
        push_all(&mut query, "scope", scopes.unwrap_or_default());
        match saved {
            Some(cursor) => {
                query.push(("after", cursor.seq.to_string()));
                query.push(("store_id", cursor.store_id.clone()));
            }
            None => query.push(("first_look", "true".to_owned())),
        }
        query.push(("limit", limit.to_string()));
        let page = self.answer(self.gateway.client.events(self.db(), &query))?;
        Ok(Unseen::of(
            memoire_memory::history::EventsPage {
                events: page.events,
                store_id: page.store_id,
                after: page.after,
                top: page.top,
                matching: page.matching,
            },
            saved,
        ))
    }

    pub fn export_page(&self, scopes: Option<&[String]>, after: i64) -> Verb<ExportPage> {
        let mut query = Vec::new();
        push_all(&mut query, "scope", scopes.unwrap_or_default());
        query.push(("after", after.to_string()));
        let page = self.answer(self.gateway.client.memory_export(self.db(), &query))?;
        Ok(ExportPage {
            memories: page.memories,
            next: page.next_after,
        })
    }

    pub fn link(&self, labels: &Labels, id: &str, input: &LinkInput) -> Verb<StoredEdge> {
        let body = LinkRequest {
            to: input.to.clone(),
            relation: input.relation.clone(),
            note: input.note.clone(),
            labels: wire(labels),
        };
        self.answer(self.gateway.client.link(self.db(), id, &body))
    }

    pub fn unlink(&self, labels: &Labels, id: &str, to: &str, relation: Option<&str>) -> Verb<i64> {
        let body = UnlinkRequest {
            to: to.to_owned(),
            relation: relation.map(str::to_owned),
            labels: wire(labels),
        };
        Ok(self
            .answer(self.gateway.client.unlink(self.db(), id, &body))?
            .removed)
    }

    pub fn annotate(&self, labels: &Labels, args: Annotate) -> Verb<Annotated> {
        let body = AnnotateRequest {
            rev: args.rev,
            entities: args.entities,
            links: args.links,
            labels: wire(labels),
        };
        self.answer(self.gateway.client.annotate(self.db(), &args.id, &body))
    }

    pub fn pending(&self, scopes: Option<&[String]>, limit: i64) -> Verb<Vec<Pending>> {
        let mut query = Vec::new();
        push_all(&mut query, "scope", scopes.unwrap_or_default());
        query.push(("limit", limit.to_string()));
        Ok(self
            .answer(self.gateway.client.graph_pending(self.db(), &query))?
            .memories)
    }

    pub fn graph_status(&self) -> Verb<GraphStatus> {
        self.answer(self.gateway.client.graph_status(self.db()))
    }

    pub fn graph_query(&self, args: Query<'_>) -> Verb<Subgraph> {
        let mut query = vec![("query", args.query.to_owned())];
        push_all(&mut query, "scope", args.scopes.unwrap_or_default());
        query.push(("seeds", args.seeds.to_string()));
        query.push(("depth", args.depth.to_string()));
        query.push(("budget", args.budget.to_string()));
        self.answer(self.gateway.client.graph_query(self.db(), &query))
    }

    pub fn graph_explain(&self, args: Explain<'_>) -> Verb<Subgraph> {
        let query = [
            ("node", args.node.to_owned()),
            ("depth", args.depth.to_string()),
            ("budget", args.budget.to_string()),
        ];
        self.answer(self.gateway.client.graph_explain(self.db(), &query))
    }

    pub fn graph_path(&self, from: &str, to: &str, max_depth: i64) -> Verb<GraphPath> {
        let query = [
            ("from", from.to_owned()),
            ("to", to.to_owned()),
            ("max_depth", max_depth.to_string()),
        ];
        self.answer(self.gateway.client.graph_path(self.db(), &query))
    }

    pub fn graph_import(&self, labels: &Labels, part: Import) -> Verb<Imported> {
        let body = ImportRequest {
            graph: part.graph,
            reset: part.reset,
            scope: part.scope,
            replace: part.replace,
            generation: part.generation,
            nodes: part.nodes,
            edges: part.edges,
            done: part.done,
            labels: wire(labels),
        };
        self.answer(self.gateway.client.graph_import(self.db(), &body))
    }

    pub fn nodes_page(&self, after: i64, limit: i64) -> Verb<(Vec<StoredNode>, Option<i64>)> {
        let page = self.answer(
            self.gateway
                .client
                .graph_nodes(self.db(), &page(after, limit)),
        )?;
        Ok((page.nodes, page.next_after))
    }

    pub fn edges_page(&self, after: i64, limit: i64) -> Verb<(Vec<StoredEdge>, Option<i64>)> {
        let page = self.answer(
            self.gateway
                .client
                .graph_edges(self.db(), &page(after, limit)),
        )?;
        Ok((page.edges, page.next_after))
    }

    pub fn rebuild(&self, after: i64) -> Verb<Rebuilt> {
        let body = RebuildRequest { after: Some(after) };
        self.answer(self.gateway.client.graph_rebuild(self.db(), &body))
    }
}

/// The parameters of one page of the node or edge export.
fn page(after: i64, limit: i64) -> [(&'static str, String); 2] {
    [("after", after.to_string()), ("limit", limit.to_string())]
}

fn push_all<'a>(query: &mut Vec<(&'a str, String)>, name: &'a str, values: &[String]) {
    query.extend(values.iter().map(|v| (name, v.clone())));
}

/// The labels as a body carries them: an empty one is left out.
fn wire(labels: &Labels) -> WireLabels {
    let given = |text: &str| (!text.is_empty()).then(|| text.to_owned());
    WireLabels {
        agent: given(&labels.agent),
        session: given(&labels.session),
    }
}
