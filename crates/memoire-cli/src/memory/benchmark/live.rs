//! Fixed, scoped reads against the same store as the other memory commands.
use super::{Action, Lead, Record, Reply, Store, Topic, context::one_line};
use crate::error::{Error, Result, exit};
use memoire_api::graph::Sort;
use memoire_api::memory::MAX_RECALL_LIMIT;
use memoire_memory::graph::walk::Query;
use memoire_memory::model::{Memory, Status};
use memoire_memory::verbs::Recall;
use std::{env, path::PathBuf};

pub(super) struct Source<'a> {
    store: &'a Store,
    scopes: Vec<String>,
}

fn disabled() -> Error {
    Error::local(
        "benchmark_disabled",
        exit::USAGE,
        "live benchmark disabled here",
    )
}

fn project() -> Result<String> {
    if env::var_os("MEMOIRE_HOOK_DISABLE").is_some_and(|v| v == "1") {
        return Err(disabled());
    }
    let dir = env::current_dir()
        .and_then(|d| d.canonicalize())
        .map_err(|_| disabled())?;
    let private = match env::var_os("AGENT_MEMORY_DIR")
        .filter(|s| !s.is_empty())
        .map(PathBuf::from)
    {
        Some(path) => match path.strip_prefix("~") {
            Ok(rest) => env::home_dir().ok_or_else(disabled).map(|p| p.join(rest))?,
            Err(_) => path,
        },
        None => env::home_dir().ok_or_else(disabled)?.join(".memory"),
    };
    match private.canonicalize() {
        Ok(root) if dir.starts_with(&root) => return Err(disabled()),
        Ok(_) => {}
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(_) => return Err(disabled()),
    }
    super::super::scope::project_scope(&dir).ok_or_else(|| {
        Error::local(
            "project_required",
            exit::USAGE,
            "--live needs a Git checkout with a hosted origin",
        )
    })
}

fn task_tag(tag: &str) -> bool {
    tag.strip_prefix("task-").is_some_and(|slug| {
        !slug.is_empty()
            && slug.len() <= 28
            && !slug.starts_with('-')
            && !slug.ends_with('-')
            && slug.bytes().all(|c| c.is_ascii_lowercase() || c == b'-')
    })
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
    pub fn new(store: &'a Store) -> Result<Self> {
        let project = project()?;
        let mut scopes = vec![project];
        if let Some((_, path)) = scopes[0].split_once('/')
            && let Some((owner, _)) = path.split_once('/')
            && !owner.is_empty()
        {
            scopes.push(format!("org:{owner}"));
        }
        scopes.push("global".into());
        Ok(Self { store, scopes })
    }

    pub fn project(&self) -> &str {
        &self.scopes[0]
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

    pub fn reply(&self, action: Action) -> Result<Reply> {
        let leads = match action {
            Action::Search(topic) => self.matches(topic)?,
            Action::Quiet => Vec::new(),
            _ => self.handoffs(matches!(action, Action::Resume))?,
        };
        Ok(Reply {
            leads,
            target: None,
        })
    }

    fn handoffs(&self, tagged: bool) -> Result<Vec<Lead>> {
        let tags = ["task-rollout".to_string()];
        let rows = self.store.recall(Recall {
            query: None,
            scopes: Some(&self.scopes[..1]),
            statuses: &[],
            kinds: &["handoff".into()],
            tags: if tagged { &tags } else { &[] },
            limit: 3,
        })?;
        Ok(rows
            .into_iter()
            .filter(|(m, _)| {
                m.scope == self.project()
                    && m.kind == "handoff"
                    && Status::RECALLED.contains(&m.status)
                    && (!tagged || m.tags.contains(&tags[0]))
            })
            .take(3)
            .map(|(m, _)| Record::from(m).lead)
            .collect())
    }

    fn matches(&self, topic: Topic) -> Result<Vec<Lead>> {
        let graph = self.store.graph_query(Query {
            query: match topic {
                Topic::Workspace => "inspect git workspace changes",
                Topic::Review => "plan council review",
                Topic::Timeout => "debug shell timeout",
                Topic::Privacy => "inspect private memory storage",
            },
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
                    || (kind == "handoff" && scope != self.project())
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
                e.scope.as_deref() == Some(self.project())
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
