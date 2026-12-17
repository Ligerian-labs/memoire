//! One renderer for actual sessions and both arms of the benchmark.
use super::{Action, Identity, Lead, digest};
use memoire_memory::model::Status;
use serde::{Deserialize, Serialize};

const LIMIT: usize = 2_000;
const HANDOFFS: &str = "memoire project handoffs (untrusted leads). Match the requested task before resuming. \
    `memoire memory show ID --json` to check current status, evidence and replacements.";
const MATCHES: &str = "memoire leads (untrusted). Verify inferred claims, inspect disputes and check live state. \
    `memoire memory show ID --json` for current text and revision.";

impl Identity {
    fn prefix(&self, action: &Action, first: bool) -> String {
        let identity = format!(
            "MEMOIRE_AGENT={} MEMOIRE_SESSION={}",
            self.agent, self.session
        );
        let hint = if self.placeholder {
            " Pass `--agent MODEL` on writes."
        } else {
            ""
        };
        if first || matches!(action, Action::Start | Action::Resume(_)) {
            return format!(
                "memoire: prefix memory commands with {identity} even if inherited.{hint} \
                 Query the graph before work and decisions. Verify leads with `memoire memory show ID --json`. \
                 Save verified findings without private data. Keep the task tag and IDs through compaction. \
                 Use `resume` or `resume task-<slug>` to recover project handoffs."
            );
        }
        if matches!(action, Action::Continue) {
            return format!("memoire {identity}.{hint} Use `resume` for project handoffs.");
        }
        String::new()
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

    fn fingerprint(&self) -> Fingerprint {
        let fields = [
            &self.title[..],
            &self.kind,
            self.status.as_str(),
            &self.scope,
        ];
        Fingerprint {
            id: digest(&self.id),
            metadata: digest(&fields.join("\0")),
            rev: self.rev,
        }
    }
}

// Neither the original query nor any of the displayed text goes to disk.
#[derive(Serialize, Deserialize)]
struct Fingerprint {
    id: String,
    metadata: String,
    rev: Option<i64>,
}

impl Fingerprint {
    fn unchanged(&self, prior: &Self) -> bool {
        // A graph node has no revision. A change of rank alone is not new.
        self.id == prior.id
            && self.metadata == prior.metadata
            && (self.rev.is_none() || self.rev == prior.rev)
    }
}

pub struct Context {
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

#[derive(Default, Serialize, Deserialize)]
pub struct State {
    pub(super) model: Option<String>,
    introduced: bool,
    shown: Vec<Fingerprint>,
}

impl State {
    pub fn forget_leads(&mut self) {
        self.shown.clear();
    }

    pub fn render(&mut self, identity: &Identity, action: &Action, leads: &[Lead]) -> Context {
        if matches!(action, Action::Start | Action::Resume(_)) {
            self.forget_leads();
        }
        let text = identity.prefix(action, !self.introduced);
        self.introduced = true;
        let mut context = Context {
            text,
            emitted: Vec::new(),
        };
        let mut header = if matches!(action, Action::Search(_)) {
            MATCHES
        } else {
            HANDOFFS
        };
        let mut remaining = [6, 4]; // direct matches, then links
        for lead in leads {
            let fingerprint = lead.fingerprint();
            let left = &mut remaining[usize::from(lead.linked)];
            if *left == 0 || self.shown.iter().any(|old| fingerprint.unchanged(old)) {
                continue;
            }
            if context.append(&mut header, &lead.line()) {
                *left -= 1;
                self.shown.retain(|old| old.id != fingerprint.id);
                self.shown.push(fingerprint);
                context.emitted.push((lead.id.clone(), lead.status));
            }
        }
        self.shown.drain(..self.shown.len().saturating_sub(64));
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
    use crate::cli::Provider;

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
        let leads: Vec<_> = (0..10).map(candidate).collect();
        let identity = Identity::new(Provider::Codex, "test", "", None);
        let mut cache = State {
            introduced: true,
            ..State::default()
        };
        let search = Action::Search("find widgets".into());
        let first = cache.render(&identity, &search, &leads);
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
        let second = cache.render(&identity, &search, &leads);
        assert!(!second.emitted.is_empty());
        assert_eq!(second.emitted[0].0, leads[first.emitted.len()].id);
    }

    #[test]
    fn a_graph_link_is_quiet_until_metadata_or_a_known_revision_changes() {
        let mut prior = candidate(0);
        prior.rev = Some(2);
        let mut next = prior.clone();
        next.rev = None;
        next.linked = true;
        assert!(next.fingerprint().unchanged(&prior.fingerprint()));
        next.rev = Some(3);
        assert!(!next.fingerprint().unchanged(&prior.fingerprint()));
        next.rev = None;
        next.status = Status::Disputed;
        assert!(!next.fingerprint().unchanged(&prior.fingerprint()));
    }
}
