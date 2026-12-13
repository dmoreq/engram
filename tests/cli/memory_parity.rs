//! Integration tests: memory explain and time-window parity.

use super::common::*;

use std::path::Path;
use std::process::Command;

fn sql_explain(repo: &Path, statement: &str) {
    let out = Command::new("sqlite3")
        .arg(repo.join(".engram/memory.db"))
        .arg(statement)
        .output()
        .expect("sqlite3");
    assert!(
        out.status.success(),
        "sqlite3 failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
}

fn write_global(repo: &Path, key: &str, body: &str) {
    let out = eg(repo)
        .args([
            "mem", "write", key, "--body", body, "--kind", "fact", "--global",
        ])
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "global write failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
}

#[test]
fn no_why_without_explain_and_one_why_with_it() {
    let repo = temp_repo("mem-explain-flag");
    mem_write(
        &repo,
        "note",
        "resolver tiers select lexical candidates",
        "fact",
    );

    let (code, out, _) = mem_out(&repo, &["query", "resolver"]);
    assert_eq!(code, 0);
    assert!(!out.contains("why:"), "{out}");

    let (code, out, _) = mem_out(&repo, &["query", "resolver", "--explain"]);
    assert_eq!(code, 0);
    let why_lines: Vec<&str> = out
        .lines()
        .filter(|l| l.trim_start().starts_with("why:"))
        .collect();
    assert_eq!(why_lines.len(), 1, "{out}");
    assert!(why_lines[0].contains("lexical match"), "{out}");
    assert!(why_lines[0].contains("age "), "{out}");
    for forbidden in ["bm25", "score", "weight", "0."] {
        assert!(!why_lines[0].contains(forbidden), "{why_lines:?}");
    }
}

#[test]
fn ref_only_candidate_has_no_lexical_label() {
    let repo = temp_repo("mem-explain-ref");
    mem_write(&repo, "plain", "resolver tiers select candidates", "fact");
    mem_write(&repo, "refnote", "other words", "fact");
    sql_explain(
        &repo,
        "UPDATE memories SET refs = 'src/memory/rank.rs' WHERE key = 'refnote'",
    );

    let (code, out, err) = mem_out(&repo, &["query", "rank.rs", "--explain"]);
    assert_eq!(code, 0, "stderr: {err}");
    let lines: Vec<&str> = out.lines().collect();
    let start = lines
        .iter()
        .position(|l| l.starts_with("key=refnote r"))
        .unwrap_or_else(|| panic!("refnote header missing: {out}"));
    let block: Vec<&str> = lines[start + 1..]
        .iter()
        .take_while(|l| l.starts_with("  "))
        .copied()
        .collect();
    let block = block.join("\n");
    assert!(block.contains("why: ref src/memory/rank.rs"), "{block}");
    assert!(!block.contains("lexical match"), "{block}");
}

#[test]
fn explain_redacts_a_secret_bearing_ref() {
    let repo = temp_repo("mem-explain-redact");
    mem_write(&repo, "leak", "other words", "fact");
    let secret_ref = format!("src/leak/sk-{}", "a".repeat(24));
    sql_explain(
        &repo,
        &format!("UPDATE memories SET refs = '{secret_ref}' WHERE key = 'leak'"),
    );
    let (code, out, err) = mem_out(&repo, &["query", "leak", "--explain"]);
    assert_eq!(code, 0, "stderr: {err}");
    assert!(out.contains("ref <redacted>"), "{out}");
    assert!(!out.contains(&secret_ref), "{out}");
}

#[test]
fn local_excludes_global_and_missing_local_exits_one() {
    let repo = temp_repo("mem-local");
    mem_write(&repo, "localnote", "shared deploy local", "fact");
    write_global(&repo, "globalnote", "shared deploy global");

    let (code, out, _) = mem_out(&repo, &["query", "deploy"]);
    assert_eq!(code, 0);
    assert!(out.contains("globalnote r"), "{out}");

    let (code, out, _) = mem_out(&repo, &["query", "deploy", "--local"]);
    assert_eq!(code, 0);
    assert!(out.contains("localnote r"), "{out}");
    assert!(!out.contains("globalnote r"), "{out}");
    assert!(!out.contains("[global]"), "{out}");

    let empty = temp_repo("mem-local-missing");
    write_global(&empty, "globalnote", "only global");
    let (code, _, err) = mem_out(&empty, &["query", "only", "--local"]);
    assert_eq!(code, 1, "stderr: {err}");
    assert!(err.contains("no .engram/memory.db"), "{err}");
}

#[test]
fn local_global_conflict_is_exit_two_with_one_message() {
    let repo = temp_repo("mem-local-conflict");
    mem_write(&repo, "note", "body", "fact");
    let (code, _, err) = mem_out(&repo, &["query", "body", "--local", "--global"]);
    assert_eq!(code, 2, "stderr: {err}");
    assert!(
        err.contains("mem query: --local and --global are mutually exclusive"),
        "{err}"
    );
}

use rusqlite::Connection;

fn sql_time(repo: &Path, statement: &str) {
    // The bundled rusqlite build has FTS5 enabled; the runner's sqlite3 CLI
    // (system build) can lack the fts5 module, which `DROP TABLE` of the
    // memories_fts virtual table requires.
    let conn = Connection::open(repo.join(".engram/memory.db")).expect("open memory.db");
    if let Err(err) = conn.execute_batch(statement) {
        panic!("sqlite3 failed: {err}");
    }
}

fn backdate(repo: &Path, key: &str, at: i64) {
    sql_time(
        repo,
        &format!("UPDATE memories SET created_at = {at} WHERE key = '{key}'"),
    );
}

fn seed_three(repo: &Path) {
    mem_write(repo, "alpha", "alpha body", "fact");
    mem_write(repo, "beta", "beta body", "fact");
    mem_write(repo, "gamma", "gamma body", "fact");
    backdate(repo, "alpha", 1_000);
    backdate(repo, "beta", 2_000);
    backdate(repo, "gamma", 3_000);
}

#[test]
fn time_window_is_half_open_and_applies_to_all() {
    let repo = temp_repo("mem-time-window");
    seed_three(&repo);

    let (code, out, err) = mem_out(&repo, &["query", "--all", "--since", "@1500"]);
    assert_eq!(code, 0, "stderr: {err}");
    assert!(out.contains("beta r"), "{out}");
    assert!(out.contains("gamma r"), "{out}");
    assert!(!out.contains("alpha r"), "{out}");

    let (code, out, _) = mem_out(&repo, &["query", "--all", "--until", "@2500"]);
    assert_eq!(code, 0);
    assert!(out.contains("alpha r"));
    assert!(out.contains("beta r"));
    assert!(!out.contains("gamma r"));

    let (code, out, _) = mem_out(
        &repo,
        &["query", "--all", "--since", "@2000", "--until", "@3000"],
    );
    assert_eq!(code, 0);
    assert!(out.contains("beta r"));
    assert!(!out.contains("alpha r"));
    assert!(!out.contains("gamma r"));
}

#[test]
fn time_window_filters_export() {
    let repo = temp_repo("mem-time-export");
    seed_three(&repo);
    let (code, out, err) = mem_out(&repo, &["export", "--since", "@2000"]);
    assert_eq!(code, 0, "stderr: {err}");
    assert!(!out.contains("\"alpha\""), "{out}");
    assert!(out.contains("\"beta\""), "{out}");
    assert!(out.contains("\"gamma\""), "{out}");
}

#[test]
fn invalid_bounds_are_usage_errors() {
    let repo = temp_repo("mem-time-invalid");
    mem_write(&repo, "alpha", "alpha body", "fact");

    for args in [
        vec!["query", "--all", "--since", "20261111"],
        vec!["query", "--all", "--since", "2026-02-30"],
        vec!["query", "--all", "--since", "@2", "--until", "@1"],
        vec!["export", "--until", "2026-11-12T00:00:00+07:00"],
    ] {
        let (code, _, err) = mem_out(&repo, &args);
        assert_eq!(code, 2, "{args:?} stderr: {err}");
        assert!(
            err.contains("expects") || err.contains("must not be after"),
            "{err}"
        );
    }
}

#[test]
fn boundary_row_at_until_is_excluded() {
    let repo = temp_repo("mem-time-boundary");
    mem_write(&repo, "edge", "edge body", "fact");
    backdate(&repo, "edge", 2_000);
    let (code, _, _) = mem_out(&repo, &["query", "--all", "--until", "@2000"]);
    assert_eq!(code, 1, "a row exactly at until must be excluded");
}

#[test]
fn explain_requires_terms_and_all_rejects_it() {
    let repo = temp_repo("mem-explain-guard");
    mem_write(&repo, "alpha", "alpha body", "fact");
    let (code, _, err) = mem_out(&repo, &["query", "--all", "--explain"]);
    assert_eq!(code, 2, "stderr: {err}");
    assert!(err.contains("--explain requires terms"), "{err}");
    let _ = eg(&repo);
}

#[test]
fn window_applies_to_merged_shadow_probe() {
    let repo = temp_repo("mem-window-shadow");
    mem_write(&repo, "shared", "deploy local", "fact");
    let out = eg(&repo)
        .args([
            "mem",
            "write",
            "shared",
            "--body",
            "deploy global",
            "--kind",
            "fact",
            "--global",
        ])
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    backdate(&repo, "shared", 1_000);
    let global_db = repo.join(".test_global/memory.db");
    let out = Command::new("sqlite3")
        .arg(&global_db)
        .arg("UPDATE memories SET created_at = 3000 WHERE key = 'shared'")
        .output()
        .unwrap();
    assert!(out.status.success());

    // Outside the window the local note must not shadow the in-window global.
    let (code, out, err) = mem_out(&repo, &["query", "deploy", "--since", "@2000"]);
    assert_eq!(code, 0, "stderr: {err}");
    assert!(out.contains("shared r"), "{out}");
    assert!(out.contains("[global]"), "{out}");
}

#[test]
fn journal_records_time_and_scope_filters() {
    let repo = temp_repo("mem-window-journal");
    mem_write(&repo, "note", "resolver body", "fact");
    let (code, _, err) = mem_out(
        &repo,
        &[
            "query",
            "resolver",
            "--since",
            "@0",
            "--until",
            "@9999999999",
            "--local",
        ],
    );
    assert_eq!(code, 0, "stderr: {err}");
    let log = std::fs::read_to_string(repo.join(".engram/usage.log")).unwrap_or_default();
    assert!(log.contains("\"since\":\"0\""), "{log}");
    assert!(log.contains("\"until\":\"9999999999\""), "{log}");
    assert!(log.contains("\"local\":\"true\""), "{log}");
}
