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
use memoire_api::graph::{MAX_ENTITIES, MAX_LINKS, MODEL_RELATIONS};
use memoire_memory::graph::extract::{Annotate, ENTITY_NAME_MAX_CHARS, grounded};
use memoire_memory::graph::{ModelLink, Pending, entity_slug};
use memoire_memory::model::parse_memory_id;
use memoire_memory::secrets;
use serde::Deserialize;
use serde_json::json;
use std::io::Write as _;
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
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
/// How long the end of a pipe is waited for once the command is gone and
/// its group killed: only a process that left the group still holds it.
const LINGER: Duration = Duration::from_millis(500);
/// The `kill` commands tried, in order: the system's own by its path, so
/// that the environment's `PATH` decides nothing, then whatever it has.
const KILLS: [&str; 3] = ["/bin/kill", "/usr/bin/kill", "kill"];
/// Most bytes of an answer: an annotation is a few hundred.
const ANSWER_MAX_BYTES: usize = 1024 * 1024;
/// Most bytes kept of what a command says on standard error, of which the
/// last line is quoted when it fails.
const SAID_MAX_BYTES: usize = 64 * 1024;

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

/// What a pipe of the command has given so far.
#[derive(Default)]
struct Read {
    /// What was read; its end only, of a pipe read with `keep_end`.
    bytes: Vec<u8>,
    /// More came than the reader takes: it stopped reading.
    too_large: bool,
    /// The pipe ended, or the reader stopped.
    ended: bool,
}

/// What `pipe` gives, read on a thread of its own, `limit` bytes at most.
/// Past the limit the reader stops, unless `keep_end`: it then reads on
/// and keeps the last `limit` bytes, so a command that says much is never
/// held up. What it has read is there to take at any moment: nothing
/// waits for the end of a pipe, which a process the command left behind
/// may hold open.
fn drain(
    mut pipe: impl std::io::Read + Send + 'static,
    limit: usize,
    keep_end: bool,
) -> Arc<Mutex<Read>> {
    let read = Arc::new(Mutex::new(Read::default()));
    let shared = Arc::clone(&read);
    std::thread::spawn(move || {
        let mut chunk = [0; 8 * 1024];
        loop {
            let got = match pipe.read(&mut chunk) {
                Ok(0) => break,
                Ok(got) => got,
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                Err(_) => break,
            };
            let mut read = shared.lock().expect("no reader panics");
            read.bytes.extend_from_slice(&chunk[..got]);
            if read.bytes.len() > limit {
                if !keep_end {
                    read.too_large = true;
                    break;
                }
                let over = read.bytes.len() - limit;
                read.bytes.drain(..over);
            }
        }
        shared.lock().expect("no reader panics").ended = true;
    });
    read
}

/// Waits for `read` to end, `wait` at most; whether it did.
fn ended_within(read: &Mutex<Read>, wait: Duration) -> bool {
    let until = Instant::now() + wait;
    loop {
        if read.lock().expect("no reader panics").ended {
            return true;
        }
        if Instant::now() >= until {
            return false;
        }
        std::thread::sleep(POLL);
    }
}

/// What became of the signal sent to a command's process group.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Killed {
    /// A `kill` delivered it.
    Delivered,
    /// A `kill` answered that there is no such process: every process of
    /// the group had ended already.
    Gone,
    /// No `kill` could be run, or each one failed for another reason: a
    /// process of the group may still be running.
    Failed,
}

impl Killed {
    /// What a failure adds when the group may have outlived its command.
    fn left(self) -> &'static str {
        match self {
            Self::Failed => LEFT_RUNNING,
            Self::Delivered | Self::Gone => "",
        }
    }
}

/// What is added to a failure when the processes a command started could
/// not be ended with it.
const LEFT_RUNNING: &str =
    "; no `kill` command could end what it started, so a process may still be running";

/// Kills the process group the command `leader` was started as: the
/// command and every process it started, so the signal reaches a model
/// behind a pipeline or a wrapper script, and nothing else. The group's
/// id is the command's, which the system gives to no other process while
/// one of the group lives; when none lives, the signal finds no group.
///
/// Each of `kills` is tried until one delivers the signal or says the
/// group is gone; one that cannot be run, or fails for another reason
/// with both ways of naming a group (after `--`, and without), is passed
/// over for the next.
fn kill_group(leader: u32, kills: &[&str]) -> Killed {
    if !cfg!(unix) {
        return Killed::Failed;
    }
    let group = format!("-{leader}");
    // `None`: it could not be run, or failed for a reason of its own.
    let signal = |kill: &str, arguments: &[&str]| {
        let output = Command::new(kill)
            .args(arguments)
            // Its words as the C locale has them, to tell why it failed.
            .env("LC_ALL", "C")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .output()
            .ok()?;
        if output.status.success() {
            return Some(Killed::Delivered);
        }
        String::from_utf8_lossy(&output.stderr)
            .to_lowercase()
            .contains("no such process")
            .then_some(Killed::Gone)
    };
    kills
        .iter()
        .find_map(|kill| {
            signal(kill, &["-KILL", "--", &group]).or_else(|| signal(kill, &["-KILL", &group]))
        })
        .unwrap_or(Killed::Failed)
}

/// Ends a command that still runs, with every process it started; when
/// no `kill` ends them, the command alone, which the answer says.
fn end(child: &mut Child, kills: &[&str]) -> Killed {
    let killed = kill_group(child.id(), kills);
    let _ = child.kill();
    let _ = child.wait();
    killed
}

/// What a command that ended well left.
#[derive(Debug, PartialEq, Eq)]
struct Ran {
    /// What it printed.
    printed: String,
    /// Whether a process it started may still be running: no `kill`
    /// could end its group.
    left_running: bool,
}

/// Runs `command` through `sh -c` with `input` on its standard input;
/// what it printed. See [`run_command_with`].
fn run_command(
    command: &str,
    input: String,
    timeout: Duration,
) -> std::result::Result<Ran, Stopped> {
    run_command_with(command, input, timeout, &KILLS)
}

/// [`run_command`], ending processes with the first of `kills` that can
/// be run. A command still running after `timeout`, or that prints more
/// than [`ANSWER_MAX_BYTES`], is ended. However the command ends, every
/// process it started ends with it: none is left to run, and none keeps
/// this waiting on a pipe it holds.
fn run_command_with(
    command: &str,
    input: String,
    timeout: Duration,
    kills: &[&str],
) -> std::result::Result<Ran, Stopped> {
    let failed = |why: String| ("extract_command_failed", why);
    let mut shell = Command::new("sh");
    shell
        .arg("-c")
        .arg(command)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    // A group of its own, so that all of it can be ended at once.
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(&mut shell, 0);
    let mut child = shell
        .spawn()
        .map_err(|e| failed(format!("sh did not start: {e}")))?;
    let mut pipe = child.stdin.take().expect("standard input is piped");
    // Written beside the read of its output, so neither pipe fills. A
    // command that does not read its input closes the pipe: not an error.
    std::thread::spawn(move || {
        let _ = pipe.write_all(input.as_bytes());
    });
    let stdout = child.stdout.take().expect("standard output is piped");
    let stderr = child.stderr.take().expect("standard error is piped");
    let printed = drain(stdout, ANSWER_MAX_BYTES, false);
    let said = drain(stderr, SAID_MAX_BYTES, true);
    let deadline = Instant::now() + timeout;
    let timed_out = |left: &str| {
        (
            "extract_command_timeout",
            format!(
                "the command ran past {} seconds and was killed; raise --timeout if the model needs longer{left}",
                timeout.as_secs()
            ),
        )
    };
    let too_large = |left: &str| {
        (
            "extract_invalid_answer",
            format!(
                "the command printed more than {} KiB, which is no annotation{left}",
                ANSWER_MAX_BYTES / 1024
            ),
        )
    };
    let is_too_large = || printed.lock().expect("no reader panics").too_large;
    let status = loop {
        if is_too_large() {
            return Err(too_large(end(&mut child, kills).left()));
        }
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if Instant::now() < deadline => std::thread::sleep(POLL),
            Ok(None) => return Err(timed_out(end(&mut child, kills).left())),
            Err(e) => {
                let left = end(&mut child, kills).left();
                return Err(failed(format!("the command did not finish: {e}{left}")));
            }
        }
    };
    // The command is gone, and what it started goes with it: its answer
    // is written, and nothing is left to hold its pipes open. A process
    // that left the group may still hold one: it is not waited for past a
    // moment, and what was read by then is the answer.
    let killed = kill_group(child.id(), kills);
    let left = killed.left();
    let take = |read: &Mutex<Read>| {
        ended_within(read, LINGER);
        std::mem::take(&mut read.lock().expect("no reader panics").bytes)
    };
    if !status.success() {
        let said = take(&said);
        let said = String::from_utf8_lossy(&said);
        let last = said.lines().rev().find(|line| !line.trim().is_empty());
        return Err(failed(match last {
            Some(line) => {
                let line: String = line.trim().chars().take(200).collect();
                format!("the command failed ({status}): {line}{left}")
            }
            None => format!("the command failed ({status}){left}"),
        }));
    }
    let answer = take(&printed);
    if is_too_large() {
        return Err(too_large(left));
    }
    Ok(Ran {
        printed: String::from_utf8_lossy(&answer).into_owned(),
        left_running: killed == Killed::Failed,
    })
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
/// letter or a digit, the memory's title or body names it, and nothing
/// the store keeps of it looks like a secret; a link, when it goes to a
/// candidate of the memory, by one of [`MODEL_RELATIONS`], with a score
/// from 0 to 1 or none. A name said twice is said once, and counts as
/// nothing dropped. At most [`MAX_ENTITIES`] and [`MAX_LINKS`] stay.
fn clean(memory: &Pending, answer: Answer) -> Reading {
    let mut reading = Reading::default();
    let mut slugs: Vec<String> = Vec::new();
    for name in &answer.entities {
        let name = name.trim();
        let slug = entity_slug(name).filter(|slug| {
            name.chars().count() <= ENTITY_NAME_MAX_CHARS
                && !name.chars().any(char::is_control)
                && grounded(name, &memory.title, &memory.body)
                // As the store keeps it: the name, its lowercase, its slug.
                && [name, name.to_lowercase().as_str(), slug.as_str()]
                    .into_iter()
                    .all(|kept| secrets::scan(kept).is_none())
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
            && MODEL_RELATIONS.contains(&link.relation.as_str())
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

/// Says on standard error that what a command started could not be ended
/// with it, though the command itself ended well; `recorded`, whether its
/// answer was stored.
fn note_left_running(ctx: &Context<'_>, id: &str, recorded: bool) {
    eprintln!("{}", left_running_note(ctx.out.json, id, recorded));
}

/// The line [`note_left_running`] prints: an object with `json`, as the
/// note of what was dropped is.
fn left_running_note(json: bool, id: &str, recorded: bool) -> String {
    if json {
        return json!({"note": {"code": "extract_cleanup_failed", "memory_id": id}}).to_string();
    }
    let recorded = if recorded { "recorded, but " } else { "" };
    format!(
        "memoire: {id}: {recorded}no `kill` command could end what the command started; a process may still be running"
    )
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
        let ran = run_command(&args.exec, prompt(memory), timeout);
        // A failure of the command says so itself.
        let left_running = ran.as_ref().is_ok_and(|ran| ran.left_running);
        let read = ran
            .and_then(|ran| answer(&ran.printed))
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
        // Said before anything can end the run: a process that may
        // still be running is worth knowing whatever came of its answer.
        if left_running {
            note_left_running(ctx, &memory.id, stored.is_ok());
        }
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
        // Put together here, so this file holds nothing like a credential.
        let secret = format!("{}{}", ["mz", "k_"].concat(), "q7Rx".repeat(6));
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
                // In the body, and the secret guard's to refuse.
                secret.clone(),
            ],
            links: vec![
                link(&lower, "same_topic", Some(0.9)),
                link(B, "elaborates", None),
                // Itself, no memory, no candidate, no relation a model
                // may give, no score.
                link(A, "same_topic", None),
                link("mem_x", "same_topic", None),
                link("tag:vpn", "same_topic", None),
                link(B, "Same Topic", None),
                link(B, "refines", None),
                link(B, "caused_by", Some(1.5)),
                link(B, "caused_by", Some(f64::NAN)),
            ],
        };
        let memory = Pending {
            body: format!("Connect with {secret} first."),
            ..pending()
        };
        assert!(grounded(&secret, &memory.title, &memory.body));
        let reading = clean(&memory, answer);
        assert_eq!(reading.entities, ["VPN", "Deploys"]);
        assert_eq!(
            reading.links,
            [
                link(&lower, "same_topic", Some(0.9)),
                link(B, "elaborates", None)
            ]
        );
        assert_eq!((reading.dropped_entities, reading.dropped_links), (6, 7));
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

    /// What a command that printed `printed` and left nothing running
    /// gives.
    fn ran(printed: &str) -> Ran {
        Ran {
            printed: printed.to_owned(),
            left_running: false,
        }
    }

    #[test]
    fn a_command_reads_the_prompt_and_prints_its_answer() {
        let run = |command: &str, input: &str| run_command(command, input.to_owned(), LONG);
        assert_eq!(run("tr a-z A-Z", "a memory\n").unwrap(), ran("A MEMORY\n"));
        // One that reads nothing, with an input larger than a pipe holds.
        let large = "x".repeat(1 << 20);
        assert_eq!(run("echo done", &large).unwrap(), ran("done\n"));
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
        // One that answers and ends, leaving a process that holds its
        // output: the answer is not kept waiting for it.
        let started = Instant::now();
        assert_eq!(
            run_command("sleep 20 & echo early", String::new(), LONG).unwrap(),
            ran("early\n")
        );
        assert!(started.elapsed() < Duration::from_secs(5));
    }

    #[cfg(unix)]
    #[test]
    fn what_a_command_started_ends_with_it() {
        let dir = tempfile::tempdir().unwrap();
        let short = Duration::from_millis(300);
        // A process of the command's that would write a file one second
        // on: behind a pipeline while the command still runs, then left
        // behind by a command that answered and ended, holding its
        // output, then holding only what it says.
        let cases = [
            ("(sleep 1; touch 'MARKER') | cat & sleep 20", None),
            ("(sleep 1; touch 'MARKER') & echo '{}'", Some("{}\n")),
            (
                "(sleep 1; touch 'MARKER') >/dev/null & echo '{}'",
                Some("{}\n"),
            ),
            (
                "(sleep 1; touch 'MARKER') >/dev/null 2>&1 & echo '{}'",
                Some("{}\n"),
            ),
            ("(sleep 1; touch 'MARKER') & exit 3", None),
        ];
        let mut markers = Vec::new();
        for (i, (command, answer)) in cases.into_iter().enumerate() {
            let marker = dir.path().join(format!("late-{i}"));
            let command = command.replace("MARKER", &marker.display().to_string());
            let started = Instant::now();
            let got = run_command(&command, String::new(), short);
            // An answer is not held back by what the command left behind.
            assert!(started.elapsed() < Duration::from_millis(900), "{command}");
            assert_eq!(got.ok(), answer.map(ran), "{command}");
            markers.push(marker);
        }
        // A producer left behind, that would print past the bound and go
        // on: whatever of it was read, it is ended.
        let marker = dir.path().join("late-producer");
        let command = format!(
            "(yes | head -c 3000000; sleep 1; touch '{}') & echo '{{}}'",
            marker.display()
        );
        match run_command(&command, String::new(), LONG) {
            Ok(answer) => assert!(answer.printed.contains("{}"), "{answer:?}"),
            Err((code, _)) => assert_eq!(code, "extract_invalid_answer"),
        }
        markers.push(marker);
        std::thread::sleep(Duration::from_millis(1_800));
        for marker in markers {
            assert!(
                !marker.exists(),
                "{}: a process of the command outlived it",
                marker.display()
            );
        }
    }

    /// A `kill` that does nothing but log its arguments, say `says` on
    /// standard error and exit with `code`; its path and its log.
    #[cfg(unix)]
    fn fake_kill(
        dir: &std::path::Path,
        name: &str,
        says: &str,
        code: i32,
    ) -> (String, std::path::PathBuf) {
        use std::os::unix::fs::PermissionsExt as _;
        let (path, log) = (dir.join(name), dir.join(format!("{name}.log")));
        let script = format!(
            "#!/bin/sh\necho \"$@\" >> '{}'\necho '{says}' >&2\nexit {code}\n",
            log.display()
        );
        std::fs::write(&path, script).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        (path.to_str().unwrap().to_owned(), log)
    }

    /// A command in a group of its own, as the runner starts one.
    #[cfg(unix)]
    fn in_its_group(seconds: &str) -> Child {
        let mut command = Command::new("sleep");
        command.arg(seconds);
        std::os::unix::process::CommandExt::process_group(&mut command, 0);
        command.spawn().unwrap()
    }

    #[cfg(unix)]
    #[test]
    fn a_kill_that_fails_gives_way_to_the_next() {
        use std::os::unix::process::ExitStatusExt as _;
        let dir = tempfile::tempdir().unwrap();
        // It starts, and fails for a reason of its own.
        let (refusing, refused) = fake_kill(
            dir.path(),
            "refusing",
            "kill: -1: Operation not permitted",
            1,
        );
        let cannot_run = "/nonexistent/kill";
        let mut child = in_its_group("20");
        let group = child.id();
        // Alone, or after one that cannot be run: nothing ended it.
        assert_eq!(kill_group(group, &[&refusing]), Killed::Failed);
        assert_eq!(kill_group(group, &[cannot_run, &refusing]), Killed::Failed);
        assert_eq!(child.try_wait().unwrap(), None);
        // Both ways of naming the group were tried, each time.
        let asked = std::fs::read_to_string(&refused).unwrap();
        assert_eq!(
            asked.lines().collect::<Vec<_>>(),
            [
                format!("-KILL -- -{group}"),
                format!("-KILL -{group}"),
                format!("-KILL -- -{group}"),
                format!("-KILL -{group}"),
            ]
        );
        // The next one is tried, and delivers the signal.
        assert_eq!(
            kill_group(group, &[cannot_run, &refusing, KILLS[0]]),
            Killed::Delivered
        );
        assert_eq!(child.wait().unwrap().signal(), Some(9));
        assert_eq!(
            std::fs::read_to_string(&refused).unwrap().lines().count(),
            6
        );
        // The system's own, by its path.
        assert!(KILLS[0].starts_with('/') && KILLS[1].starts_with('/'));
    }

    #[cfg(unix)]
    #[test]
    fn a_group_that_is_gone_is_no_failure() {
        let dir = tempfile::tempdir().unwrap();
        // The answer of a `kill` that found no such group, in any case of
        // letters: taken as it is, with no second way and no next one.
        let (gone, asked) = fake_kill(dir.path(), "gone", "kill: -77: No Such process", 1);
        let (next, never) = fake_kill(dir.path(), "next", "kill: usage", 1);
        assert_eq!(kill_group(77, &[&gone, &next]), Killed::Gone);
        assert_eq!(std::fs::read_to_string(&asked).unwrap(), "-KILL -- -77\n");
        assert!(!never.exists());
        // Said by the second way of naming the group only.
        let script = "#!/bin/sh\ncase \"$2\" in --) echo 'kill: illegal option' >&2;; \
                      *) echo 'kill: No such process' >&2;; esac\nexit 1\n";
        std::fs::write(&gone, script).unwrap();
        assert_eq!(kill_group(77, &[&gone, &next]), Killed::Gone);
        assert!(!never.exists());
        // The system's own says so of a group that ended.
        let mut child = in_its_group("0");
        child.wait().unwrap();
        assert_eq!(kill_group(child.id(), &KILLS), Killed::Gone);
        assert_eq!((Killed::Gone.left(), Killed::Delivered.left()), ("", ""));
        assert_eq!(Killed::Failed.left(), LEFT_RUNNING);
    }

    #[cfg(unix)]
    #[test]
    fn a_cleanup_that_failed_is_said_whatever_the_command_did() {
        let none = ["/nonexistent/kill", "/nonexistent/too"];
        let mut child = in_its_group("20");
        assert_eq!(end(&mut child, &none), Killed::Failed);
        // Without a `kill`, the command itself is still ended, and the
        // failure says what may be left.
        let started = Instant::now();
        let (code, why) =
            run_command_with("sleep 20", String::new(), Duration::from_millis(200), &none)
                .unwrap_err();
        assert_eq!(code, "extract_command_timeout");
        assert!(why.ends_with(LEFT_RUNNING), "{why}");
        assert!(started.elapsed() < Duration::from_secs(5));
        let (_, why) = run_command_with("exit 3", String::new(), LONG, &none).unwrap_err();
        assert!(why.ends_with(LEFT_RUNNING), "{why}");
        // A command that answered well gives its answer, and says it too.
        assert_eq!(
            run_command_with("sleep 1 & echo done", String::new(), LONG, &none).unwrap(),
            Ran {
                printed: "done\n".into(),
                left_running: true,
            }
        );
        // With one that can be run after one that cannot, nothing is said.
        let after = ["/nonexistent/kill", KILLS[0]];
        let (_, why) = run_command_with(
            "sleep 20",
            String::new(),
            Duration::from_millis(200),
            &after,
        )
        .unwrap_err();
        assert!(!why.contains("may still be running"), "{why}");
        assert_eq!(
            run_command_with("sleep 20 & echo done", String::new(), LONG, &after).unwrap(),
            ran("done\n")
        );
    }

    #[test]
    fn the_note_of_a_failed_cleanup_names_the_memory() {
        assert_eq!(
            left_running_note(false, A, true),
            format!(
                "memoire: {A}: recorded, but no `kill` command could end what the command \
                 started; a process may still be running"
            )
        );
        assert_eq!(
            left_running_note(false, A, false),
            format!(
                "memoire: {A}: no `kill` command could end what the command started; a process \
                 may still be running"
            )
        );
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(&left_running_note(true, A, true)).unwrap(),
            json!({"note": {"code": "extract_cleanup_failed", "memory_id": A}})
        );
    }

    #[test]
    fn what_a_command_prints_is_read_within_bounds() {
        // An answer no annotation is as long as.
        let (code, why) = run_command("yes | head -c 2097152", String::new(), LONG).unwrap_err();
        assert_eq!(code, "extract_invalid_answer");
        assert!(why.contains("1024 KiB"), "{why}");
        // One that never ends is ended.
        let started = Instant::now();
        let (code, _) = run_command("yes", String::new(), LONG).unwrap_err();
        assert_eq!(code, "extract_invalid_answer");
        assert!(started.elapsed() < Duration::from_secs(10));
        // What it says beside its answer is not held against it, however
        // much; of a failure, the end is kept.
        let chatty = "yes progress | head -c 297000 >&2;";
        assert_eq!(
            run_command(&format!("{chatty} echo '{{}}'"), String::new(), LONG).unwrap(),
            ran("{}\n")
        );
        let (_, failed) = run_command(
            &format!("{chatty} echo 'out of quota' >&2; exit 2"),
            String::new(),
            LONG,
        )
        .unwrap_err();
        assert!(failed.ends_with(": out of quota"), "{failed}");
    }
}
