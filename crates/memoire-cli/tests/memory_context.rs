//! Exercise the hook across independent CLI processes with disposable homes.
mod support;
use serde_json::{Value, json};
use support::{
    Memoire, Run,
    fake::{Fake, MEMBER_KEY},
};

fn hook(cli: &Memoire, provider: &str, payload: Value) -> Run {
    let run = cli
        .run(
            &["memory", "context", "--provider", provider],
            &payload.to_string(),
        )
        .ok();
    assert!(run.stderr.is_empty(), "{}", run.stderr);
    run
}

fn start(session: &str) -> Value {
    json!({"hook_event_name":"SessionStart","session_id":session,"source":"startup"})
}

fn prompt(session: &str, text: &str) -> Value {
    json!({"hook_event_name":"UserPromptSubmit","session_id":session,"prompt":text})
}

fn context(run: Run, event: &str) -> String {
    let output = run.json();
    let specific = &output["hookSpecificOutput"];
    assert_eq!(specific["hookEventName"], event);
    let text = specific["additionalContext"].as_str().unwrap();
    assert!(text.chars().count() <= 2000);
    text.to_owned()
}

fn setup() -> (Fake, tempfile::TempDir, Memoire) {
    let fake = Fake::start();
    let repo = tempfile::tempdir().unwrap();
    for args in [
        &["init", "-q"][..],
        &[
            "remote",
            "add",
            "origin",
            "https://example.org/team/project.git",
        ],
    ] {
        assert!(
            std::process::Command::new("git")
                .current_dir(repo.path())
                .args(args)
                .status()
                .unwrap()
                .success()
        );
    }
    let cli = Memoire::new()
        .dir(repo.path())
        .env("MEMOIRE_SERVER", &fake.url)
        .env("MEMOIRE_API_KEY", MEMBER_KEY);
    cli.run(&["memory", "init"], "").ok();
    (fake, repo, cli)
}

#[test]
fn no_login_and_invalid_input_never_block_a_turn() {
    let cli = Memoire::new().env("PATH", "");
    let body = context(hook(&cli, "codex", start("benchmark-v1")), "SessionStart");
    assert!(body.contains("MEMOIRE_AGENT=codex MEMOIRE_SESSION=codex-945a3e6776a685ec"));
    for input in [
        "",
        "not-json",
        "null",
        r#"{"hook_event_name":"SessionStart"}"#,
        r#"{"session_id":"x","hook_event_name":"Stop"}"#,
    ] {
        let run = cli
            .run(&["memory", "context", "--provider", "codex"], input)
            .ok();
        assert!(run.stdout.is_empty() && run.stderr.is_empty());
    }
    assert!(
        hook(&cli.env("MEMOIRE_HOOK_DISABLE", "1"), "codex", start("x"))
            .stdout
            .is_empty()
    );
}

#[test]
fn project_recovery_preserves_dedup_without_losing_new_revisions() {
    let (fake, _repo, cli) = setup();
    let handoff = cli
        .run(
            &[
                "memory",
                "remember",
                "--kind",
                "handoff",
                "--tag",
                "task-rollout",
                "--title",
                "Release checklist",
                "--body",
                "PRIVATE body",
                "--json",
            ],
            "",
        )
        .ok()
        .json();
    let id = handoff["id"].as_str().unwrap();
    let s = "replay";
    let call = |text| hook(&cli, "codex", prompt(s, text)).stdout;
    let first = context(hook(&cli, "codex", start(s)), "SessionStart");
    assert_eq!(first.matches(id).count(), 1);
    assert!(first.contains("task-rollout Release checklist"));
    assert!(!first.contains("PRIVATE"));
    assert!(!call("continue").contains(id));
    cli.run(
        &[
            "memory",
            "revise",
            id,
            "--body",
            "PRIVATE update",
            "--reason",
            "new information",
        ],
        "",
    )
    .ok();
    let changed = call("keep going");
    assert!(changed.contains("rev 2"));
    assert!(!changed.contains("PRIVATE"));
    assert!(!call("resume task-other").contains(id));
    assert!(call("resume task-rollout").contains(id));
    assert!(!call("continue").contains(id));
    let mut compact = start(s);
    compact["source"] = json!("compact");
    assert!(hook(&cli, "codex", compact).stdout.contains(id));
    let requests = fake.requests();
    let logs: Vec<_> = requests
        .iter()
        .filter(|r| r.path.ends_with("/memory/events"))
        .collect();
    assert_eq!(logs.len(), 2);
    assert!(
        logs.iter()
            .all(|r| r.query.as_deref().unwrap().contains("since_seconds=86400"))
    );
    assert!(
        !cli.config
            .path()
            .join("memoire/memory-cursors.json")
            .exists()
    );
}

#[test]
fn scoped_queries_are_filtered_cached_and_independent_per_agent() {
    let (fake, repo, cli) = setup();
    for (scope, title) in [
        ("global", "Global widgets"),
        ("org:team", "Team widgets"),
        ("org:other", "Foreign widgets"),
    ] {
        cli.run(
            &[
                "memory",
                "remember",
                "--scope",
                scope,
                "--title",
                title,
                "--body",
                "PRIVATE details",
            ],
            "",
        )
        .ok();
    }
    let s = "search";
    hook(&cli, "codex", start(s));
    let before = fake.requests().len();
    for text in [
        "ok",
        "hello my password is three words",
        "inspect credentials: secret",
        "the key is abc",
    ] {
        assert!(hook(&cli, "codex", prompt(s, text)).stdout.is_empty());
    }
    assert_eq!(fake.requests().len(), before);
    let mut payload = prompt(
        s,
        "Inspect widgets token is sentinel https://example.com xDfgh43333",
    );
    let text = context(hook(&cli, "codex", payload.clone()), "UserPromptSubmit");
    assert!(text.contains("Global widgets") && text.contains("Team widgets"));
    assert!(!text.contains("Foreign") && !text.contains("PRIVATE"));
    let requests = fake.requests();
    let q = requests.last().unwrap().query.as_deref().unwrap();
    assert!(
        q.contains("query=inspect+widgets")
            && q.contains("org%3Ateam")
            && q.contains("scope=global")
    );
    assert!(!q.contains("sentinel") && !q.contains("example.com") && !q.contains("xdfgh"));
    assert!(hook(&cli, "codex", payload.clone()).stdout.is_empty());
    assert!(
        hook(&cli, "claude", payload.clone())
            .stdout
            .contains("Global widgets")
    );
    payload["agent_id"] = json!("worker");
    assert!(
        hook(&cli, "codex", payload)
            .stdout
            .contains("Global widgets")
    );
    assert!(
        hook(&cli, "codex", prompt(s, "resume"))
            .stdout
            .contains("MEMOIRE_SESSION")
    );
    assert!(
        hook(&cli, "codex", prompt(s, "inspect widgets"))
            .stdout
            .contains("Global widgets")
    );
    let before = fake.requests().len();
    let cli = cli.env("AGENT_MEMORY_DIR", repo.path().to_str().unwrap());
    assert!(
        !hook(&cli, "codex", prompt("private", "inspect widgets"))
            .stdout
            .contains("Global widgets")
    );
    hook(&cli, "codex", start("private"));
    assert_eq!(fake.requests().len(), before);
}

#[test]
fn live_benchmark_matches_a_session_run_through_the_real_hook() {
    let (fake, _repo, cli) = setup();
    cli.run(
        &[
            "memory",
            "remember",
            "--kind",
            "handoff",
            "--tag",
            "task-rollout",
            "--title",
            "Inspect workspace rollout",
        ],
        "",
    )
    .ok();
    cli.run(
        &[
            "memory",
            "remember",
            "--title",
            "Inspect git workspace changes",
            "--body",
            "PRIVATE",
        ],
        "",
    )
    .ok();
    let events = [
        None,
        Some("Inspect git workspace changes"),
        Some("Inspect git workspace changes"),
        Some("Plan council review"),
        Some("Plan council review"),
        Some("continue"),
        Some("Debug shell timeout"),
        Some("Debug shell timeout"),
        Some("ok"),
        Some("keep going"),
        None,
        Some("Inspect git workspace changes"),
        Some("Inspect git workspace changes"),
        Some("Inspect private memory storage"),
        Some("Plan council review"),
        Some("continue"),
        Some("continue"),
        Some("resume task-rollout"),
        Some("Debug shell timeout"),
        Some("Debug shell timeout"),
        Some("Inspect private memory storage"),
        Some("ok"),
    ];
    for provider in ["codex", "claude"] {
        let start_index = fake.requests().len();
        let stats = cli
            .run(
                &[
                    "memory",
                    "benchmark",
                    "--live",
                    "--provider",
                    provider,
                    "--json",
                ],
                "",
            )
            .ok()
            .json();
        let split = fake.requests().len();
        let rows = stats["events"].as_array().unwrap();
        assert_eq!(rows.len(), events.len());
        let session = "benchmark-v1";
        for (row, event) in rows.iter().zip(events) {
            let payload = event.map_or_else(|| start(session), |text| prompt(session, text));
            let out = hook(&cli, provider, payload.clone());
            let text = if out.stdout.is_empty() {
                String::new()
            } else {
                context(out, payload["hook_event_name"].as_str().unwrap())
            };
            assert_eq!(
                row["added"],
                text.chars().count(),
                "{provider} {}",
                row["event"]
            );
        }
        let requests = fake.requests();
        // Only the benchmark takes a snapshot before playing the actual events.
        let paths = |range: std::ops::Range<usize>| {
            requests[range]
                .iter()
                .filter(|r| !r.path.ends_with("/billing/context"))
                .map(|r| (&r.path, &r.query))
                .collect::<Vec<_>>()
        };
        assert_eq!(paths(start_index + 1..split), paths(split..requests.len()));
    }
}

#[test]
fn claude_exports_a_stable_identity_and_persists_only_fingerprints() {
    let (_fake, repo, cli) = setup();
    cli.run(
        &[
            "memory",
            "remember",
            "--title",
            "Cobalt puzzle",
            "--body",
            "PRIVATE",
        ],
        "",
    )
    .ok();
    let transcript = repo.path().join("test.jsonl");
    let exports = repo.path().join("env");
    std::fs::write(
        &transcript,
        "bad row\n{\"message\":{\"model\":\"claude-test\",\"text\":\"PRIVATE\"}}\n",
    )
    .unwrap();
    let cli = cli.env("CLAUDE_ENV_FILE", exports.to_str().unwrap());
    let mut payload = start("session-secret");
    payload["transcript_path"] = json!(transcript);
    payload["model"] = json!("bad'; echo unsafe");
    let text = context(hook(&cli, "claude", payload), "SessionStart");
    assert!(text.contains("MEMOIRE_AGENT=claude-test"));
    let shell = std::fs::read_to_string(exports).unwrap();
    assert!(
        shell.starts_with("export MEMOIRE_AGENT='claude-test'\nexport MEMOIRE_SESSION='claude-")
    );
    assert_eq!(shell.lines().count(), 2);
    let response = hook(
        &cli,
        "claude",
        prompt("session-secret", "Inspect cobalt puzzle"),
    );
    assert!(response.stdout.contains("Cobalt puzzle"));
    assert!(
        hook(&cli, "claude", prompt("session-secret", "continue"))
            .stdout
            .contains("claude-test")
    );
    let dir = cli.config.path().join(".local/state/memoire-hooks/native");
    let file = std::fs::read_dir(&dir)
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path();
    let saved = std::fs::read_to_string(&file).unwrap();
    for secret in [
        "Cobalt",
        "puzzle",
        "Inspect",
        "PRIVATE",
        "session-secret",
        "example.org",
        "mem_",
    ] {
        assert!(!saved.contains(secret));
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        for path in [&file, &dir] {
            assert_eq!(path.metadata().unwrap().permissions().mode() & 0o077, 0);
        }
    }
    std::fs::write(&file, "broken cache").unwrap();
    assert!(
        hook(
            &cli,
            "claude",
            prompt("session-secret", "Inspect cobalt puzzle")
        )
        .stdout
        .contains("Cobalt puzzle")
    );
}

#[test]
fn no_origin_only_queries_global_and_read_errors_are_quiet() {
    let (fake, _repo, cli) = setup();
    let plain = tempfile::tempdir().unwrap();
    cli.run(
        &[
            "memory",
            "remember",
            "--scope",
            "global",
            "--title",
            "global widgets",
        ],
        "",
    )
    .ok();
    let cli = cli.dir(plain.path());
    let before = fake.requests().len();
    hook(&cli, "codex", start("one"));
    hook(&cli, "codex", prompt("one", "continue"));
    assert!(
        fake.requests()[before..]
            .iter()
            .all(|r| r.path.ends_with("/billing/context"))
    );
    let before = fake.requests().len();
    fake.fail_next(500, "internal_error", "permanent", None);
    assert!(
        hook(&cli, "codex", prompt("one", "inspect widgets"))
            .stdout
            .is_empty()
    );
    assert_eq!(fake.requests().len(), before + 1);
    let text = hook(&cli, "codex", prompt("one", "inspect widgets")).stdout;
    assert!(text.contains("global widgets"));
    let requests = fake.requests();
    let query = requests.last().unwrap().query.as_deref().unwrap();
    assert!(
        query.contains("scope=global") && !query.contains("project") && !query.contains("org%3A")
    );
}

#[test]
fn shipped_hooks_run_directly_with_no_scripts() {
    for (provider, config) in [
        ("codex", include_str!("../../../hooks/codex.json")),
        ("claude", include_str!("../../../hooks/claude.json")),
    ] {
        let config: Value = serde_json::from_str(config).unwrap();
        for event in ["SessionStart", "UserPromptSubmit"] {
            let handler = &config["hooks"][event][0]["hooks"][0];
            assert_eq!(handler["type"], "command");
            assert_eq!(handler["timeout"], 10);
            let cmd = handler["command"].as_str().unwrap();
            assert_eq!(cmd, format!("memoire memory context --provider {provider}"));
            let args = cmd.split_whitespace().skip(1).collect::<Vec<_>>();
            let input = json!({"hook_event_name":event,"session_id":"fixture","prompt":"resume"});
            let response = Memoire::new()
                .env("PATH", "")
                .run(&args, &input.to_string())
                .ok();
            assert!(context(response, event).contains("MEMOIRE_SESSION"));
        }
    }
}

#[test]
fn expired_state_is_pruned_without_deleting_unrelated_files() {
    use std::{
        fs,
        time::{Duration, SystemTime},
    };
    let cli = Memoire::new();
    let dir = cli.config.path().join(".local/state/memoire-hooks/native");
    hook(&cli, "codex", start("old"));
    let old = fs::read_dir(&dir).unwrap().next().unwrap().unwrap().path();
    let neighbor = dir.join("unrelated.json");
    fs::write(&neighbor, "{}").unwrap();
    for file in [&old, &neighbor] {
        let handle = fs::OpenOptions::new().write(true).open(file).unwrap();
        handle
            .set_modified(SystemTime::now() - Duration::from_secs(8 * 86400))
            .unwrap();
    }
    hook(&cli, "codex", start("new"));
    assert!(!old.exists());
    assert!(neighbor.exists());
}

#[test]
fn a_stalled_gateway_cannot_use_the_normal_cli_timeout() {
    use std::{
        net::TcpListener,
        time::{Duration, Instant},
    };
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let dir = tempfile::tempdir().unwrap();
    let cli = Memoire::new()
        .dir(dir.path())
        .env(
            "MEMOIRE_SERVER",
            &format!("http://{}", listener.local_addr().unwrap()),
        )
        .env("MEMOIRE_API_KEY", MEMBER_KEY);
    let began = Instant::now();
    let response = hook(&cli, "codex", prompt("first", "inspect widgets"));
    assert!(response.stdout.contains("MEMOIRE_SESSION"));
    assert!(began.elapsed() < Duration::from_secs(9));
    listener.set_nonblocking(true).unwrap();
    assert!(listener.accept().is_ok());
}

#[test]
fn inherited_writer_settings_cannot_block_a_hook_or_change_its_identity() {
    let (fake, _repo, cli) = setup();
    cli.run(
        &[
            "memory",
            "remember",
            "--kind",
            "handoff",
            "--title",
            "Real handoff",
        ],
        "",
    )
    .ok();
    let cli = cli
        .env("MEMOIRE_AGENT", &"a".repeat(90))
        .env("MEMOIRE_SESSION", &"b".repeat(180));
    let text = context(hook(&cli, "codex", start("benchmark-v1")), "SessionStart");
    assert!(text.contains("Real handoff"));
    assert!(text.contains("MEMOIRE_SESSION=codex-945a3e6776a685ec"));
    // Other verbs still validate the same settings.
    assert_eq!(cli.run(&["memory", "recall"], "").code, 2);
    let count = fake.requests().len();
    let cli = cli.env("MEMOIRE_MEMORY_DB", "invalid_db");
    let text = context(hook(&cli, "codex", start("other")), "SessionStart");
    assert!(text.contains("MEMOIRE_SESSION="));
    assert!(!text.contains("invalid_db"));
    assert_eq!(fake.requests().len(), count);
    assert!(
        hook(&cli.env("MEMOIRE_HOOK_DISABLE", "1"), "codex", start("one"))
            .stdout
            .is_empty()
    );
}

#[test]
fn bad_store_selection_never_falls_back_to_the_default_database() {
    let (fake, _repo, cli) = setup();
    let before = fake.requests().len();
    let cli = cli.env("MEMOIRE_MEMORY_DB", "invalid_db");
    assert_eq!(cli.run(&["memory", "recall"], "").code, 2);
    assert!(
        hook(&cli, "claude", start("test"))
            .stdout
            .contains("MEMOIRE_SESSION=")
    );
    assert_eq!(fake.requests().len(), before);
    cli.run(&["memory", "recall", "--db", "memory"], "").ok();
    assert!(fake.requests().len() > before);
}

#[test]
fn free_and_pro_hooks_do_not_retrieve_memory() {
    let (fake, repo, cli) = setup();
    let exports = repo.path().join("env");
    let cli = cli.env("CLAUDE_ENV_FILE", exports.to_str().unwrap());
    for provider in ["codex", "claude"] {
        let n = fake.requests().len();
        fake.answer_once(
            "GET",
            "/v1/memoire/billing/context",
            200,
            json!({"context":false}),
        );
        let run = hook(&cli, provider, start("free"));
        assert!(run.stdout.contains("MEMOIRE_SESSION"), "{}", run.stdout);
        if provider == "claude" {
            assert!(
                std::fs::read_to_string(&exports)
                    .unwrap()
                    .contains("MEMOIRE_SESSION")
            );
        }
        let requests = fake.requests();
        assert_eq!(requests[n..].len(), 1);
        assert_eq!(requests[n].path, "/v1/memoire/billing/context");
    }
}
