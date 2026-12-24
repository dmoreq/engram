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

    // Invalid JSON is a usage error (exit 2).
    let garbage = write_file(&repo, "garbage.jsonl", "not a note\n");
    let (code, _stdout, stderr) = mem_out(&repo, &["import", garbage.to_str().unwrap()]);
    assert_eq!(code, 2);
    assert!(stderr.contains("invalid JSON"), "{stderr}");
}

#[test]
fn mem_import_migrates_v5_jsonl_payloads() {
    let repo = temp_repo("mem-import-v5");
    // v5 JSONL rules:
    // - superseded_by != null is skipped
    // - scope / expires_at are ignored
    // - kind == "task" maps to "fact"
    // - duplicate keys deduplicated by highest (rev, updated_at)
    let v5_jsonl = [
        serde_json::json!({
            "key": "old-superseded",
            "rev": 1,
            "kind": "decision",
            "scope": "durable",
            "body": "should be skipped",
            "tags": "",
            "refs": "",
            "created_at": 1000,
            "updated_at": 1000,
            "superseded_by": 2,
            "expires_at": null
        }),
        serde_json::json!({
            "key": "legacy-task",
            "rev": 1,
            "kind": "task",
            "scope": "session",
            "body": "migrate task kind to fact",
            "tags": "migration",
            "refs": "",
            "created_at": 1000,
            "updated_at": 1500,
            "superseded_by": null,
            "expires_at": 9999999999i64
        }),
        serde_json::json!({
            "key": "dup-key",
            "rev": 1,
            "kind": "fact",
            "body": "older rev 1",
            "tags": "",
            "refs": "",
            "created_at": 1000,
            "updated_at": 1000
        }),
        serde_json::json!({
            "key": "dup-key",
            "rev": 2,
            "kind": "fact",
            "body": "newer rev 2",
            "tags": "",
            "refs": "",
            "created_at": 1000,
            "updated_at": 2000
        }),
        serde_json::json!({
            "key": "tie-rev",
            "rev": 2,
            "kind": "fact",
            "body": "earlier updated_at",
            "tags": "",
            "refs": "",
            "created_at": 1000,
            "updated_at": 1000
        }),
        serde_json::json!({
            "key": "tie-rev",
            "rev": 2,
            "kind": "fact",
            "body": "later updated_at wins",
            "tags": "",
            "refs": "",
            "created_at": 1000,
            "updated_at": 3000
        }),
    ]
    .iter()
    .map(|v| v.to_string())
    .collect::<Vec<_>>()
    .join("\n")
        + "\n";

    let path = write_file(&repo, "v5.jsonl", &v5_jsonl);
    let (code, stdout, stderr) = mem_out(&repo, &["import", path.to_str().unwrap()]);
    assert_eq!(code, 0, "{stdout}{stderr}");
    assert!(stdout.contains("imported 3"), "{stdout}");

    // Superseded row was skipped.
    let (code, _, _) = mem_out(&repo, &["get", "old-superseded"]);
    assert_eq!(code, 1);

    // kind == "task" mapped to "fact".
    let (code, stdout, _) = mem_out(&repo, &["get", "legacy-task"]);
    assert_eq!(code, 0);
    assert!(stdout.contains("legacy-task r1 fact "), "{stdout}");

    // Duplicate keys deduplicated by highest (rev, updated_at).
    let (code, stdout, _) = mem_out(&repo, &["get", "dup-key"]);
    assert_eq!(code, 0);
    assert!(stdout.contains("newer rev 2"), "{stdout}");

    let (code, stdout, _) = mem_out(&repo, &["get", "tie-rev"]);
    assert_eq!(code, 0);
    assert!(stdout.contains("later updated_at wins"), "{stdout}");
}

#[test]
fn scratch_refs_are_stored_with_a_warning_and_survive_import() {
    let repo = temp_repo("mem-scratch-refs");
    let write_ref = |key: &str, refs: &str| {
        mem_out(
            &repo,
            &[
                "write",
                key,
                "--kind",
                "fact",
                "--refs",
                refs,
                "--body",
                "probe result",
            ],
        )
    };
    let (code, out, err) = write_ref("probe", ".tmp/diag/a.py,.tmp/run.log,src/lib.rs");
    assert_eq!(code, 0, "{out}{err}");
    assert!(
        out.contains("warning: '.tmp/' refs may be deleted (.tmp/diag/a.py, .tmp/run.log)"),
        "{out}"
    );
    let (code, out, err) = write_ref("durable", "src/lib.rs");
    assert_eq!(code, 0, "{out}{err}");
    assert!(!out.contains("warning:"), "{out}");
    let (code, out, _) = write_ref("internal", ".engram/index.db");
    assert_eq!(code, 2, "{out}");

    let (code, dump, err) = mem_out(&repo, &["export"]);
    assert_eq!(code, 0, "{err}");
    let other = temp_repo("mem-scratch-refs-import");
    let path = other.join("notes.jsonl");
    fs::write(&path, dump).unwrap();
    let (code, out, err) = mem_out(&other, &["import", path.to_str().unwrap()]);
    assert_eq!(code, 0, "{out}{err}");
    assert!(out.contains("imported 2"), "{out}");
}
