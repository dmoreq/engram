//! Integration tests: memory JSONL export/import, secret scan, and reindex.

use super::common::*;

use std::io::Write;
use std::process::Stdio;

fn write_file(dir: &Path, name: &str, text: &str) -> PathBuf {
    let path = dir.join(name);
    fs::write(&path, text).unwrap();
    path
}

fn export_jsonl(repo: &Path) -> String {
    let (code, jsonl, stderr) = mem_out(repo, &["export"]);
    assert_eq!(code, 0, "{jsonl}{stderr}");
    assert!(jsonl.trim_start().starts_with('{'), "{jsonl}");
    jsonl
}

#[test]
fn mem_export_jsonl_and_import_round_trip_with_procedure() {
    let repo = temp_repo("mem-import-jsonl");
    let (code, stdout, stderr) = mem_write(
        &repo,
        "run:build",
        "Run cargo build before merge",
        "procedure",
    );
    assert_eq!(code, 0, "{stdout}{stderr}");
    let jsonl = export_jsonl(&repo);
    assert!(jsonl.contains("\"kind\":\"procedure\""), "{jsonl}");

    // Restore into a fresh repository (the fresh-clone CUJ).
    let fresh = temp_repo("mem-import-fresh");
    let path = write_file(&fresh, "memory.jsonl", &jsonl);
    let (code, stdout, stderr) = mem_out(&fresh, &["import", path.to_str().unwrap()]);
    assert_eq!(code, 0, "{stdout}{stderr}");
    assert!(stdout.contains("imported 1"), "{stdout}");
    let (code, stdout, _stderr) = mem_out(&fresh, &["get", "run:build"]);
    assert_eq!(code, 0);
    assert!(stdout.contains("procedure"), "{stdout}");
    assert!(stdout.contains("[imported]"), "{stdout}");
}

#[test]
fn mem_import_conflicts_require_force() {
    let repo = temp_repo("mem-import-conflict");
    let _ = mem_write(&repo, "auth", "original body", "decision");
    let jsonl = export_jsonl(&repo);
    let edited = jsonl.replace("original body", "divergent body");
    let path = write_file(&repo, "memory.jsonl", &edited);

    // Default: reject and skip a key whose local content differs (exit 2).
    let (code, _stdout, stderr) = mem_out(&repo, &["import", path.to_str().unwrap()]);
    assert_eq!(code, 2, "{stderr}");
    assert!(stderr.contains("conflict"), "{stderr}");
    let (code, stdout, _stderr) = mem_out(&repo, &["get", "auth"]);
    assert_eq!(code, 0);
    assert!(stdout.contains("original body"), "{stdout}");

    // --force opens a new revision with the imported body.
    let (code, stdout, stderr) = mem_out(&repo, &["import", path.to_str().unwrap(), "--force"]);
    assert_eq!(code, 0, "{stdout}{stderr}");
    let (code, stdout, _stderr) = mem_out(&repo, &["get", "auth"]);
    assert_eq!(code, 0);
    assert!(stdout.contains("divergent body"), "{stdout}");
    assert!(stdout.contains("r2"), "{stdout}");
    assert!(stdout.contains("[imported]"), "{stdout}");
}

#[test]
fn mem_import_duplicate_is_noop_and_jsonl_pipes_over_stdin() {
    let repo = temp_repo("mem-import-stdin");
    let _ = mem_write(&repo, "k", "streamed body", "fact");
    let jsonl = export_jsonl(&repo);
    let path = write_file(&repo, "memory.jsonl", &jsonl);
    let (code, stdout, _stderr) = mem_out(&repo, &["import", path.to_str().unwrap()]);
    assert_eq!(code, 0);
    assert!(stdout.contains("skipped 1"), "{stdout}");

    let mut child = eg(&repo)
        .args(["mem", "import", "-"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .as_mut()
        .unwrap()
        .write_all(jsonl.as_bytes())
        .unwrap();
    let out = child.wait_with_output().unwrap();
    assert_eq!(
        out.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(
        String::from_utf8_lossy(&out.stdout).contains("skipped 1"),
        "{}",
        String::from_utf8_lossy(&out.stdout)
    );
}

#[test]
fn mem_import_accepts_crlf_and_rejects_usage_errors() {
    let repo = temp_repo("mem-import-usage");
    let _ = mem_write(&repo, "crlf", "windows body", "fact");
    let jsonl = export_jsonl(&repo).replace('\n', "\r\n");
    let path = write_file(&repo, "memory-crlf.jsonl", &jsonl);
    let (code, stdout, stderr) = mem_out(&repo, &["import", path.to_str().unwrap()]);
    assert_eq!(code, 0, "{stdout}{stderr}");
    assert!(stdout.contains("skipped 1"), "{stdout}");

    // Invalid JSON and zero --limit are usage errors (exit 2).
    let garbage = write_file(&repo, "garbage.jsonl", "not a note\n");
    let (code, _stdout, stderr) = mem_out(&repo, &["import", garbage.to_str().unwrap()]);
    assert_eq!(code, 2);
    assert!(stderr.contains("invalid JSON"), "{stderr}");
    let (code, _stdout, stderr) = mem_out(&repo, &["export", "--limit", "0"]);
    assert_eq!(code, 2);
    assert!(stderr.contains("--limit must be at least 1"), "{stderr}");
}

use std::path::Path;
use std::process::Command;

fn sql(repo: &Path, statement: &str) {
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

#[test]
fn scan_reports_a_legacy_secret_without_changing_stdout() {
    let repo = temp_repo("mem-scan-body");
    mem_write(&repo, "legacy", "clean body", "fact");
    let secret = format!("sk-{}", "a".repeat(24));
    sql(
        &repo,
        &format!("UPDATE memories SET body = 'token {secret}' WHERE key = 'legacy'"),
    );

    let (code, plain, _) = mem_out(&repo, &["export"]);
    assert_eq!(code, 0);
    let (code, scanned, err) = mem_out(&repo, &["export", "--scan"]);
    assert_eq!(code, 0, "stderr: {err}");
    assert_eq!(plain, scanned, "scan must not change stdout");
    assert!(
        err.contains("eg: scan: 1 note contains suspected secrets"),
        "{err}"
    );
    assert!(err.contains("legacy: body"), "{err}");
    assert!(
        !err.contains(&secret),
        "scan must not echo the secret: {err}"
    );
}

#[test]
fn scan_redacts_a_key_match_and_lists_fields_in_order() {
    let repo = temp_repo("mem-scan-key");
    mem_write(&repo, "plain", "clean body", "fact");
    let secret = format!("sk-{}", "b".repeat(24));
    sql(
        &repo,
        &format!(
            "UPDATE memories SET key = '{secret}', tags = '{secret}', refs = '{secret}' WHERE key = 'plain'"
        ),
    );

    let (code, _, err) = mem_out(&repo, &["export", "--scan"]);
    assert_eq!(code, 0, "stderr: {err}");
    assert!(
        err.contains("eg: scan: 1 note contains suspected secrets"),
        "{err}"
    );
    assert!(err.contains("row 1: key, tags, refs"), "{err}");
    assert!(!err.contains(&secret), "{err}");
}

#[test]
fn scan_is_silent_without_matches() {
    let repo = temp_repo("mem-scan-clean");
    mem_write(&repo, "clean", "ordinary words only", "fact");
    let (code, _, err) = mem_out(&repo, &["export", "--scan"]);
    assert_eq!(code, 0);
    assert!(!err.contains("eg: scan:"), "{err}");
}

#[test]
fn scan_plural_header_for_multiple_notes() {
    let repo = temp_repo("mem-scan-multi");
    mem_write(&repo, "one", "clean body one", "fact");
    mem_write(&repo, "two", "clean body two", "fact");
    let secret = format!("sk-{}", "c".repeat(24));
    for key in ["one", "two"] {
        sql(
            &repo,
            &format!("UPDATE memories SET body = 'token {secret}' WHERE key = '{key}'"),
        );
    }
    let (code, _, err) = mem_out(&repo, &["export", "--scan"]);
    assert_eq!(code, 0, "stderr: {err}");
    assert!(
        err.contains("eg: scan: 2 notes contain suspected secrets"),
        "{err}"
    );
    assert!(err.contains("one: body"), "{err}");
    assert!(err.contains("two: body"), "{err}");
    assert!(!err.contains(&secret), "{err}");
}

#[test]
fn scan_respects_the_export_limit() {
    let repo = temp_repo("mem-scan-limit");
    mem_write(&repo, "old", "clean old body", "fact");
    mem_write(&repo, "new", "clean new body", "fact");
    let secret = format!("sk-{}", "d".repeat(24));
    sql(
        &repo,
        &format!("UPDATE memories SET body = 'token {secret}' WHERE key = 'old'"),
    );
    sql(
        &repo,
        "UPDATE memories SET created_at = 1000 WHERE key = 'old'",
    );
    sql(
        &repo,
        "UPDATE memories SET created_at = 3000 WHERE key = 'new'",
    );
    let (code, _, err) = mem_out(&repo, &["export", "--limit", "1", "--scan"]);
    assert_eq!(code, 0, "stderr: {err}");
    assert!(
        !err.contains("eg: scan:"),
        "limit excludes the secret note: {err}"
    );
}

use std::fs;

#[test]
fn reindex_reports_rows_and_journals() {
    let repo = temp_repo("mem-reindex");
    mem_write(&repo, "a", "alpha body", "fact");
    mem_write(&repo, "b", "beta body", "fact");

    let (code, out, err) = mem_out(&repo, &["reindex"]);
    assert_eq!(code, 0, "stderr: {err}");
    assert_eq!(out.trim(), "reindexed 2 rows", "{out}");

    let log = fs::read_to_string(repo.join(".engram/usage.log")).unwrap_or_default();
    assert!(log.contains("\"tool\":\"mem_reindex\""), "{log}");
}

#[test]
fn reindex_global_store() {
    let repo = temp_repo("mem-reindex-global");
    let out = eg(&repo)
        .args([
            "mem",
            "write",
            "g",
            "--body",
            "global body",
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
    let (code, out, err) = mem_out(&repo, &["reindex", "--global"]);
    assert_eq!(code, 0, "stderr: {err}");
    assert_eq!(out.trim(), "reindexed 1 rows", "{out}");
}

#[test]
fn reindex_missing_store_exits_one() {
    let repo = temp_repo("mem-reindex-missing");
    let (code, _, err) = mem_out(&repo, &["reindex"]);
    assert_eq!(code, 1, "stderr: {err}");
    assert!(err.contains("no .engram/memory.db"), "{err}");
}
