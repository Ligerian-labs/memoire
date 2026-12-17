//! Exercise the installed command with no hook, transcript or real credentials.
mod support;

use support::{
    Memoire,
    fake::{Fake, MEMBER_KEY},
};

#[test]
fn offline_replay_tracks_each_window_and_the_silent_loss() {
    let cli = Memoire::new()
        .env("PATH", "")
        .env("MEMOIRE_HOOK_DISABLE", "1");
    let run = || cli.run(&["memory", "benchmark", "--json"], "").ok();
    let first = run();
    assert_eq!(first.stdout, run().stdout);
    assert!(!cli.config.path().join("memoire").exists());
    for secret in ["mem_", "PRIVATE", "example.org", "Rollout"] {
        assert!(!first.stdout.contains(secret));
    }
    let report = first.json();
    assert_eq!(report["provider"], "codex");
    assert_eq!(report["source"], "fixture");
    assert_eq!(report["unit"], "characters");
    let rows = report["events"].as_array().unwrap();
    assert_eq!(rows.len(), 22);
    let (mut total, mut retained, mut peak) = (0, 0, 0);
    for row in rows {
        if matches!(
            row["event"].as_str().unwrap(),
            "start" | "compact" | "silent"
        ) {
            retained = 0;
        }
        let added = row["added"].as_u64().unwrap();
        assert!(added <= 2000);
        total += added;
        retained += added;
        peak = peak.max(retained);
        assert_eq!(row["cumulative"], total);
        assert_eq!(row["retained"], retained);
    }
    assert_eq!(rows[2]["added"], 0);
    assert!(rows[2]["no_dedup"].as_u64().unwrap() > 0);
    assert_eq!(rows[7]["available"], true);
    assert_eq!(rows[10]["available"], true);
    assert_eq!(rows[16]["available"], false);
    assert_eq!(rows[16]["no_dedup_available"], true);
    assert_eq!(rows[17]["available"], true);
    let stats = &report["summary"];
    assert_eq!(stats["hook"], total);
    assert_eq!(stats["peak"], peak);
    assert_eq!(stats["hook"], 6581);
    assert_eq!(stats["no_dedup"], 9023);
    assert_eq!(stats["eager"], 2642);
    assert_eq!(stats["hits"], 13);
    assert_eq!(stats["checks"], 14);
    assert_eq!(stats["no_dedup_hits"], 14);
    assert_eq!(stats["distinct"], 11);
    assert_eq!(stats["shared_distinct"], stats["distinct"]);
}

#[test]
fn token_counts_match_the_reference_hook_for_both_hosts() {
    for (provider, hook, peak, repeated, with_reads) in [
        ("codex", 1633, 692, 2220, 1858),
        ("claude", 1640, 695, 2227, 1865),
    ] {
        let report = Memoire::new()
            .env("PATH", "")
            .run(
                &[
                    "memory",
                    "benchmark",
                    "--provider",
                    provider,
                    "--tokens",
                    "--json",
                ],
                "",
            )
            .ok()
            .json();
        assert_eq!(report["unit"], "o200k_base tokens");
        let stats = &report["summary"];
        assert_eq!(stats["hook"], hook);
        assert_eq!(stats["peak"], peak);
        assert_eq!(stats["no_dedup"], repeated);
        assert_eq!(stats["with_reads"], with_reads);
        assert_eq!(stats["eager"], 456);
    }
}

fn checkout() -> tempfile::TempDir {
    let repo = tempfile::tempdir().unwrap();
    for args in [
        &["init", "-q"][..],
        &[
            "remote",
            "add",
            "origin",
            "https://example.org/group/widget",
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
    repo
}

fn client(fake: &Fake, repo: &std::path::Path) -> Memoire {
    Memoire::new()
        .dir(repo)
        .env("MEMOIRE_SERVER", &fake.url)
        .env("MEMOIRE_API_KEY", MEMBER_KEY)
}

#[test]
fn live_replay_shares_scoped_reads_and_never_uses_an_unseen_cursor() {
    let fake = Fake::start();
    let repo = checkout();
    let client = || client(&fake, repo.path());
    let cli = client();
    let args = ["memory", "benchmark", "--live", "--json"];
    for disabled in [
        client().env("MEMOIRE_HOOK_DISABLE", "1"),
        client().env("AGENT_MEMORY_DIR", repo.path().to_str().unwrap()),
    ] {
        assert_eq!(
            disabled.run(&args, "").error()["error"]["code"],
            "benchmark_disabled"
        );
    }
    let without_origin = tempfile::tempdir().unwrap();
    assert_eq!(
        client().dir(without_origin.path()).run(&args, "").error()["error"]["code"],
        "project_required"
    );
    assert!(fake.requests().is_empty());
    cli.run(&["memory", "init"], "").ok();
    assert_eq!(
        cli.run(&args, "").error()["error"]["code"],
        "empty_snapshot"
    );
    cli.run(
        &[
            "memory",
            "remember",
            "--kind",
            "handoff",
            "--title",
            "Rollout marker",
            "--body",
            "PRIVATE",
            "--tag",
            "task-rollout",
        ],
        "",
    )
    .ok();
    let start = fake.requests().len();
    fake.add_key_as(
        "mzk_fake_reader_key",
        "key_fake_reader",
        Some(support::fake::TEAM),
        &["memoire.memory.read"],
    );
    let reader = client().env("MEMOIRE_API_KEY", "mzk_fake_reader_key");
    let result = reader.run(&args, "").ok();
    let report = result.json();
    assert_eq!(report["source"], "live");
    assert_eq!(report["records"], 1);
    assert_eq!(report["summary"]["checks"], 0);
    assert_eq!(report["events"][0]["leads"], 1);
    for secret in ["mem_", "Rollout", "PRIVATE", "example.org", MEMBER_KEY] {
        assert!(!result.stdout.contains(secret));
    }
    let requests = &fake.requests()[start..];
    assert!(requests.iter().all(|r| r.method == "GET"));
    let count = |path| requests.iter().filter(|r| r.path.ends_with(path)).count();
    assert_eq!(count("/memory/graph/query"), 13);
    assert_eq!(count("/memory/events"), 2);
    assert_eq!(requests.len(), 23);
    for r in requests {
        let q = r.query.as_deref().unwrap();
        assert!(q.contains("example.org"));
        if r.path.ends_with("/memory/events") {
            assert!(q.contains("since_seconds=86400"));
            assert!(!q.contains("first_look"));
        }
    }
    assert!(!reader.config.path().join("memoire").exists());
    let sql = client().env("MEMOIRE_MEMORY_SQL", "1").run(&args, "").ok();
    assert_eq!(sql.json(), report);
    fake.fail_next(500, "internal_error", "permanent", None);
    let failed = cli.run(&args, "");
    assert_ne!(failed.code, 0);
    assert!(failed.stdout.is_empty());
}

#[test]
fn live_projection_reports_missing_reads_and_capped_snapshot() {
    use serde_json::json;
    let fake = Fake::start();
    let repo = checkout();
    let cli = client(&fake, repo.path());
    cli.run(&["memory", "init"], "").ok();
    let memory = cli
        .run(
            &[
                "memory",
                "remember",
                "--title",
                "Outside snapshot",
                "--kind",
                "handoff",
                "--json",
            ],
            "",
        )
        .ok()
        .json();
    let mut snapshot = Vec::new();
    for i in 0..100 {
        let mut item = memory.clone();
        item["id"] = json!(format!("mem_{i:026}"));
        item["kind"] = json!("fact");
        snapshot.push(item);
    }
    let capped = || {
        fake.answer_once(
            "GET",
            "/v1/memoire/databases/memory/memory/memories",
            200,
            json!({"memories": snapshot}),
        )
    };
    capped();
    let report = cli
        .run(&["memory", "benchmark", "--live", "--json"], "")
        .ok()
        .json();
    assert_eq!(report["snapshot_capped"], true);
    assert_eq!(report["events"][0]["missing_read"], true);
    assert_eq!(report["events"][0]["read"], 0);
    assert_eq!(report["summary"]["missing_reads"], 2);
    capped();
    let text = cli.run(&["memory", "benchmark", "--live"], "").ok();
    assert!(text.stderr.contains("100 records"));
    assert!(text.stderr.contains("outside the snapshot"));
    assert!(!text.stdout.contains("Outside snapshot"));
    assert!(!text.stderr.contains("Outside snapshot"));
}

#[test]
fn terminal_output_explains_the_tradeoff() {
    let output = Memoire::new().run(&["memory", "benchmark"], "").ok().stdout;
    assert!(output.contains("2442 fewer characters"));
    assert!(output.contains("13/14 vs 14/14"));
    assert!(
        output
            .lines()
            .any(|line| line.contains("silent") && line.contains("miss"))
    );
}
