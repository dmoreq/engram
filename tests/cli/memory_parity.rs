//! Integration tests: memory local/global scope parity and journal filters.

use super::common::*;

use std::path::Path;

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

#[test]
fn journal_records_local_scope_filter() {
    let repo = temp_repo("mem-window-journal");
    mem_write(&repo, "note", "resolver body", "fact");
    let (code, _, err) = mem_out(&repo, &["query", "resolver", "--local"]);
    assert_eq!(code, 0, "stderr: {err}");
    let log = std::fs::read_to_string(repo.join(".engram/usage.log")).unwrap_or_default();
    assert!(log.contains("\"local\":\"true\""), "{log}");
}
