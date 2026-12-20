//! Integration tests: memory_basics section.

use super::common::*;

// ---------------------------------------------------------------------------
// Project memory (companion design: docs/architecture/memory-store.md).
// Phase 1 acceptance: byte-exact shapes, exit contracts, idempotent replay,
// revision supersession, version/corruption gates, doctor disposition,
// concurrent writers, export round-trip, journal privacy, recall smoke.
// ---------------------------------------------------------------------------

#[test]
fn mem_write_query_get_shapes_and_idempotent_replay() {
    let repo = temp_repo("mem-shapes");
    let (code, stdout, stderr) = mem_write(
        &repo,
        "resolver-tiers",
        "the resolver keeps confidence tiers; AMBIGUOUS edges keep dst_id NULL",
        "decision",
    );
    assert_eq!(code, 0, "{stdout}{stderr}");
    assert!(
        stdout.starts_with(
            "eg: memory — agent-authored notes, candidates only, never proof of current behavior\n"
        ),
        "caveat must be the stdout first line: {stdout:?}"
    );
    assert_eq!(
        stdout.lines().nth(1),
        Some("ok: 'resolver-tiers' rev 1 written"),
        "{stdout:?}"
    );
    // Idempotent replay: identical content is a successful no-op naming the rev.
    let (code, stdout, _stderr) = mem_write(
        &repo,
        "resolver-tiers",
        "the resolver keeps confidence tiers; AMBIGUOUS edges keep dst_id NULL",
        "decision",
    );
    assert_eq!(code, 0);
    assert_eq!(
        stdout.lines().nth(1),
        Some("ok: 'resolver-tiers' unchanged at rev 1 (identical content)"),
        "{stdout:?}"
    );
    // Ranked query hit.
    let (code, stdout, stderr) = mem_out(&repo, &["query", "confidence", "tiers"]);
    assert_eq!(code, 0, "{stdout}{stderr}");
    let lines: Vec<&str> = stdout.lines().collect();
    assert_eq!(
        lines[0],
        "eg: memory — agent-authored notes, candidates only, never proof of current behavior"
    );
    assert!(
        lines[1].starts_with("key=resolver-tiers r1 decision "),
        "row header is `key rev kind updated_at`: {:?}",
        lines[1]
    );
    assert_eq!(
        lines[2],
        "  the resolver keeps confidence tiers; AMBIGUOUS edges keep dst_id NULL"
    );
    // Exact-key get with revision count.
    let (code, stdout, _stderr) = mem_out(&repo, &["get", "resolver-tiers"]);
    assert_eq!(code, 0);
    assert!(
        stdout.contains("key=resolver-tiers r1 decision "),
        "{stdout}"
    );
    assert!(stdout.ends_with("revs: 1\n"), "{stdout:?}");
    // Unknown key: exit 1, caveat on stdout, diagnostic on stderr.
    let (code, stdout, stderr) = mem_out(&repo, &["get", "missing-key"]);
    assert_eq!(code, 1);
    assert!(stdout.starts_with("eg: memory — "), "{stdout:?}");
    assert_eq!(
        clean_stderr(&stderr),
        "eg: no-results: unknown memory key 'missing-key'",
        "{stderr}"
    );
}

fn clean_stderr(stderr: &str) -> String {
    stderr
        .lines()
        .filter(|l| l.trim() != "eg-judge: Metal support is not compiled in; continuing on CPU")
        .collect::<Vec<_>>()
        .join("\n")
        .trim()
        .to_string()
}

#[test]
fn mem_query_cap_showing_line_and_stderr_notice() {
    let repo = temp_repo("mem-cap");
    for i in 0..15 {
        let (code, stdout, stderr) = mem_write(
            &repo,
            &format!("cap-note-{i:02}"),
            &format!("cap filler note number {i} shares the token filler"),
            "fact",
        );
        assert_eq!(code, 0, "{stdout}{stderr}");
    }
    let (code, stdout, stderr) = mem_out(&repo, &["query", "filler"]);
    assert_eq!(code, 0, "{stdout}{stderr}");
    let lines: Vec<&str> = stdout.lines().collect();
    // Caveat + 5 rows + `showing 5 of 15`.
    assert_eq!(
        lines[0],
        "eg: memory — agent-authored notes, candidates only, never proof of current behavior"
    );
    assert_eq!(lines.last(), Some(&"showing 5 of 15"), "{stdout:?}");
    assert_eq!(
        clean_stderr(&stderr),
        "[eg] capped at 5 results (15 total)",
        "{stderr}"
    );
    // --limit raises the cap deterministically.
    let (code, stdout, stderr) = mem_out(&repo, &["query", "filler", "--limit", "12"]);
    assert_eq!(code, 0, "{stdout}{stderr}");
    assert!(stdout.ends_with("showing 12 of 15\n"), "{stdout:?}");
    assert_eq!(
        clean_stderr(&stderr),
        "[eg] capped at 12 results (15 total)",
        "{stderr}"
    );
    // --all lists by recency with the same cap contract.
    let (code, stdout, _stderr) = mem_out(&repo, &["query", "--all"]);
    assert_eq!(code, 0);
    assert!(stdout.ends_with("showing 5 of 15\n"), "{stdout:?}");
}

#[test]
fn mem_empty_and_missing_store_are_exit1() {
    let repo = temp_repo("mem-empty");
    // No .engram/memory.db at all: the read contract exits 1 with the no-memory class.
    let (code, stdout, stderr) = mem_out(&repo, &["query", "anything"]);
    assert_eq!(code, 1);
    // House convention for a missing store: stdout stays empty, the
    // diagnostic carries the no-memory class on stderr.
    assert!(stdout.is_empty(), "{stdout:?}");
    // The binary reports the canonical repository root; macOS resolves
    // /var to /private/var, so the expectation must canonicalize too.
    let expected_root = std::fs::canonicalize(&repo).unwrap_or_else(|_| repo.to_path_buf());
    assert_eq!(
        clean_stderr(&stderr),
        format!(
            "eg: no-memory: no .engram/memory.db under {} — write with eg mem write",
            expected_root.display()
        ),
        "{stderr}"
    );
    let (code, _stdout, stderr) = mem_out(&repo, &["query", "--all"]);
    assert_eq!(code, 1);
    assert!(stderr.contains("no-memory"), "{stderr}");
    // With a store present, a non-matching query is a plain empty result.
    let _ = mem_write(
        &repo,
        "solo",
        "the only note here talks about orbit values",
        "fact",
    );
    let (code, stdout, stderr) = mem_out(&repo, &["query", "zzz-unmatchable"]);
    assert_eq!(code, 1);
    assert!(stdout.starts_with("eg: memory — "), "{stdout:?}");
    assert_eq!(
        clean_stderr(&stderr),
        "eg: no-results: no memory matches 'zzz-unmatchable'",
        "{stderr}"
    );
    // Usage errors: --all with terms, whitespace-only terms.
    let (code, _stdout, stderr) = mem_out(&repo, &["query", "--all", "terms"]);
    assert_eq!(code, 2, "{stderr}");
    assert!(stderr.contains("mutually exclusive"), "{stderr}");
    // Whitespace-only terms normalize to the --all listing (plan decision),
    // not exit 2.
    let (code, stdout, stderr) = mem_out(&repo, &["query", "   "]);
    assert_eq!(code, 0, "{stdout}{stderr}");
    assert!(stdout.contains("solo"), "{stdout}");
    // Bare query without terms defaults to --all listing.
    let (code, stdout, stderr) = mem_out(&repo, &["query"]);
    assert_eq!(code, 0, "{stdout}{stderr}");
    assert!(stdout.contains("solo"), "{stdout}");
}

#[test]
fn mem_revision_supersession_and_delete() {
    let repo = temp_repo("mem-revs");
    let _ = mem_write(&repo, "k", "body one", "decision");
    let (code, stdout, _stderr) = mem_write(&repo, "k", "body two", "decision");
    assert_eq!(code, 0);
    assert_eq!(
        stdout.lines().nth(1),
        Some("ok: 'k' rev 2 written (supersedes rev 1)"),
        "{stdout:?}"
    );
    let (code, stdout, _stderr) = mem_out(&repo, &["get", "k"]);
    assert_eq!(code, 0);
    assert!(stdout.contains("k r2 decision "), "{stdout}");
    assert!(stdout.contains("  body two"), "{stdout}");
    assert!(stdout.ends_with("revs: 2\n"), "{stdout:?}");
    // Delete removes every revision; the FTS rows go with it (query misses).
    let (code, stdout, _stderr) = mem_out(&repo, &["delete", "k"]);
    assert_eq!(code, 0);
    assert_eq!(
        stdout.lines().nth(1),
        Some("deleted 'k' revs=2"),
        "{stdout:?}"
    );
    let (code, _stdout, stderr) = mem_out(&repo, &["query", "body"]);
    assert_eq!(code, 1);
    assert!(stderr.contains("no memory matches"), "{stderr}");
    let (code, _stdout, stderr) = mem_out(&repo, &["delete", "k"]);
    assert_eq!(code, 1);
    assert!(stderr.contains("unknown memory key 'k'"), "{stderr}");
    // Deleting with no store at all must not conjure one.
    let empty = temp_repo("mem-delete-empty");
    let (code, _stdout, stderr) = mem_out(&empty, &["delete", "k"]);
    assert_eq!(code, 1);
    assert!(stderr.contains("no-memory"), "{stderr}");
    assert!(!empty.join(".engram/memory.db").exists());
}

/// A misspelled `--kind`/`--scope` filter on `mem query` is a usage error
/// (exit 2), not a silently empty result: both surfaces parse the taxonomy
/// at the boundary into `MemKind`/`MemScope`.
#[test]
fn mem_query_rejects_unknown_kind_exit2() {
    let repo = temp_repo("mem-query-usage");
    let (code, _stdout, stderr) = eg(&repo)
        .args(["mem", "query", "x", "--kind", "mood"])
        .output()
        .map(|o| {
            (
                o.status.code().unwrap_or(-1),
                String::new(),
                String::from_utf8_lossy(&o.stderr).to_string(),
            )
        })
        .unwrap();
    assert_eq!(code, 2, "{stderr}");
    assert!(
        stderr.contains("kind must be one of decision|gotcha|fact|procedure|directive"),
        "{stderr}"
    );
}

#[test]
fn mem_write_usage_rejections_are_exit2() {
    let repo = temp_repo("mem-usage");
    // Unknown kind (closed taxonomy).
    let (code, _stdout, stderr) = mem_write(&repo, "k", "body", "mood");
    assert_eq!(code, 2);
    assert!(
        stderr.contains("kind must be one of decision|gotcha|fact|procedure|directive"),
        "{stderr}"
    );
    // Body cap.
    let big = "x".repeat(8193);
    let (code, _stdout, stderr) = mem_write(&repo, "k", &big, "fact");
    assert_eq!(code, 2);
    assert!(stderr.contains("body exceeds 8192 bytes"), "{stderr}");
    // Key cap and control characters.
    let (code, _stdout, stderr) = mem_write(&repo, &"k".repeat(201), "b", "fact");
    assert_eq!(code, 2);
    assert!(stderr.contains("key exceeds 200 bytes"), "{stderr}");
    let (code, _stdout, stderr) = mem_write(&repo, "bad\nkey", "b", "fact");
    assert_eq!(code, 2);
    assert!(stderr.contains("control characters"), "{stderr}");
    // Empty body.
    let (code, _stdout, stderr) = mem_write(&repo, "k", "   ", "fact");
    assert_eq!(code, 2);
    assert!(stderr.contains("body must not be empty"), "{stderr}");
    // Nothing was written by the rejected calls.
    let (code, _stdout, stderr) = mem_out(&repo, &["query", "--all"]);
    assert_eq!(code, 1);
    assert!(stderr.contains("no .engram/memory.db"), "{stderr}");
}

#[test]
fn mem_schema_gates_newer_incomplete_and_corrupt() {
    use rusqlite::Connection;
    // Newer than the binary -> exit 5, export-backup message.
    let repo = temp_repo("mem-newer");
    let _ = mem_write(&repo, "k", "b", "fact");
    let conn = Connection::open(repo.join(".engram/memory.db")).unwrap();
    conn.execute_batch("PRAGMA user_version = 99").unwrap();
    drop(conn);
    let (code, _stdout, stderr) = mem_out(&repo, &["query", "--all"]);
    assert_eq!(code, 5);
    assert!(
        stderr.contains("memory.db schema v99 does not match expected v7"),
        "{stderr}"
    );
    assert!(
        stderr.contains("restore from an eg mem export backup"),
        "{stderr}"
    );

    // Older -> exit 5.
    let repo = temp_repo("mem-incomplete");
    let _ = mem_write(&repo, "k", "b", "fact");
    let conn = Connection::open(repo.join(".engram/memory.db")).unwrap();
    conn.execute_batch("PRAGMA user_version = 1;").unwrap();
    drop(conn);
    let (code, _stdout, stderr) = mem_out(&repo, &["get", "k"]);
    assert_eq!(code, 5);
    assert!(
        stderr.contains("memory.db schema v1 does not match expected v7"),
        "{stderr}"
    );

    // Truncated / non-SQLite file -> exit 3.
    let repo = temp_repo("mem-corrupt");
    std::fs::create_dir_all(repo.join(".engram")).unwrap();
    std::fs::write(repo.join(".engram/memory.db"), b"this is not sqlite at all").unwrap();
    let (code, _stdout, stderr) = mem_out(&repo, &["query", "--all"]);
    assert_eq!(code, 3);
    assert!(stderr.contains("corrupt-memory"), "{stderr}");
}

#[test]
fn mem_works_without_index_db_and_survives_rebuilds() {
    let repo = temp_repo("mem-no-index");
    // No build ever ran: mem write + query work alone.
    let (code, stdout, stderr) =
        mem_write(&repo, "standalone", "memory outlives the index", "fact");
    assert_eq!(code, 0, "{stdout}{stderr}");
    let (code, stdout, _stderr) = mem_out(&repo, &["query", "memory outlives"]);
    assert_eq!(code, 0, "{stdout}");
    assert!(stdout.contains("standalone r1"), "{stdout}");
    assert!(
        !repo.join(".engram/index.db").exists(),
        "no index.db was created"
    );
    // And it still answers after a full build + invalidate cycle.
    let (code, _stdout, stderr) = build(&repo);
    assert_eq!(code, 0, "{stderr}");
    let (code, _stdout, stderr) = mem_out(&repo, &["get", "standalone"]);
    assert_eq!(code, 0, "{stderr}");
}

#[test]
fn mem_auto_archives_older_and_corrupt_under_agent_gate_never_newer() {
    use rusqlite::Connection;

    // 1. Older local schema (v1) under EG_AUTO_BUILD=1 -> archived to .bak.*, fresh v7, write succeeds.
    let repo = temp_repo("mem-auto-older");
    let _ = mem_write(&repo, "old", "body", "fact");
    let db_path = repo.join(".engram/memory.db");
    {
        let conn = Connection::open(&db_path).unwrap();
        conn.execute_batch("PRAGMA user_version = 1;").unwrap();
    }
    let out = eg(&repo)
        .env("EG_AUTO_BUILD", "1")
        .args([
            "mem", "write", "fresh", "--body", "new body", "--kind", "fact",
        ])
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert_eq!(
        out.status.code(),
        Some(0),
        "older schema must auto-recover: {stderr}"
    );
    assert!(
        stderr.contains("archived incompatible memory.db to"),
        "{stderr}"
    );
    assert!(
        std::fs::read_dir(repo.join(".engram"))
            .unwrap()
            .filter_map(|e| e.ok())
            .any(|e| e
                .file_name()
                .to_string_lossy()
                .starts_with("memory.db.bak.")),
        "backup file must exist"
    );

    // 2. Corrupt local memory.db under EG_AUTO_BUILD=1 -> archived + fresh v7.
    let repo = temp_repo("mem-auto-corrupt");
    std::fs::create_dir_all(repo.join(".engram")).unwrap();
    std::fs::write(repo.join(".engram/memory.db"), b"corrupt bytes").unwrap();
    let out = eg(&repo)
        .env("EG_AUTO_BUILD", "1")
        .args([
            "mem",
            "write",
            "after",
            "--body",
            "recovered",
            "--kind",
            "fact",
        ])
        .output()
        .unwrap();
    assert_eq!(
        out.status.code(),
        Some(0),
        "corrupt memory.db must auto-recover: {}",
        String::from_utf8_lossy(&out.stderr)
    );

    // 3. Global memory.db older schema under EG_AUTO_BUILD=1 -> archived + fresh v7.
    let repo = temp_repo("mem-auto-global");
    let out_seed = eg(&repo)
        .args([
            "mem", "write", "gkey", "--global", "--body", "gbody", "--kind", "fact",
        ])
        .output()
        .unwrap();
    assert_eq!(out_seed.status.code(), Some(0));
    let global_db = repo.join(".test_global/memory.db");
    {
        let conn = Connection::open(&global_db).unwrap();
        conn.execute_batch("PRAGMA user_version = 1;").unwrap();
    }
    let out_g = eg(&repo)
        .env("EG_AUTO_BUILD", "1")
        .args([
            "mem", "write", "gnew", "--global", "--body", "gnew", "--kind", "fact",
        ])
        .output()
        .unwrap();
    assert_eq!(
        out_g.status.code(),
        Some(0),
        "older global memory.db must auto-recover: {}",
        String::from_utf8_lossy(&out_g.stderr)
    );

    // 4. Newer schema (v99) under EG_AUTO_BUILD=1 -> MUST stay exit 5 and MUST NOT create backup.
    let repo = temp_repo("mem-auto-newer");
    let _ = mem_write(&repo, "k", "b", "fact");
    {
        let conn = Connection::open(repo.join(".engram/memory.db")).unwrap();
        conn.execute_batch("PRAGMA user_version = 99;").unwrap();
    }
    let out_newer = eg(&repo)
        .env("EG_AUTO_BUILD", "1")
        .args(["mem", "query", "--all"])
        .output()
        .unwrap();
    assert_eq!(
        out_newer.status.code(),
        Some(5),
        "newer schema must stay exit 5"
    );
    assert!(
        !std::fs::read_dir(repo.join(".engram"))
            .unwrap()
            .filter_map(|e| e.ok())
            .any(|e| e
                .file_name()
                .to_string_lossy()
                .starts_with("memory.db.bak.")),
        "newer schema must never be archived/overwritten"
    );

    // 5. `eg doctor` under EG_AUTO_BUILD=1 on older schema MUST NOT auto-archive.
    let repo = temp_repo("mem-auto-doctor");
    let _ = mem_write(&repo, "k", "b", "fact");
    {
        let conn = Connection::open(repo.join(".engram/memory.db")).unwrap();
        conn.execute_batch("PRAGMA user_version = 1;").unwrap();
    }
    let _ = eg(&repo)
        .env("EG_AUTO_BUILD", "1")
        .args(["doctor"])
        .output()
        .unwrap();
    assert!(
        !std::fs::read_dir(repo.join(".engram"))
            .unwrap()
            .filter_map(|e| e.ok())
            .any(|e| e
                .file_name()
                .to_string_lossy()
                .starts_with("memory.db.bak.")),
        "eg doctor must never auto-archive memory.db"
    );
}
