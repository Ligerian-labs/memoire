//! `graph extract`: has a model read the pending memories.
//!
//! The CLI runs no model. It runs the command it is given once per
//! memory, through `sh -c`, with a prompt on standard input that holds the
//! memory and its candidates, and stores the JSON object the command
//! prints as that memory's annotation. Memory text travels on standard
//! input only, never in an argument, where other processes could read it.
use super::Context;
use crate::error::{Error, Result, exit};
use memoire_memory::graph::extract::Annotate;
use memoire_memory::graph::{ModelLink, Pending};
use memoire_memory::model::parse_memory_id;
use serde::Deserialize;
use serde_json::json;
use std::io::Write as _;
use std::process::{Command, Stdio};

/// What the command reads, with the memory in place of the names in
/// angle brackets.
const PROMPT: &str = r#"You read one memory from a team's shared memory and say what it is about.
Answer with one JSON object and nothing else:
{"entities": ["..."], "links": [{"to": "mem_...", "relation": "...", "score": 0.0}]}
- entities: at most 8 names of the concrete things the memory is about (a component, a tool, a file, a product, a role). Short noun phrases, written as the text writes them. No generic words.
- links: only to candidate memories listed below, and only when the texts make the relation clear. relation is one of depends_on, elaborates, contradicts, same_topic, example_of, caused_by. score is how sure you are, from 0 to 1. An empty list is a good answer.

Memory <id> (<kind>, <scope>)
Title: <title>
Tags: <tags>
Body:
<body>

Candidates:
<candidates>
"#;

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
    let tags = if memory.tags.is_empty() {
        "none".to_owned()
    } else {
        memory.tags.join(", ")
    };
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
        ("<scope>", memory.scope.as_str()),
        ("<title>", memory.title.as_str()),
        ("<tags>", tags.as_str()),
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

/// Runs `command` through `sh -c` with `input` on its standard input;
/// what it printed.
fn run_command(command: &str, input: &str) -> std::result::Result<String, String> {
    let mut child = Command::new("sh")
        .arg("-c")
        .arg(command)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("sh did not start: {e}"))?;
    let mut pipe = child.stdin.take().expect("standard input is piped");
    let output = std::thread::scope(|scope| {
        // Written beside the read of its output, so neither pipe fills. A
        // command that does not read its input closes the pipe: not an
        // error.
        scope.spawn(move || {
            let _ = pipe.write_all(input.as_bytes());
        });
        child.wait_with_output()
    })
    .map_err(|e| format!("the command did not finish: {e}"))?;
    if !output.status.success() {
        let said = String::from_utf8_lossy(&output.stderr);
        let last = said.lines().rev().find(|line| !line.trim().is_empty());
        return Err(match last {
            Some(line) => {
                let line: String = line.trim().chars().take(200).collect();
                format!("the command failed ({}): {line}", output.status)
            }
            None => format!("the command failed ({})", output.status),
        });
    }
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

/// The JSON object in what a model printed: from the first `{` to the
/// last `}`, whatever prose or fence surrounds it.
fn answer(output: &str) -> std::result::Result<Answer, String> {
    let object = output
        .find('{')
        .zip(output.rfind('}'))
        .filter(|(start, end)| start < end)
        .map(|(start, end)| &output[start..=end])
        .ok_or("the command printed no JSON object")?;
    serde_json::from_str(object)
        .map_err(|e| format!("the command's JSON is not an annotation: {e}"))
}

/// An answer's links to the memory's candidates; the others are dropped.
fn to_candidates(memory: &Pending, links: Vec<ModelLink>) -> Vec<ModelLink> {
    links
        .into_iter()
        .filter(|link| {
            parse_memory_id(&link.to).is_ok_and(|id| memory.candidates.iter().any(|c| c.id == id))
        })
        .collect()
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

/// `graph extract`: the model's reading of each pending memory, stored.
/// A memory whose command fails, prints no annotation, or whose
/// annotation the store refuses is reported and the run goes on.
pub fn run(ctx: &Context<'_>, command: &str, scopes: &[String], limit: i64) -> Result<()> {
    let scopes = (!scopes.is_empty()).then_some(scopes);
    let pending = ctx.store.pending(scopes, limit)?;
    let (mut annotated, mut failed) = (0, 0);
    for memory in &pending {
        let failed_with = |code| move |why| Error::local(code, exit::FAILURE, why);
        let read = run_command(command, &prompt(memory))
            .map_err(failed_with("extract_command_failed"))
            .and_then(|output| answer(&output).map_err(failed_with("extract_invalid_answer")));
        let stored = read.and_then(|answer| {
            ctx.store.annotate(
                &ctx.labels,
                Annotate {
                    id: memory.id.clone(),
                    rev: memory.rev,
                    entities: answer.entities,
                    links: to_candidates(memory, answer.links),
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
            tags: vec!["deploy".into(), "vpn".into()],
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
                "\n\nMemory {A} (pitfall, global)\nTitle: Deploys need the VPN\n\
                 Tags: deploy, vpn\nBody:\nConnect first.\nThen deploy <body> <candidates>.\n\n\
                 Candidates:\n- {B}: The VPN drops <id> at night\n"
            )),
            "{text}"
        );
        let bare = Pending {
            tags: Vec::new(),
            candidates: Vec::new(),
            body: String::new(),
            ..pending()
        };
        assert!(
            prompt(&bare).ends_with("Tags: none\nBody:\n\n\nCandidates:\nnone\n"),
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
            assert!(
                answer(none).unwrap_err().contains("no JSON object"),
                "{none}"
            );
        }
        for bad in [
            "{not json}",
            r#"{"entities": "VPN"}"#,
            r#"{"links": [{"to": 1}]}"#,
        ] {
            assert!(
                answer(bad).unwrap_err().contains("not an annotation"),
                "{bad}"
            );
        }
    }

    #[test]
    fn links_to_anything_but_a_candidate_are_dropped() {
        let link = |to: &str| ModelLink {
            to: to.into(),
            relation: "same_topic".into(),
            score: None,
        };
        let kept = to_candidates(
            &pending(),
            vec![
                link(&B.to_lowercase()),
                link(A),
                link("mem_x"),
                link("tag:vpn"),
            ],
        );
        assert_eq!(kept, [link(&B.to_lowercase())]);
    }

    #[test]
    fn a_command_reads_the_prompt_and_prints_its_answer() {
        assert_eq!(
            run_command("tr a-z A-Z", "a memory\n").unwrap(),
            "A MEMORY\n"
        );
        // One that reads nothing, with an input larger than a pipe holds.
        let large = "x".repeat(1 << 20);
        assert_eq!(run_command("echo done", &large).unwrap(), "done\n");
        let failed = run_command("echo 'no model here' >&2; exit 3", "").unwrap_err();
        assert!(failed.contains("exit status: 3"), "{failed}");
        assert!(failed.ends_with(": no model here"), "{failed}");
        assert!(run_command("exit 1", "").unwrap_err().ends_with(')'));
    }
}
