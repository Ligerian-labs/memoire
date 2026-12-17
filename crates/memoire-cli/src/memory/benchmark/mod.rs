//! Measure marginal context for a scripted session. Only the numeric
//! report can be serialized. Live data stays in memory for one replay.
mod context;
mod live;
mod report;

use super::Store;
use crate::cli::BenchmarkArgs;
use crate::error::{Error, Result, exit};
use crate::output::Out;
use context::Cache;
use memoire_memory::model::Status;
use report::Report;

#[derive(Clone, Copy)]
enum Topic {
    Workspace,
    Review,
    Timeout,
    Privacy,
}

#[derive(Clone, Copy)]
enum Action {
    Start,
    Search(Topic),
    Continue,
    Resume,
    Quiet,
}

// Two host starts and twenty prompts. Silent loss clears the model's
// window without informing the hook. A tagged resume resets both.
const SESSION: &[(&str, Action)] = {
    use Action::*;
    use Topic::*;
    &[
        ("start", Start),
        ("workspace", Search(Workspace)),
        ("repeat", Search(Workspace)),
        ("review", Search(Review)),
        ("review-again", Search(Review)),
        ("continue", Continue),
        ("timeout", Search(Timeout)),
        ("dispute", Search(Timeout)),
        ("noise", Quiet),
        ("handoff", Continue),
        ("compact", Start),
        ("rediscover", Search(Workspace)),
        ("repeat", Search(Workspace)),
        ("privacy", Search(Privacy)),
        ("review", Search(Review)),
        ("continue", Continue),
        ("silent", Continue),
        ("tagged", Resume),
        ("timeout", Search(Timeout)),
        ("repeat", Search(Timeout)),
        ("privacy", Search(Privacy)),
        ("finish", Quiet),
    ]
};

#[derive(Clone)]
struct Lead {
    id: String,
    title: String,
    kind: String,
    scope: String,
    status: Status,
    rev: Option<i64>,
    tag: Option<String>,
    linked: bool,
}

struct Record {
    lead: Lead,
    body: String,
}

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

fn fixture_reply(records: &mut [Record], event: &str, action: Action) -> Reply {
    match event {
        "dispute" => records[5].lead.status = Status::Disputed,
        "handoff" => {
            records[0].lead.id = format!("mem_{}", "H".repeat(26));
            records[0].lead.title = "Rollout awaits rollback checks".into();
        }
        _ => {}
    }
    let candidates = match action {
        Action::Search(Topic::Workspace) => &records[1..3],
        Action::Search(Topic::Review) => &records[3..5],
        Action::Search(Topic::Timeout) => &records[5..7],
        Action::Search(Topic::Privacy) => &records[7..9],
        Action::Quiet => &[],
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
    let source = live::Source::new(store)?;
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
    source: Option<live::Source<'_>>,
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
    let mut cache = Cache::default();
    for &(event, action) in SESSION {
        let reply = match &source {
            Some(live) => live.reply(action)?,
            None => fixture_reply(&mut records, event, action),
        };
        // One response per event. The comparison keeps within-event
        // suppression and the same budgets, but forgets earlier events.
        let mut current = cache.render(args.provider, action, &reply);
        let mut repeated = Cache::default().render(args.provider, action, &reply);
        if matches!(action, Action::Start)
            && let Some(live) = &source
        {
            // Both caches have just reset and shown the same handoffs.
            let lines = live.activity(&current.emitted)?;
            current.add_activity(live.project(), &lines);
            repeated.add_activity(live.project(), &lines);
        }
        report.record(event, current, repeated, reply.target, &records, count);
    }
    report.print(out)
}
