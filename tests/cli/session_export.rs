//! Integration tests: `eg session` journal export.

use super::common::*;

fn seed_journal(repo: &std::path::Path) {
    let root = repo.canonicalize().unwrap();
    let root = root.to_string_lossy();
    let line = |ts: u64, tool: &str, agent: &str, shown: u64| {
        format!(
            "{{\"ts\":{ts},\"tool\":\"{tool}\",\"agent\":\"{agent}\",\"surface\":\"mcp\",\
             \"outcome\":\"ok\",\"exit_code\":0,\"result_count\":{shown},\"shown\":{shown},\
             \"total\":{shown},\"latency_us\":1000,\"repo\":\"{root}\"}}\n"
        )
    };
    let log = [
        line(100, "callers", "claude-code", 2),
        line(200, "search", "claude-code", 3),
        line(300, "search", "codex", 4),
    ]
    .concat();
    write(repo, ".engram/usage.log", &log);
}

fn session_json(repo: &std::path::Path, args: &[&str]) -> serde_json::Value {
    let out = eg(repo).arg("session").args(args).output().unwrap();
    assert_eq!(out.status.code(), Some(0), "{:?}", out);
    serde_json::from_slice(&out.stdout).unwrap()
}

#[test]
fn session_json_counts_scope_and_prices_with_shared_table() {
    let repo = temp_repo("session-export");
    seed_journal(&repo);

    let all = session_json(&repo, &["--json"]);
    assert_eq!(all["schema"], "engram.session/2");
    assert_eq!(all["calls"], 3);
    assert!(
        all.get("anomalies").is_none(),
        "anomalies removed from session JSON"
    );

    let since = session_json(&repo, &["--json", "--since", "200"]);
    assert_eq!(since["calls"], 2, "--since must drop the earlier line");

    let agent = session_json(&repo, &["--json", "--agent", "claude-code"]);
    assert_eq!(agent["calls"], 2, "--agent must drop other agents");

    let both = session_json(
        &repo,
        &["--json", "--since", "200", "--agent", "claude-code"],
    );
    assert_eq!(both["calls"], 1);
    // search shown=3: 3 * 300 + 1 * 100 from the shared coefficient table.
    assert_eq!(both["saved_tokens"], 1000);
    assert_eq!(both["tools"][0]["tool"], "search");
    assert_eq!(both["tools"][0]["items"], 3, "items sums shown of ok calls");
}

#[test]
fn session_json_empty_journal_is_valid_zero_state() {
    let repo = temp_repo("session-export-empty");
    let doc = session_json(&repo, &["--json"]);
    assert_eq!(doc["calls"], 0);
    assert!(doc["p95_ms"].is_null());
    assert_eq!(doc["tools"].as_array().unwrap().len(), 0);
}

#[test]
fn session_text_mode_is_one_line() {
    let repo = temp_repo("session-export-text");
    seed_journal(&repo);
    let out = eg(&repo).arg("session").output().unwrap();
    let text = String::from_utf8(out.stdout).unwrap();
    assert_eq!(text.lines().count(), 1, "{text}");
    assert!(text.starts_with("eg session: 3 calls"), "{text}");
}

#[test]
fn session_json_timeline_funnel_and_previous_window() {
    let repo = temp_repo("session-export-timeline");
    seed_journal(&repo);

    let doc = session_json(&repo, &["--json", "--agent", "claude-code"]);
    let timeline = doc["timeline"].as_array().unwrap();
    assert_eq!(timeline.len(), 24);
    let sum: u64 = timeline.iter().map(|b| b["calls"].as_u64().unwrap()).sum();
    assert_eq!(sum, 2, "timeline buckets must add up to the total");
    assert_eq!(doc["funnel"]["ok"], 2);
    assert!(
        doc["previous"].is_null(),
        "no previous window without --compare"
    );

    // since=150 and now far later: previous covers [150 - span, 150), which
    // holds the ts=100 line.
    let cmp = session_json(&repo, &["--json", "--since", "150", "--compare"]);
    assert_eq!(cmp["calls"], 2);
    assert_eq!(cmp["previous"]["calls"], 1);
}

#[test]
fn session_compare_requires_since() {
    let repo = temp_repo("session-export-compare");
    let out = eg(&repo).args(["session", "--compare"]).output().unwrap();
    assert_eq!(out.status.code(), Some(2));
}

fn journal_line(repo: &str, name: &str, ts: u64, version: &str) -> String {
    format!(
        "{{\"ts\":{ts},\"tool\":\"search\",\"agent\":\"local-agent-mode-engram\",\
         \"surface\":\"mcp\",\"outcome\":\"ok\",\"exit_code\":0,\"result_count\":1,\"shown\":1,\
         \"total\":1,\"latency_us\":1000,\"repo\":\"{repo}\",\"repo_name\":\"{name}\",\
         \"engram_version\":\"{version}\"}}\n"
    )
}

#[test]
fn session_json_reports_calls_logged_elsewhere_and_outdated_servers() {
    let repo = stable_repo("session-diag-here");
    let global = temp_repo("session-diag-global");
    let other = stable_repo("session-diag-other");
    let here = repo.canonicalize().unwrap();
    let there = other.canonicalize().unwrap();
    // One call routed to another repo, two older-server calls here.
    let other_line = journal_line(&there.to_string_lossy(), "other-repo", 500, "1.4.1");
    write(&global, "usage.log", &other_line);
    let here_lines = [
        journal_line(&here.to_string_lossy(), "here", 600, "0.0.1"),
        journal_line(&here.to_string_lossy(), "here", 700, "0.0.1"),
    ]
    .concat();
    write(&repo, ".engram/usage.log", &here_lines);

    let out = eg(&repo)
        .env("ENGRAM_GLOBAL_DIR", &*global)
        .args([
            "session",
            "--json",
            "--since",
            "400",
            "--agent",
            "claude-code",
        ])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(0), "{out:?}");
    let doc: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(doc["calls"], 2);
    assert_eq!(doc["elsewhere"]["calls"], 1);
    assert_eq!(doc["elsewhere"]["repos"][0]["name"], "other-repo");
    assert_eq!(doc["outdated_servers"], 2);

    // The window excludes the other-repo call: no diagnostic then.
    let out = eg(&repo)
        .env("ENGRAM_GLOBAL_DIR", &*global)
        .args([
            "session",
            "--json",
            "--since",
            "550",
            "--agent",
            "claude-code",
        ])
        .output()
        .unwrap();
    let doc: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(doc["elsewhere"]["calls"], 0);
}

#[test]
fn session_json_recent_lists_newest_calls_in_scope() {
    let repo = temp_repo("session-export-recent");
    seed_journal(&repo);

    let doc = session_json(&repo, &["--json", "--agent", "claude-code"]);
    let recent = doc["recent"].as_array().unwrap();
    assert_eq!(recent.len(), 2, "codex call is out of scope");
    assert_eq!(recent[0]["tool"], "search");
    assert_eq!(recent[0]["t"], 200);
    assert_eq!(recent[0]["items"], 3);
    assert_eq!(recent[0]["saved_tokens"], 1000);
    assert_eq!(recent[0]["outcome"], "ok");
    assert_eq!(recent[1]["tool"], "callers");

    let since = session_json(&repo, &["--json", "--since", "250"]);
    assert_eq!(since["recent"].as_array().unwrap().len(), 1);
}

#[test]
fn session_json_ignores_cli_and_stale_history_for_outdated_servers() {
    let repo = stable_repo("session-diag-filter");
    let here = repo.canonicalize().unwrap();
    let old_cli = format!(
        "{{\"ts\":600,\"tool\":\"search\",\"agent\":\"opencode\",\"surface\":\"cli\",\
         \"outcome\":\"ok\",\"exit_code\":0,\"result_count\":1,\"shown\":1,\"total\":1,\
         \"latency_us\":1000,\"repo\":\"{}\",\"repo_name\":\"here\",\"engram_version\":\"0.0.1\"}}\n",
        here.to_string_lossy()
    );
    let old_mcp = journal_line(&here.to_string_lossy(), "here", 600, "0.0.1");
    write(&repo, ".engram/usage.log", &format!("{old_cli}{old_mcp}"));

    // Without --since, ts=600 is older than 24h and CLI calls are excluded.
    let doc = session_json(&repo, &["--json"]);
    assert_eq!(doc["outdated_servers"], 0);

    // With --since 400, only the MCP call counts (1, not 2).
    let doc = session_json(&repo, &["--json", "--since", "400"]);
    assert_eq!(doc["outdated_servers"], 1);
}

#[test]
fn session_json_reports_memory_notes_and_kind_mix() {
    let repo = temp_repo("session-export-memory");
    let w1 = eg(&repo)
        .args([
            "mem", "write", "k-dec", "--kind", "decision", "--body", "use csr",
        ])
        .output()
        .unwrap();
    assert_eq!(w1.status.code(), Some(0), "{:?}", w1);
    let w2 = eg(&repo)
        .args([
            "mem",
            "write",
            "k-got",
            "--kind",
            "gotcha",
            "--body",
            "watch lock",
        ])
        .output()
        .unwrap();
    assert_eq!(w2.status.code(), Some(0), "{:?}", w2);

    let doc = session_json(&repo, &["--json"]);
    let mem = &doc["engine"]["memory"];
    assert_eq!(mem["exists"], true);
    assert_eq!(mem["notes"], 2);
    assert_eq!(mem["kind_mix"]["decision"], 1);
    assert_eq!(mem["kind_mix"]["gotcha"], 1);
}
