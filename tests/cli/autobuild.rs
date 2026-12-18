//! Integration tests: opt-in lazy index build (`EG_AUTO_BUILD`).
//!
//! The gate turns missing, skewed, or corrupt index failures into one
//! synchronous build and a single retry. Gate off must stay byte-identical to
//! the pre-change tree, and the size cap must keep the fast exit.

use super::common::*;

/// Read the raw `PRAGMA user_version` value from an index file.
fn user_version(db: &Path) -> String {
    let out = Command::new("sqlite3")
        .args([db.to_string_lossy().as_ref(), "PRAGMA user_version;"])
        .output()
        .unwrap();
    assert!(out.status.success(), "sqlite3 user_version failed: {out:?}");
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}

#[test]
fn missing_index_without_gate_exits_one() {
    // No `EG_AUTO_BUILD`: the missing index is still a hard exit 1 and no index
    // file appears. Journaling may create `.engram/usage.log`, so assert the
    // file, not the directory.
    let repo = temp_repo("autobuild-off");
    let out = eg(&repo).args(["stats"]).output().unwrap();
    assert_eq!(out.status.code(), Some(1), "gate off must exit 1");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.contains("no .engram/index.db under"),
        "stderr: {stderr}"
    );
    assert_eq!(
        stderr.lines().count(),
        1,
        "gate off must keep a single diagnostic line: {stderr}"
    );
    assert!(
        stderr.trim_end().ends_with("run eg build"),
        "the build hint must stay last: {stderr}"
    );
    assert!(
        !repo.join(".engram/index.db").exists(),
        "a query without the gate must not create the index"
    );
}

#[test]
fn agent_env_marker_enables_autobuild_unless_opted_out() {
    let repo = temp_repo("autobuild-agent-marker");
    write(&repo, "app.py", "def agent_fn():\n    return 1\n");

    // With EG_AUTO_BUILD=0, agent marker stays opted out.
    let off = eg(&repo)
        .env("ANTIGRAVITY_AGENT", "1")
        .env("EG_AUTO_BUILD", "0")
        .args(["search", "agent_fn"])
        .output()
        .unwrap();
    assert_eq!(off.status.code(), Some(1), "explicit 0 must disable");
    assert!(!repo.join(".engram/index.db").exists());

    // With EG_AUTO_BUILD unset and ANTIGRAVITY_AGENT=1, query auto-builds.
    let on = eg(&repo)
        .env("ANTIGRAVITY_AGENT", "1")
        .args(["search", "agent_fn"])
        .output()
        .unwrap();
    assert_eq!(on.status.code(), Some(0), "agent env must auto-build");
    assert!(repo.join(".engram/index.db").exists());
}

#[test]
fn gate_builds_once_and_answers_the_query() {
    let repo = temp_repo("autobuild-on");
    write(
        &repo,
        "app.py",
        "def hello():\n    return greet()\n\ndef greet():\n    return 1\n",
    );

    let out = eg(&repo)
        .env("EG_AUTO_BUILD", "1")
        .args(["callers", "greet"])
        .output()
        .unwrap();
    assert_eq!(
        out.status.code(),
        Some(0),
        "gate on must build and answer: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(stdout.contains("app.py:2"), "stdout: {stdout}");
    assert!(
        repo.join(".engram/index.db").exists(),
        "the lazy build must publish .engram/index.db"
    );
}

#[test]
fn cap_skips_a_tree_over_the_limit() {
    // Two indexed files exceed a cap of one: the gate must decline, keep the
    // original exit 1, and leave no index behind.
    let repo = temp_repo("autobuild-cap");
    write(&repo, "a.py", "def a():\n    return 1\n");
    write(&repo, "b.py", "def b():\n    return 2\n");

    let out = eg(&repo)
        .env("EG_AUTO_BUILD", "1")
        .env("EG_AUTO_BUILD_MAX_FILES", "1")
        .args(["stats"])
        .output()
        .unwrap();
    assert_eq!(
        out.status.code(),
        Some(1),
        "cap must keep the exit-1 answer"
    );
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.contains("no .engram/index.db under"),
        "stderr: {stderr}"
    );
    assert!(
        !repo.join(".engram/index.db").exists(),
        "a capped tree must not be built"
    );
}

#[test]
fn schema_skew_rebuilds_only_with_gate() {
    // Gate off: a skewed index stays exit 5 and the stored version stays
    // untouched. Gate on: disposable .engram/index.db is rebuilt once.
    let repo = fixture("autobuild-skew");
    build(&repo);
    let idx = repo.join(".engram/index.db");
    let status = Command::new("sqlite3")
        .args([idx.to_string_lossy().as_ref(), "PRAGMA user_version = 6;"])
        .output()
        .unwrap();
    assert!(status.status.success(), "sqlite3 version demotion failed");

    let out_off = eg(&repo).args(["stats"]).output().unwrap();
    assert_eq!(out_off.status.code(), Some(5), "gate off must stay exit 5");
    let stderr = String::from_utf8_lossy(&out_off.stderr);
    assert!(stderr.contains("schema v6"), "stderr: {stderr}");
    assert_eq!(
        user_version(&idx),
        "6",
        "gate off must not rewrite a skewed index"
    );

    let out_on = eg(&repo)
        .env("EG_AUTO_BUILD", "1")
        .args(["stats"])
        .output()
        .unwrap();
    assert_eq!(
        out_on.status.code(),
        Some(0),
        "gate on must rebuild skewed index: {}",
        String::from_utf8_lossy(&out_on.stderr)
    );
    assert_ne!(user_version(&idx), "6");
}

#[test]
fn corrupt_index_rebuilds_only_with_gate() {
    // Gate off: a corrupt index stays exit 3 and the on-disk bytes survive.
    // Gate on: disposable .engram/index.db is rebuilt atomically.
    let repo = fixture("autobuild-corrupt");
    build(&repo);
    let idx = repo.join(".engram/index.db");
    let garbage = b"this is not a sqlite database at all\n".repeat(4);
    fs::write(&idx, &garbage).unwrap();

    let out_off = eg(&repo).args(["stats"]).output().unwrap();
    assert_eq!(out_off.status.code(), Some(3), "gate off must stay exit 3");
    assert_eq!(
        fs::read(&idx).unwrap(),
        garbage,
        "gate off must not rewrite a corrupt index"
    );

    let out_on = eg(&repo)
        .env("EG_AUTO_BUILD", "1")
        .args(["stats"])
        .output()
        .unwrap();
    assert_eq!(
        out_on.status.code(),
        Some(0),
        "gate on must rebuild corrupt index: {}",
        String::from_utf8_lossy(&out_on.stderr)
    );
    assert_ne!(fs::read(&idx).unwrap(), garbage);
}

#[test]
fn gate_value_true_also_builds() {
    // The gate accepts the word `true` as well as `1`.
    let repo = temp_repo("autobuild-true");
    write(&repo, "app.py", "def only():\n    return 1\n");

    let out = eg(&repo)
        .env("EG_AUTO_BUILD", "true")
        .args(["symbols", "app.py"])
        .output()
        .unwrap();
    assert_eq!(
        out.status.code(),
        Some(0),
        "gate value `true` must build: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(repo.join(".engram/index.db").exists());
}

#[test]
fn held_build_lock_keeps_exit_one() {
    // A build already in progress is exit 4 for `eg build`; the lazy path must
    // swallow it and leave the query at its original exit 1.
    let repo = temp_repo("autobuild-lock");
    write(&repo, "app.py", "def only():\n    return 1\n");
    let _held = engram::db::BuildLock::acquire(&repo).expect("hold the build lock");

    let out = eg(&repo)
        .env("EG_AUTO_BUILD", "1")
        .args(["stats"])
        .output()
        .unwrap();
    assert_eq!(
        out.status.code(),
        Some(1),
        "a held lock must not surface as exit 4: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(!repo.join(".engram/index.db").exists());
}

#[test]
fn one_usage_record_carries_the_retried_query() {
    // The build runs inside the same invocation: one journal line, tagged with
    // the query's tool and its zero exit, not the build's file count.
    let repo = temp_repo("autobuild-journal");
    write(
        &repo,
        "app.py",
        "def hello():\n    return greet()\n\ndef greet():\n    return 1\n",
    );

    let out = eg(&repo)
        .env("EG_AUTO_BUILD", "1")
        .args(["callers", "greet"])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(0));

    let log = fs::read_to_string(repo.join(".engram/usage.log")).unwrap();
    let lines: Vec<&str> = log.lines().filter(|l| !l.trim().is_empty()).collect();
    assert_eq!(lines.len(), 1, "exactly one usage record: {log}");
    assert!(lines[0].contains("\"tool\":\"callers\""), "{}", lines[0]);
    assert!(lines[0].contains("\"exit_code\":0"), "{}", lines[0]);
}

#[test]
fn doctor_reports_without_building() {
    // Diagnostics are excluded from the gate: `eg doctor` on a missing index
    // must not create one, even with the gate on.
    let repo = temp_repo("autobuild-doctor");
    write(&repo, "app.py", "def only():\n    return 1\n");

    let out = eg(&repo)
        .env("EG_AUTO_BUILD", "1")
        .args(["doctor"])
        .output()
        .unwrap();
    assert_eq!(
        out.status.code(),
        Some(1),
        "doctor stays exit 1 without an index"
    );
    assert!(!repo.join(".engram/index.db").exists());
}

#[test]
fn parse_quality_abort_is_swallowed() {
    // A tree the parse gate rejects must not publish an index, and the caller
    // keeps the original exit 1 instead of surfacing the build's exit 7.
    let repo = temp_repo("autobuild-parse-abort");
    write(&repo, "broken.py", "def broken(:\n");

    let out = eg(&repo)
        .env("EG_AUTO_BUILD", "1")
        .args(["stats"])
        .output()
        .unwrap();
    assert_eq!(
        out.status.code(),
        Some(1),
        "a rejected lazy build must keep exit 1: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(
        !repo.join(".engram/index.db").exists(),
        "an aborted build must not publish an index"
    );
}

#[test]
fn engram_agent_env_triggers_autobuild_unless_opted_out() {
    let repo = temp_repo("autobuild-engram-agent");
    write(&repo, "app.py", "def agent_fn():\n    return 1\n");

    let out = eg(&repo)
        .env("ENGRAM_AGENT", "claude-code")
        .args(["symbols", "app.py"])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(0));
    assert!(repo.join(".engram/index.db").exists());
}

#[test]
fn ttl_refresh_rebuilds_expired_index_and_zero_disables() {
    let repo = temp_repo("autobuild-ttl");
    write(&repo, "app.py", "def first_fn():\n    return 1\n");
    build(&repo);

    // Add a new symbol in a new file without rebuilding.
    write(&repo, "extra.py", "def ttl_added_symbol():\n    return 2\n");
    // Sleep 1.1s so build.lock mtime exceeds TTL=1s.
    std::thread::sleep(std::time::Duration::from_millis(1100));

    // TTL=0 disables proactive refresh for an unrelated query (`stats` won't see extra.py).
    let out_disabled = eg(&repo)
        .env("EG_AUTO_BUILD", "1")
        .env("EG_AUTO_BUILD_TTL_SECS", "0")
        .args(["stats"])
        .output()
        .unwrap();
    assert_eq!(out_disabled.status.code(), Some(0));
    let stats_disabled = String::from_utf8_lossy(&out_disabled.stdout);
    assert!(
        stats_disabled.contains("files=1"),
        "TTL=0 must not trigger proactive refresh: {stats_disabled}"
    );

    // TTL=1 triggers proactive incremental refresh before `stats`.
    let out_ttl = eg(&repo)
        .env("EG_AUTO_BUILD", "1")
        .env("EG_AUTO_BUILD_TTL_SECS", "1")
        .args(["stats"])
        .output()
        .unwrap();
    assert_eq!(out_ttl.status.code(), Some(0));
    let stats_ttl = String::from_utf8_lossy(&out_ttl.stdout);
    assert!(
        stats_ttl.contains("files=2"),
        "TTL=1 must refresh expired index before query: {stats_ttl}"
    );
}
