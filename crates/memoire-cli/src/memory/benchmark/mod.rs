//! Measure marginal context for a scripted session. Only the numeric
//! report can be serialized. Live data stays in memory for one replay.
mod report;

use super::{
    Store,
    context::{Action, Identity, Lead, Record, Source, State},
};
use crate::cli::BenchmarkArgs;
use crate::error::{Error, Result, exit};
use crate::output::Out;
use memoire_memory::model::Status;
use report::Report;

// None is a host start. "silent" clears only the simulated model window.
// Feed raw fixture prompts to the production classifier.
const WORKSPACE: &str = "Inspect git workspace changes";
const REVIEW: &str = "Plan council review";
const TIMEOUT: &str = "Debug shell timeout";
const PRIVACY: &str = "Inspect private memory storage";
const SESSION: &[(&str, Option<&str>)] = &[
    ("start", None),
    ("workspace", Some(WORKSPACE)),
    ("repeat", Some(WORKSPACE)),
    ("review", Some(REVIEW)),
    ("review-again", Some(REVIEW)),
    ("continue", Some("continue")),
    ("timeout", Some(TIMEOUT)),
    ("dispute", Some(TIMEOUT)),
    ("noise", Some("ok")),
    ("handoff", Some("keep going")),
    ("compact", None),
    ("rediscover", Some(WORKSPACE)),
    ("repeat", Some(WORKSPACE)),
    ("privacy", Some(PRIVACY)),
    ("review", Some(REVIEW)),
    ("continue", Some("continue")),
    ("silent", Some("continue")),
    ("tagged", Some("resume task-rollout")),
    ("timeout", Some(TIMEOUT)),
    ("repeat", Some(TIMEOUT)),
    ("privacy", Some(PRIVACY)),
    ("finish", Some("ok")),
];

struct Reply {
    leads: Vec<Lead>,
    target: Option<(String, Status)>,
}

pub(super) fn fixture(out: &Out, args: &BenchmarkArgs) -> Result<()> {
    let scopes = ["project:example.org/team/app", "org:team", "global"];
    let records = [
        "Rollout awaits compatibility checks",
        "Inspect changes in the active workspace",
        "Confirm the branch before pushing",
        "Review the current revision",
        "Keep reviewers independent",
        "Check timeouts in the login shell",
        "Use an isolated home for tests",
        "Keep private notes local",
        "Do not record credentials",
    ]
    .iter()
    .enumerate()
    .map(|(i, title)| Record {
        lead: Lead {
            id: format!("mem_{i:026}"),
            title: title.to_string(),
            kind: if i == 0 { "handoff" } else { "fact" }.into(),
            scope: scopes[i.saturating_sub(1) % 3].into(),
            status: Status::Confirmed,
            rev: (i == 0).then_some(1),
            tag: (i == 0).then(|| "task-rollout".into()),
            linked: i > 0 && i % 2 == 0,
        },
        body: "PRIVATE fixture detail. Verify the current state before proceeding.".into(),
    })
    .collect();
    replay(out, args, records, None)
}

fn fixture_reply(records: &mut [Record], event: &str, action: &Action) -> Reply {
    match event {
        "dispute" => records[5].lead.status = Status::Disputed,
        "handoff" => {
            records[0].lead.id = format!("mem_{}", "H".repeat(26));
            records[0].lead.title = "Rollout awaits rollback checks".into();
        }
        _ => {}
    }
    let candidates = match action {
        Action::Search(q) if q.contains("workspace") => &records[1..3],
        Action::Search(q) if q.contains("council") => &records[3..5],
        Action::Search(q) if q.contains("timeout") => &records[5..7],
        Action::Search(q) if q.contains("private") => &records[7..9],
        Action::Quiet | Action::Search(_) => &[],
        Action::Resume(Some(tag)) if tag != "task-rollout" => &[],
        _ => &records[..1],
    };
    // Expected availability is independent of which leads actually fit.
    let target = match event {
        "start" | "handoff" | "compact" | "silent" | "tagged" => Some(0),
        "workspace" | "rediscover" => Some(1),
        "review" => Some(3),
        "timeout" | "dispute" => Some(5),
        "privacy" => Some(7),
        _ => None,
    }
    .map(|i| (records[i].lead.id.clone(), records[i].lead.status));
    Reply {
        leads: candidates.iter().map(|r| r.lead.clone()).collect(),
        target,
    }
}

pub(super) fn live(out: &Out, args: &BenchmarkArgs, store: &Store) -> Result<()> {
    let source = Source::live(store)?;
    let records = source.snapshot()?;
    if records.is_empty() {
        return Err(Error::local(
            "empty_snapshot",
            exit::NOT_FOUND,
            "no current memories in the benchmark scopes",
        ));
    }
    replay(out, args, records, Some(source))
}

fn replay(
    out: &Out,
    args: &BenchmarkArgs,
    mut records: Vec<Record>,
    source: Option<Source<'_>>,
) -> Result<()> {
    let tokenizer = args
        .tokens
        .then(tiktoken_rs::o200k_base)
        .transpose()
        .map_err(|_| {
            Error::local(
                "tokenizer_failed",
                exit::FAILURE,
                "could not load the bundled o200k_base vocabulary",
            )
        })?;
    let count = |text: &str| match &tokenizer {
        Some(bpe) => bpe.count_ordinary(text),
        None => text.chars().count(),
    };
    let mut report = Report::new(args, records.len());
    let identity = Identity::new(args.provider, "benchmark-v1", "", None);
    let mut state = State::default();
    let mut comparison = State::default();
    for &(event, prompt) in SESSION {
        let action = prompt.map_or(Action::Start, Action::prompt);
        let reply = match &source {
            Some(live) => Reply {
                leads: live.leads(&action)?,
                target: None,
            },
            None => fixture_reply(&mut records, event, &action),
        };
        // One response per event. Only cross-turn lead suppression differs.
        comparison.forget_leads();
        let mut current = state.render(&identity, &action, &reply.leads);
        let mut repeated = comparison.render(&identity, &action, &reply.leads);
        if matches!(action, Action::Start)
            && let Some(live) = &source
            && let Some(project) = live.project()
        {
            let lines = live.activity(&current.emitted)?;
            current.add_activity(project, &lines);
            repeated.add_activity(project, &lines);
        }
        report.record(event, current, repeated, reply.target, &records, count);
    }
    report.print(out)
}
