//! The runtime and live replay issue the same scoped, read-only requests.
use super::{Action, Lead, Record, Store, prompt::task_tag, render::one_line};
use crate::error::{Error, Result, exit};
use memoire_api::graph::Sort;
use memoire_api::memory::MAX_RECALL_LIMIT;
use memoire_memory::graph::walk::Query;
use memoire_memory::model::{Memory, Status};
use memoire_memory::verbs::Recall;
use std::{
    env,
    path::{Path, PathBuf},
};

pub struct Source<'a> {
    store: &'a Store,
    scopes: Vec<String>,
}

pub fn disabled() -> bool {
    env::var_os("MEMOIRE_HOOK_DISABLE").is_some_and(|v| v == "1")
}

pub fn public_dir(dir: &Path) -> bool {
    let Ok(dir) = dir.canonicalize() else {
        return false;
    };
    let Some(home) = env::home_dir() else {
        return false;
    };
    let private = match env::var_os("AGENT_MEMORY_DIR")
        .filter(|s| !s.is_empty())
        .map(PathBuf::from)
    {
        Some(path) => match path.strip_prefix("~") {
            Ok(rest) => home.join(rest),
            Err(_) => path,
        },
        None => home.join(".memory"),
    };
    match private.canonicalize() {
        Ok(root) => !dir.starts_with(root),
        Err(e) => e.kind() == std::io::ErrorKind::NotFound,
    }
}

impl From<Memory> for Record {
    fn from(memory: Memory) -> Self {
        Self {
            lead: Lead {
                id: memory.id,
                title: memory.title,
                kind: memory.kind,
                scope: memory.scope,
                status: memory.status,
                rev: Some(memory.rev),
                tag: memory.tags.into_iter().find(|t| task_tag(t)),
                linked: false,
            },
            body: memory.body,
        }
    }
}

impl<'a> Source<'a> {
    pub fn live(store: &'a Store) -> Result<Self> {
        if disabled() || !public_dir(Path::new(".")) {
            return Err(Error::local(
                "benchmark_disabled",
                exit::USAGE,
                "live benchmark disabled here",
            ));
        }
        let project = super::super::project_scope().ok_or_else(|| {
            Error::local(
                "project_required",
                exit::USAGE,
                "--live needs a Git checkout with a hosted origin",
            )
        })?;
        Ok(Self::new(store, Some(project)))
    }

    pub fn new(store: &'a Store, project: Option<String>) -> Self {
        let mut scopes = Vec::new();
        if let Some(project) = project {
            scopes.push(project);
            if let Some((_, path)) = scopes[0].split_once('/')
                && let Some((owner, _)) = path.split_once('/')
                && !owner.is_empty()
            {
                scopes.push(format!("org:{owner}"));
            }
        }
        scopes.push("global".into());
        Self { store, scopes }
    }

    pub fn project(&self) -> Option<&str> {
        self.scopes
            .first()
            .map(String::as_str)
            .filter(|s| s.starts_with("project:"))
    }

    pub fn snapshot(&self) -> Result<Vec<Record>> {
        let rows = self.store.recall(Recall {
            query: None,
            scopes: Some(&self.scopes),
            statuses: &[],
            kinds: &[],
            tags: &[],
            limit: MAX_RECALL_LIMIT,
        })?;
        Ok(rows.into_iter().map(|(m, _)| Record::from(m)).collect())
    }

    pub fn leads(&self, action: &Action) -> Result<Vec<Lead>> {
        match action {
            Action::Search(query) => self.matches(query),
            Action::Quiet => Ok(Vec::new()),
            _ if self.project().is_none() => Ok(Vec::new()),
            Action::Resume(Some(tag)) => self.handoffs(std::slice::from_ref(tag)),
            _ => self.handoffs(&[]),
        }
    }

    fn handoffs(&self, tags: &[String]) -> Result<Vec<Lead>> {
        let rows = self.store.recall(Recall {
            query: None,
            scopes: Some(&self.scopes[..1]),
            statuses: &[],
            kinds: &["handoff".into()],
            tags,
            limit: 3,
        })?;
        Ok(rows
            .into_iter()
            .filter(|(m, _)| {
                Some(m.scope.as_str()) == self.project()
                    && m.kind == "handoff"
                    && Status::RECALLED.contains(&m.status)
                    && tags.iter().all(|tag| m.tags.contains(tag))
            })
            .take(3)
            .map(|(m, _)| Record::from(m).lead)
            .collect())
    }

    fn matches(&self, query: &str) -> Result<Vec<Lead>> {
        let graph = self.store.graph_query(Query {
            query,
            scopes: Some(&self.scopes),
            seeds: 6,
            depth: 1,
            budget: 2000,
        })?;
        let mut leads: Vec<_> = graph
            .nodes
            .into_iter()
            .filter_map(|node| {
                let (scope, status) = (node.scope?, node.status?);
                let kind = node.kind.unwrap_or_else(|| "?".into());
                if node.sort != Sort::Memory
                    || !Status::RECALLED.contains(&status)
                    || !self.scopes.contains(&scope)
                    || (kind == "handoff" && Some(scope.as_str()) != self.project())
                {
                    return None;
                }
                Some(Lead {
                    linked: !graph.seeds.contains(&node.id),
                    id: node.id,
                    title: node.label,
                    scope,
                    status,
                    kind,
                    rev: None,
                    tag: None,
                })
            })
            .collect();
        leads.sort_by_key(|lead| lead.linked);
        Ok(leads)
    }

    // Fixed history window. This never calls unseen or touches a reader cursor.
    pub fn activity(&self, shown: &[(String, Status)]) -> Result<Vec<String>> {
        let events = self.store.log(
            Some(&self.scopes[..1]),
            Some(86_400),
            3 + shown.len() as i64,
        )?;
        Ok(events
            .into_iter()
            .filter(|e| {
                e.scope.as_deref() == self.project()
                    && !(e.verb == "remember" && shown.iter().any(|(id, _)| *id == e.memory_id))
            })
            .take(3)
            .map(|e| {
                format!(
                    "- {} {} {}",
                    one_line(&e.verb),
                    one_line(&e.memory_id),
                    one_line(e.summary.as_deref().unwrap_or_default())
                )
            })
            .collect())
    }
}
