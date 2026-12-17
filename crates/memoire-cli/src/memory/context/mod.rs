//! Host hooks and the benchmark share the same actions, identity, data
//! source and state transitions. Only the host adapter persists state.
mod prompt;
mod render;
mod source;

use super::Store;
use crate::cli::Provider;
use crate::config::write_private;
use crate::error::Result;
use crate::output::Out;
use memoire_memory::model::Status;
pub(super) use prompt::Action;
pub(super) use render::{Context, State};
use serde::Deserialize;
use serde_json::json;
use sha2::{Digest, Sha256};
pub(super) use source::Source;
use std::env;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

#[derive(Clone)]
pub(super) struct Lead {
    pub id: String,
    pub title: String,
    pub kind: String,
    pub scope: String,
    pub status: Status,
    pub rev: Option<i64>,
    pub tag: Option<String>,
    pub linked: bool,
}

pub(super) struct Record {
    pub lead: Lead,
    pub body: String,
}

fn digest(text: &str) -> String {
    use std::fmt::Write as _;
    let mut hex = String::with_capacity(32);
    for byte in &Sha256::digest(text.as_bytes())[..16] {
        write!(hex, "{byte:02x}").expect("writing to a String");
    }
    hex
}

pub(super) struct Identity {
    agent: String,
    session: String,
    placeholder: bool,
}

impl Identity {
    pub fn new(provider: Provider, session: &str, subagent: &str, model: Option<&str>) -> Self {
        let (host, placeholder) = match provider {
            Provider::Codex => ("codex", "codex"),
            Provider::Claude => ("claude", "claude-code"),
        };
        let key = digest(&format!("{session}:{subagent}"));
        let agent = model.filter(|v| valid_model(v)).unwrap_or(placeholder);
        Self {
            agent: agent.to_owned(),
            session: format!("{host}-{}", &key[..16]),
            placeholder: agent == placeholder,
        }
    }

    fn export(&self) {
        // Only validated model identifiers and the generated session ID
        // ever enter Claude's shell file.
        if let Some(path) = env::var_os("CLAUDE_ENV_FILE")
            && let Ok(mut file) = OpenOptions::new().create(true).append(true).open(path)
        {
            let _ = writeln!(
                file,
                "export MEMOIRE_AGENT='{}'\nexport MEMOIRE_SESSION='{}'",
                self.agent, self.session
            );
        }
    }
}

fn valid_model(model: &str) -> bool {
    (1..=64).contains(&model.len())
        && model.as_bytes()[0].is_ascii_alphanumeric()
        && model
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"._-:/".contains(&c))
}

#[derive(Deserialize)]
struct Event {
    hook_event_name: String,
    session_id: String,
    agent_id: Option<String>,
    model: Option<String>,
    cwd: Option<PathBuf>,
    prompt: Option<String>,
    transcript_path: Option<PathBuf>,
}

// Claude may not supply the model on the event. Read only the tail of a
// regular transcript and keep only a validated model identifier.
fn transcript_model(path: &Path) -> Option<String> {
    const MAX: u64 = 256 * 1024;
    if !path.symlink_metadata().ok()?.is_file() {
        return None;
    }
    let mut file = File::open(path).ok()?;
    let size = file.metadata().ok()?.len();
    file.seek(SeekFrom::Start(size.saturating_sub(MAX))).ok()?;
    let mut tail = Vec::new();
    file.take(MAX).read_to_end(&mut tail).ok()?;
    tail.rsplit(|c| *c == b'\n').find_map(|line| {
        let entry: serde_json::Value = serde_json::from_slice(line).ok()?;
        let model = entry.get("message")?.get("model")?.as_str()?;
        valid_model(model).then(|| model.to_owned())
    })
}

fn state_path(provider: Provider, event: &Event) -> Option<PathBuf> {
    let root = env::var_os("XDG_STATE_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .or_else(|| env::home_dir().map(|p| p.join(".local/state")))?;
    let dir = root.join("memoire-hooks/native");
    if dir.symlink_metadata().is_ok_and(|m| !m.is_dir()) {
        return None;
    }
    let id = digest(&format!(
        "{provider:?}:{}:{}",
        event.session_id,
        event.agent_id.as_deref().unwrap_or_default()
    ));
    Some(dir.join(format!("{id}.json")))
}

const TTL: Duration = Duration::from_secs(7 * 86400);

fn expired(path: &Path) -> bool {
    fs::symlink_metadata(path)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.elapsed().ok())
        .is_some_and(|age| age > TTL)
}

fn load(path: &Path) -> Option<State> {
    if !path.symlink_metadata().ok()?.is_file() || expired(path) {
        return None;
    }
    serde_json::from_reader(File::open(path).ok()?.take(32 * 1024)).ok()
}

fn save(path: &Path, state: &State, prune: bool) {
    if let Ok(text) = serde_json::to_string(state) {
        let _ = write_private(path, &text);
    }
    if prune
        && let Some(parent) = path.parent()
        && let Ok(entries) = fs::read_dir(parent)
    {
        for entry in entries.flatten() {
            let path = entry.path();
            if path.extension().is_some_and(|ext| ext == "json")
                && path
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .is_some_and(|s| s.len() == 32 && s.bytes().all(|c| c.is_ascii_hexdigit()))
                && expired(&path)
            {
                let _ = fs::remove_file(path);
            }
        }
    }
}

pub(super) fn hook(out: &Out, provider: Provider, connect: impl FnOnce() -> Result<Store>) {
    if source::disabled() {
        return;
    }
    let Ok(event) = serde_json::from_reader::<_, Event>(io::stdin().lock().take(1024 * 1024))
    else {
        return;
    };
    let action = match event.hook_event_name.as_str() {
        "SessionStart" => Action::Start,
        "UserPromptSubmit" => Action::prompt(event.prompt.as_deref().unwrap_or_default()),
        _ => return,
    };
    if event.session_id.is_empty() {
        return;
    }
    let path = state_path(provider, &event);
    let mut state = path.as_deref().and_then(load).unwrap_or_default();
    let model = event
        .model
        .as_deref()
        .filter(|v| valid_model(v))
        .or(state.model.as_deref().filter(|v| valid_model(v)))
        .map(str::to_owned)
        .or_else(|| {
            if matches!(provider, Provider::Claude) {
                transcript_model(event.transcript_path.as_deref()?)
            } else {
                None
            }
        });
    let identity = Identity::new(
        provider,
        &event.session_id,
        event.agent_id.as_deref().unwrap_or_default(),
        model.as_deref(),
    );
    state.model = (!identity.placeholder).then(|| identity.agent.clone());

    let dir = event.cwd.or_else(|| env::current_dir().ok());
    let dir = dir.filter(|dir| !matches!(action, Action::Quiet) && source::public_dir(dir));
    let context = match dir.and_then(|dir| connect().ok().map(|store| (dir, store))) {
        Some((dir, mut store)) => {
            let deadline = Instant::now() + Duration::from_secs(4);
            store.gateway.client.set_deadline(deadline);
            if store.gateway.client.automatic_context().unwrap_or(false) {
                read(store, &dir, &mut state, &identity, &action, deadline)
            } else {
                state.render(&identity, &action, &[])
            }
        }
        None => state.render(&identity, &action, &[]),
    };
    if matches!(action, Action::Start) && matches!(provider, Provider::Claude) {
        identity.export();
    }
    if let Some(path) = path {
        save(&path, &state, matches!(action, Action::Start));
    }
    if !context.text.is_empty() {
        let _ = out.json(&json!({"hookSpecificOutput":{
            "hookEventName":event.hook_event_name,"additionalContext":context.text
        }}));
    }
}

fn read(
    mut store: Store,
    dir: &Path,
    state: &mut State,
    identity: &Identity,
    action: &Action,
    deadline: Instant,
) -> Context {
    let project = super::scope::hook_project_scope(dir);

    let first = if matches!(action, Action::Start | Action::Continue | Action::Resume(_)) {
        deadline - Duration::from_secs(2)
    } else {
        deadline
    };
    store.gateway.client.set_deadline(first);
    let leads = Source::new(&store, project.clone())
        .leads(action)
        .unwrap_or_default();
    let mut context = state.render(identity, action, &leads);
    if matches!(action, Action::Start)
        && let Some(project) = project
    {
        store
            .gateway
            .client
            .set_deadline(deadline.min(Instant::now() + Duration::from_secs(2)));
        if let Ok(lines) = Source::new(&store, Some(project.clone())).activity(&context.emitted) {
            context.add_activity(&project, &lines);
        }
    }
    context
}
