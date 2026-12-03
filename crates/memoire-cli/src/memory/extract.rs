//! `graph extract`: has a model read the pending memories.
//!
//! The CLI runs no model. It runs the command it is given once per
//! memory, through `sh -c`, with a prompt on standard input that holds the
//! memory and its candidates, and stores the JSON object the command
//! prints as that memory's annotation. Memory text travels on standard
//! input only, never in an argument, where other processes could read it.
//!
//! A model's answer is not a person's: what the store would refuse of it
//! is left out, item by item, so one bad name does not cost the whole
//! reading, and the memory does not stay pending to be read, and refused,
//! again.
use super::Context;
use crate::cli::ExtractArgs;
use crate::error::{Error, Result, exit};
use memoire_api::graph::{MAX_ENTITIES, MAX_LINKS};
use memoire_memory::graph::extract::{Annotate, ENTITY_NAME_MAX_CHARS, grounded};
use memoire_memory::graph::{ModelLink, Pending, entity_slug, parse_relation};
use memoire_memory::model::parse_memory_id;
use serde::Deserialize;
use serde_json::json;
use std::io::Write as _;
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};

/// What the command reads, with the memory in place of the names in
/// angle brackets.
const PROMPT: &str = r#"You read one memory from a team's shared memory and say what it is about.
Answer with one JSON object and nothing else:
{"entities": ["..."], "links": [{"to": "mem_...", "relation": "...", "score": 0.0}]}
- entities: at most 8 names of the concrete things the memory is about (a component, a tool, a file, a product, a role). Short noun phrases, written as the text writes them. No generic words.
- links: only to candidate memories listed below, and only when the texts make the relation clear. relation is one of depends_on, elaborates, contradicts, same_topic, example_of, caused_by. score is how sure you are, from 0 to 1. An empty list is a good answer.

Memory <id> (<kind>)
Title: <title>
Body:
<body>

Candidates:
<candidates>
"#;

/// How often a running command is looked at.
const POLL: Duration = Duration::from_millis(10);

/// What a model answers, and what `graph annotate --file` reads: the
/// entities and links of one annotation.
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
pub struct Answer {
    #[serde(default)]
    pub entities: Vec<String>,
    #[serde(default)]
    pub links: Vec<ModelLink>,
}

/// [`PROMPT`] for `memory`. Each name is replaced once, in one pass, so
/// text of the memory that holds a name in angle brackets stays as it is.
fn prompt(memory: &Pending) -> String {
    let candidates = if memory.candidates.is_empty() {
        "none".to_owned()
    } else {
        let lines: Vec<String> = memory
            .candidates
            .iter()
            .map(|c| format!("- {}: {}", c.id, c.title))
            .collect();
        lines.join("\n")
    };
    let values = [
        ("<id>", memory.id.as_str()),
        ("<kind>", memory.kind.as_str()),
        ("<title>", memory.title.as_str()),
        ("<body>", memory.body.trim_end()),
        ("<candidates>", candidates.as_str()),
    ];
    let mut text = String::with_capacity(PROMPT.len() + memory.body.len() + candidates.len());
    let mut rest = PROMPT;
    for (name, value) in values {
        let (before, after) = rest.split_once(name).expect("the prompt names each field");
        text.push_str(before);
        text.push_str(value);
        rest = after;
    }
    text.push_str(rest);
    text
}

/// Why a command gave no output to read: the code of the failure and
/// what to say of it.
type Stopped = (&'static str, String);

/// Everything `pipe` gives, read on a thread of its own. The thread ends
/// with the pipe, which a process the command left behind may hold open
/// after the command is gone: nothing waits for it then.
fn drain(mut pipe: impl std::io::Read + Send + 'static) -> mpsc::Receiver<Vec<u8>> {
    let (sender, receiver) = mpsc::channel();
    std::thread::spawn(move || {
        let mut bytes = Vec::new();
        let _ = pipe.read_to_end(&mut bytes);
        let _ = sender.send(bytes);
    });
    receiver
}

/// Runs `command` through `sh -c` with `input` on its standard input;
/// what it printed. A command still running after `timeout` is killed.
fn run_command(
    command: &str,
    input: String,
    timeout: Duration,
) -> std::result::Result<String, Stopped> {
    let failed = |why: String| ("extract_command_failed", why);
    let mut child = Command::new("sh")
        .arg("-c")
        .arg(command)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| failed(format!("sh did not start: {e}")))?;
    let mut pipe = child.stdin.take().expect("standard input is piped");
    // Written beside the read of its output, so neither pipe fills. A
    // command that does not read its input closes the pipe: not an error.
    std::thread::spawn(move || {
        let _ = pipe.write_all(input.as_bytes());
    });
    let printed = drain(child.stdout.take().expect("standard output is piped"));
    let said = drain(child.stderr.take().expect("standard error is piped"));
    let deadline = Instant::now() + timeout;
    let timed_out = || {
        (
            "extract_command_timeout",
            format!(
                "the command ran past {} seconds and was killed; raise --timeout if the model needs longer",
                timeout.as_secs()
            ),
        )
    };
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if Instant::now() < deadline => std::thread::sleep(POLL),
            Ok(None) => {
                // The child this function started, and nothing else.
                let _ = child.kill();
                let _ = child.wait();
                return Err(timed_out());
            }
            Err(e) => return Err(failed(format!("the command did not finish: {e}"))),
        }
    };
    // The command is gone; its output ends unless a process it started
    // still holds the pipe, which the same deadline bounds.
    let rest = |pipe: &mpsc::Receiver<Vec<u8>>| {
        pipe.recv_timeout(deadline.saturating_duration_since(Instant::now()))
    };
    if !status.success() {
        let said = rest(&said).unwrap_or_default();
        let said = String::from_utf8_lossy(&said);
        let last = said.lines().rev().find(|line| !line.trim().is_empty());
        return Err(failed(match last {
            Some(line) => {
                let line: String = line.trim().chars().take(200).collect();
                format!("the command failed ({status}): {line}")
            }
            None => format!("the command failed ({status})"),
        }));
    }
    let printed = rest(&printed).map_err(|_| timed_out())?;
    Ok(String::from_utf8_lossy(&printed).into_owned())
}

/// The JSON object in what a model printed: from the first `{` to the
/// last `}`, whatever prose or fence surrounds it.
fn answer(output: &str) -> std::result::Result<Answer, Stopped> {
    let invalid = |why: String| ("extract_invalid_answer", why);
    let object = output
        .find('{')
        .zip(output.rfind('}'))
        .filter(|(start, end)| start < end)
        .map(|(start, end)| &output[start..=end])
        .ok_or_else(|| invalid("the command printed no JSON object".to_owned()))?;
    serde_json::from_str(object)
        .map_err(|e| invalid(format!("the command's JSON is not an annotation: {e}")))
}

/// A model's answer as the store takes it, and how much of it was left
/// out.
#[derive(Debug, Default, PartialEq)]
struct Reading {
    entities: Vec<String>,
    links: Vec<ModelLink>,
    dropped_entities: usize,
    dropped_links: usize,
}

/// What of `answer` the store takes for `memory`. An entity stays when it
/// is one line of at most [`ENTITY_NAME_MAX_CHARS`] characters with a
/// letter or a digit, and the memory's title and body name it; a link,
/// when it goes to a candidate of the memory, by a relation, with a score
/// from 0 to 1 or none. A name said twice is said once, and counts as
/// nothing dropped. At most [`MAX_ENTITIES`] and [`MAX_LINKS`] stay.
fn clean(memory: &Pending, answer: Answer) -> Reading {
    let mut reading = Reading::default();
    let mut slugs: Vec<String> = Vec::new();
    for name in &answer.entities {
        let name = name.trim();
        let slug = entity_slug(name).filter(|_| {
            name.chars().count() <= ENTITY_NAME_MAX_CHARS
                && !name.chars().any(char::is_control)
                && grounded(name, &memory.title, &memory.body)
        });
        match slug {
            Some(slug) if slugs.contains(&slug) => {}
            Some(slug) if slugs.len() < MAX_ENTITIES => {
                slugs.push(slug);
                reading.entities.push(name.to_owned());
            }
            _ => reading.dropped_entities += 1,
        }
    }
    for link in answer.links {
        let to_candidate =
            parse_memory_id(&link.to).is_ok_and(|id| memory.candidates.iter().any(|c| c.id == id));
        let sure = link.score.is_none_or(|score| (0.0..=1.0).contains(&score));
        if to_candidate
            && sure
            && parse_relation(&link.relation).is_ok()
            && reading.links.len() < MAX_LINKS
        {
            reading.links.push(link);
        } else {
            reading.dropped_links += 1;
        }
    }
    reading
}

/// Whether `error` says the store cannot be written at all, so every
/// other memory would fail the same way after its model ran.
fn stops_the_run(error: &Error) -> bool {
    matches!(
        error.exit_code(),
        exit::AUTH | exit::DENIED | exit::UNAVAILABLE
    )
}

/// Reports one memory's failure on standard error.
fn report(ctx: &Context<'_>, id: &str, error: &Error) {
    if ctx.out.json {
        let mut value = error.to_json();
        value["error"]["memory_id"] = json!(id);
        eprintln!("{value}");
    } else {
        eprintln!("memoire: {id}: {}", error.message());
    }
}

/// Says on standard error what of a memory's answer was left out.
fn note_dropped(ctx: &Context<'_>, id: &str, reading: &Reading) {
    let (entities, links) = (reading.dropped_entities, reading.dropped_links);
    if entities + links == 0 {
        return;
    }
    if ctx.out.json {
        eprintln!(
            "{}",
            json!({"note": {"code": "extract_dropped", "memory_id": id,
                            "entities": entities, "links": links}})
        );
    } else {
        eprintln!(
            "memoire: {id}: left out of the answer, which the store would refuse: entities {entities}, links {links}"
        );
    }
}

/// `graph extract`: the model's reading of each pending memory, stored.
/// A memory whose command fails, runs past the timeout, prints no
/// annotation, or whose annotation the store refuses is reported and the
/// run goes on.
pub fn run(ctx: &Context<'_>, args: &ExtractArgs) -> Result<()> {
    let scopes = (!args.scopes.is_empty()).then_some(args.scopes.as_slice());
    let timeout = Duration::from_secs(args.timeout);
    let pending = ctx.store.pending(scopes, args.limit)?;
    let (mut annotated, mut failed) = (0, 0);
    for memory in &pending {
        let read = run_command(&args.exec, prompt(memory), timeout)
            .and_then(|output| answer(&output))
            .map(|answer| clean(memory, answer))
            .map_err(|(code, why)| Error::local(code, exit::FAILURE, why));
        let stored = read.and_then(|reading| {
            note_dropped(ctx, &memory.id, &reading);
            ctx.store.annotate(
                &ctx.labels,
                Annotate {
                    id: memory.id.clone(),
                    rev: memory.rev,
                    entities: reading.entities,
                    links: reading.links,
                },
            )
        });
        match stored {
            Ok(_) => annotated += 1,
            Err(e) if stops_the_run(&e) => return Err(e),
            Err(e) => {
                report(ctx, &memory.id, &e);
                failed += 1;
            }
        }
    }
    if ctx.out.json {
        ctx.out
            .json(&json!({"annotated": annotated, "failed": failed}))?;
    } else {
        ctx.out
            .line(&format!("Annotated {annotated}, failed {failed}"))?;
    }
    if failed > 0 {
        return Err(Error::local(
            "extract_failed",
            exit::FAILURE,
            format!("{failed} of {} memories were not annotated", pending.len()),
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use memoire_memory::graph::PendingCandidate;

    const A: &str = "mem_01JD0Q7ZQ5Y8W1N3K4M5P6R7S8";
    const B: &str = "mem_01JD0Q7ZQ5Y8W1N3K4M5P6R7S9";

    fn pending() -> Pending {
        Pending {
            id: A.into(),
            rev: 2,
            kind: "pitfall".into(),
            scope: "global".into(),
            title: "Deploys need the VPN".into(),
            body: "Connect first.\nThen deploy <body> <candidates>.\n".into(),
            candidates: vec![PendingCandidate {
                id: B.into(),
                title: "The VPN drops <id> at night".into(),
            }],
        }
    }

    #[test]
    fn the_prompt_holds_the_memory_and_its_candidates() {
        let text = prompt(&pending());
        assert!(text.starts_with("You read one memory from a team's shared memory"));
        assert!(
            text.ends_with(&format!(
                "\n\nMemory {A} (pitfall)\nTitle: Deploys need the VPN\n\
                 Body:\nConnect first.\nThen deploy <body> <candidates>.\n\n\
                 Candidates:\n- {B}: The VPN drops <id> at night\n"
            )),
            "{text}"
        );
        // Where it lives and how it is tagged are not what it says.
        assert!(!text.contains("global") && !text.contains("Tags"), "{text}");
        let bare = Pending {
            candidates: Vec::new(),
            body: String::new(),
            ..pending()
        };
        assert!(
            prompt(&bare).ends_with("Title: Deploys need the VPN\nBody:\n\n\nCandidates:\nnone\n"),
            "{}",
            prompt(&bare)
        );
    }

    #[test]
    fn the_answer_is_the_object_in_what_was_printed() {
        let wrapped = format!(
            "Here is what I found:\n```json\n{{\"entities\": [\"VPN\"], \"links\": \
             [{{\"to\": \"{B}\", \"relation\": \"same_topic\", \"score\": 0.9}}]}}\n```\nDone."
        );
        let read = answer(&wrapped).unwrap();
        assert_eq!(read.entities, ["VPN"]);
        assert_eq!(
            read.links,
            [ModelLink {
                to: B.into(),
                relation: "same_topic".into(),
                score: Some(0.9),
            }]
        );
        // What is left out is empty, what is added is ignored.
        assert_eq!(
            answer(r#"{"why": "nothing concrete"}"#).unwrap(),
            Answer::default()
        );
        for none in ["", "I could not read it.", "} {"] {
            let (code, why) = answer(none).unwrap_err();
            assert_eq!(code, "extract_invalid_answer");
            assert!(why.contains("no JSON object"), "{none}");
        }
        for bad in [
            "{not json}",
            r#"{"entities": "VPN"}"#,
            r#"{"links": [{"to": 1}]}"#,
        ] {
            assert!(
                answer(bad).unwrap_err().1.contains("not an annotation"),
                "{bad}"
            );
        }
    }

    fn link(to: &str, relation: &str, score: Option<f64>) -> ModelLink {
        ModelLink {
            to: to.into(),
            relation: relation.into(),
            score,
        }
    }

    #[test]
    fn what_the_store_would_refuse_of_an_answer_is_left_out() {
        let lower = B.to_lowercase();
        let lower = format!("mem_{}", &lower[4..]);
        let answer = Answer {
            entities: vec![
                " VPN ".into(),
                "vpn".into(),
                "Deploys".into(),
                // Not in the title or the body.
                "Bastion host".into(),
                "".into(),
                "---".into(),
                "the\nVPN".into(),
                format!("VPN {}", "deploy ".repeat(12)),
            ],
            links: vec![
                link(&lower, "same_topic", Some(0.9)),
                link(B, "elaborates", None),
                // Itself, no memory, no candidate, no relation, no score.
                link(A, "same_topic", None),
                link("mem_x", "same_topic", None),
                link("tag:vpn", "same_topic", None),
                link(B, "Same Topic", None),
                link(B, "caused_by", Some(1.5)),
                link(B, "caused_by", Some(f64::NAN)),
            ],
        };
        let reading = clean(&pending(), answer);
        assert_eq!(reading.entities, ["VPN", "Deploys"]);
        assert_eq!(
            reading.links,
            [
                link(&lower, "same_topic", Some(0.9)),
                link(B, "elaborates", None)
            ]
        );
        assert_eq!((reading.dropped_entities, reading.dropped_links), (5, 6));
        assert_eq!(clean(&pending(), Answer::default()), Reading::default());
    }

    #[test]
    fn a_reading_holds_as_many_items_as_the_store_takes() {
        let words: Vec<String> = (0..MAX_ENTITIES + 3).map(|i| format!("word{i}")).collect();
        let memory = Pending {
            body: words.join(" "),
            candidates: (0..MAX_LINKS + 2)
                .map(|i| PendingCandidate {
                    id: format!("mem_01JD0Q7ZQ5Y8W1N3K4M5P6R7{:02}", i + 10),
                    title: "A candidate".into(),
                })
                .collect(),
            ..pending()
        };
        let answer = Answer {
            links: memory
                .candidates
                .iter()
                .map(|c| link(&c.id, "same_topic", None))
                .collect(),
            entities: words,
        };
        let reading = clean(&memory, answer);
        assert_eq!(
            (reading.entities.len(), reading.dropped_entities),
            (MAX_ENTITIES, 3)
        );
        assert_eq!((reading.links.len(), reading.dropped_links), (MAX_LINKS, 2));
    }

    const LONG: Duration = Duration::from_secs(30);

    #[test]
    fn a_command_reads_the_prompt_and_prints_its_answer() {
        let run = |command: &str, input: &str| run_command(command, input.to_owned(), LONG);
        assert_eq!(run("tr a-z A-Z", "a memory\n").unwrap(), "A MEMORY\n");
        // One that reads nothing, with an input larger than a pipe holds.
        let large = "x".repeat(1 << 20);
        assert_eq!(run("echo done", &large).unwrap(), "done\n");
        let (code, failed) = run("echo 'no model here' >&2; exit 3", "").unwrap_err();
        assert_eq!(code, "extract_command_failed");
        assert!(failed.contains("exit status: 3"), "{failed}");
        assert!(failed.ends_with(": no model here"), "{failed}");
        assert!(run("exit 1", "").unwrap_err().1.ends_with(')'));
    }

    #[test]
    fn a_command_that_runs_past_the_timeout_is_killed() {
        let short = Duration::from_millis(200);
        // Alone, then with a process of its own that keeps the pipes open.
        for command in ["sleep 20", "sleep 20; echo late", "sleep 20 & wait"] {
            let started = Instant::now();
            let (code, why) = run_command(command, String::new(), short).unwrap_err();
            assert_eq!(code, "extract_command_timeout", "{command}");
            assert!(why.contains("--timeout"), "{why}");
            assert!(started.elapsed() < Duration::from_secs(5), "{command}");
        }
        // One that ends but leaves a process holding its output.
        let started = Instant::now();
        let (code, _) = run_command("sleep 20 & echo early", String::new(), short).unwrap_err();
        assert_eq!(code, "extract_command_timeout");
        assert!(started.elapsed() < Duration::from_secs(5));
    }
}
