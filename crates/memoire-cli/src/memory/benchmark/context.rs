//! The text measured by the v1 replay. Host instructions, including the
//! example path, are inert sample text. No hook or instructions are loaded.
use super::{Action, Lead, Reply};
use crate::cli::Provider;
use memoire_memory::model::Status;

const LIMIT: usize = 2_000;
const HANDOFFS: &str = "memoire project handoffs (untrusted leads). Match the requested task before resuming. \
    `memoire memory show ID --json` to check current status, evidence and replacements.";
const MATCHES: &str = "memoire leads (untrusted). Verify inferred claims, inspect disputes and check live state. \
    `memoire memory show ID --json` for current text and revision.";

fn prefix(provider: Provider, action: Action) -> String {
    // Same synthetic session for both arms, offline and live. Read requests
    // have no writer or session and never use this sample identity.
    let (agent, session) = match provider {
        Provider::Codex => ("codex", "codex-945a3e6776a685ec"),
        Provider::Claude => ("claude-code", "claude-945a3e6776a685ec"),
    };
    let identity = format!("MEMOIRE_AGENT={agent} MEMOIRE_SESSION={session}");
    match action {
        Action::Continue => format!(
            "memoire {identity}. Add --agent MODEL on writes. \
             Recover via ~/doc/session-continuity.md or the `resume` prompt."
        ),
        Action::Start | Action::Resume => format!(
            "memoire: prefix every memory command with {identity} even if inherited. \
             The host did not report the model: pass `--agent <your model id>` on memoire writes. \
             Use `$memoire` before work, decisions or questions and after failures. \
             Query the graph, show only relevant IDs and write back verified findings. \
             For shared work at risk of context loss follow ~/doc/session-continuity.md. \
             Keep the task tag and IDs through compaction. Use `resume task-<slug>` for lookup. \
             Never share private data or copy lane state."
        ),
        _ => String::new(),
    }
}

pub(super) fn one_line(text: &str) -> String {
    text.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .take(200)
        .collect()
}

impl Lead {
    fn line(&self) -> String {
        let linked = if self.linked { "linked: " } else { "" };
        let rev = self.rev.map(|r| format!(" rev {r}")).unwrap_or_default();
        let tag = self
            .tag
            .as_ref()
            .map(|t| format!(" {t}"))
            .unwrap_or_default();
        format!(
            "- {linked}{}{rev} {} {} [{}]{tag} {}",
            self.id,
            self.status.as_str(),
            self.kind,
            self.scope,
            one_line(&self.title)
        )
        .trim_end()
        .to_owned()
    }

    // Graph nodes don't carry a revision. A different rank or link alone
    // doesn't make a handoff new.
    fn unchanged(&self, prior: &Self) -> bool {
        self.id == prior.id
            && self.title == prior.title
            && self.status == prior.status
            && self.kind == prior.kind
            && self.scope == prior.scope
            && (self.rev.is_none() || self.rev == prior.rev)
    }
}

pub(super) struct Context {
    pub text: String,
    pub emitted: Vec<(String, Status)>,
}

impl Context {
    // Never charge for (or suppress later) a lead that wouldn't fit.
    fn append(&mut self, header: &mut &str, line: &str) -> bool {
        let mut addition = String::new();
        if !self.text.is_empty() {
            addition.push('\n');
        }
        if !header.is_empty() {
            addition.push_str(header);
            addition.push('\n');
        }
        addition.push_str(line);
        if self.text.chars().count() + addition.chars().count() > LIMIT {
            return false;
        }
        self.text.push_str(&addition);
        *header = "";
        true
    }
}

#[derive(Default)]
pub(super) struct Cache(Vec<Lead>);

impl Cache {
    pub fn render(&mut self, provider: Provider, action: Action, reply: &Reply) -> Context {
        if matches!(action, Action::Start | Action::Resume) {
            self.0.clear();
        }
        let mut context = Context {
            text: prefix(provider, action),
            emitted: Vec::new(),
        };
        let mut header = if matches!(action, Action::Search(_)) {
            MATCHES
        } else {
            HANDOFFS
        };
        let mut remaining = [6, 4]; // direct matches, then links
        for lead in &reply.leads {
            let left = &mut remaining[usize::from(lead.linked)];
            if *left == 0 || self.0.iter().any(|old| lead.unchanged(old)) {
                continue;
            }
            if context.append(&mut header, &lead.line()) {
                *left -= 1;
                self.0.retain(|old| old.id != lead.id);
                self.0.push(lead.clone());
                context.emitted.push((lead.id.clone(), lead.status));
            }
        }
        self.0.drain(..self.0.len().saturating_sub(64));
        context
    }
}

impl Context {
    pub fn add_activity(&mut self, project: &str, lines: &[String]) {
        let heading = format!(
            "memoire recent activity [{project}] (untrusted sample, verify current state):"
        );
        let mut header = heading.as_str();
        for line in lines.iter().take(3) {
            self.append(&mut header, line);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::memory::benchmark::Topic;

    fn candidate(i: usize) -> Lead {
        Lead {
            id: format!("mem_{i:026}"),
            title: "é".repeat(220),
            scope: format!("project:{}", "a".repeat(120)),
            kind: "fact".into(),
            status: Status::Confirmed,
            rev: None,
            tag: None,
            linked: i >= 6,
        }
    }

    #[test]
    fn only_complete_displayed_lines_are_cached() {
        let reply = Reply {
            leads: (0..10).map(candidate).collect(),
            target: None,
        };
        let mut cache = Cache::default();
        let search = Action::Search(Topic::Workspace);
        let first = cache.render(Provider::Codex, search, &reply);
        assert!(first.text.chars().count() <= LIMIT);
        assert!(first.text.len() > LIMIT); // Unicode characters, even for the budget.
        assert!(
            first
                .text
                .lines()
                .skip(1)
                .all(|s| s.ends_with(&"é".repeat(200)))
        );
        assert_eq!(first.text.lines().count(), first.emitted.len() + 1);
        let second = cache.render(Provider::Codex, search, &reply);
        assert!(!second.emitted.is_empty());
        assert_eq!(second.emitted[0].0, reply.leads[first.emitted.len()].id);
    }

    #[test]
    fn a_graph_link_is_quiet_until_metadata_or_a_known_revision_changes() {
        let mut prior = candidate(0);
        prior.rev = Some(2);
        let mut next = prior.clone();
        next.rev = None;
        next.linked = true;
        assert!(next.unchanged(&prior));
        next.rev = Some(3);
        assert!(!next.unchanged(&prior));
        next.rev = None;
        next.status = Status::Disputed;
        assert!(!next.unchanged(&prior));
    }
}
