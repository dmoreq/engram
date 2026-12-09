//! Integration tests: memory_enhancements (Phase 1, 2, 3 verification).

use super::common::*;

#[test]
fn test_mem_query_empty_or_whitespace_normalizes_to_all() {
    let repo = temp_repo("mem-empty-query");
    let (code, stdout, stderr) = mem_write(
        &repo,
        "note-empty-test",
        "content for empty query normalization test",
        "fact",
    );
    assert_eq!(code, 0, "{stdout}{stderr}");

    // Query empty string: should exit 0 and return all notes instead of exiting 2
    let (code, stdout, stderr) = mem_out(&repo, &["query", ""]);
    assert_eq!(
        code, 0,
        "Querying empty string must exit 0: {stdout}{stderr}"
    );
    assert!(
        stdout.contains("note-empty-test"),
        "stdout should contain note: {stdout}"
    );

    // Query whitespace string: normalizes to the --all listing (plan
    // decision), so the seeded note is visible.
    let (code, stdout, stderr) = mem_out(&repo, &["query", "   "]);
    assert_eq!(
        code, 0,
        "Querying whitespace must list all: {stdout}{stderr}"
    );
    assert!(stdout.contains("note-empty-test"), "{stdout}");
}

#[test]
fn test_mem_query_ref_filter() {
    let repo = fixture("mem-ref-filter");
    build(&repo);

    let out = eg(&repo)
        .args([
            "mem",
            "write",
            "note-utils",
            "--body",
            "utilities guidelines",
            "--kind",
            "decision",
            "--refs",
            "utils.py",
        ])
        .output()
        .unwrap();
    assert!(out.status.success());

    let out = eg(&repo)
        .args([
            "mem",
            "write",
            "note-widget",
            "--body",
            "widget guidelines",
            "--kind",
            "decision",
            "--refs",
            "widget.py",
        ])
        .output()
        .unwrap();
    assert!(out.status.success());

    // Query with --ref utils.py
    let (code, stdout, stderr) = mem_out(&repo, &["query", "--all", "--ref", "utils.py"]);
    assert_eq!(code, 0, "{stdout}{stderr}");
    assert!(
        stdout.contains("note-utils"),
        "must contain note-utils: {stdout}"
    );
    assert!(
        !stdout.contains("note-widget"),
        "must not contain note-widget: {stdout}"
    );

    // Query with --ref widget.py
    let (code, stdout, stderr) = mem_out(&repo, &["query", "--all", "--ref", "widget.py"]);
    assert_eq!(code, 0, "{stdout}{stderr}");
    assert!(
        stdout.contains("note-widget"),
        "must contain note-widget: {stdout}"
    );
    assert!(
        !stdout.contains("note-utils"),
        "must not contain note-utils: {stdout}"
    );
}

#[test]
fn test_mem_touch_and_mem_write_touch() {
    let repo = temp_repo("mem-touch-test");
    let (code, stdout, stderr) = mem_write(&repo, "touch-note", "persistent body", "gotcha");
    assert_eq!(code, 0, "{stdout}{stderr}");

    // eg mem touch <key>
    let (code, stdout, stderr) = mem_out(&repo, &["touch", "touch-note"]);
    assert_eq!(code, 0, "eg mem touch failed: {stdout}{stderr}");
    assert!(
        stdout.contains("ok: 'touch-note' rev 1 touched"),
        "{stdout}"
    );

    // eg mem write --touch on duplicate content
    let out = eg(&repo)
        .args([
            "mem",
            "write",
            "touch-note",
            "--body",
            "persistent body",
            "--kind",
            "gotcha",
            "--touch",
        ])
        .output()
        .unwrap();
    assert!(out.status.success());
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        stdout.contains("ok: 'touch-note' touched at rev 1"),
        "{stdout}"
    );
}

#[test]
fn test_broken_ref_vs_modified_ref() {
    let repo = fixture("mem-ref-status");
    build(&repo);

    // Note 1: guard-utils referencing utils.py
    let out = eg(&repo)
        .args([
            "mem",
            "write",
            "guard-utils",
            "--body",
            "caution with utils",
            "--kind",
            "gotcha",
            "--refs",
            "utils.py",
        ])
        .output()
        .unwrap();
    assert!(out.status.success());

    // Note 2: guard-missing referencing nonexistent_file.py
    let out = eg(&repo)
        .args([
            "mem",
            "write",
            "guard-missing",
            "--body",
            "caution with missing",
            "--kind",
            "gotcha",
            "--refs",
            "nonexistent_file.py",
        ])
        .output()
        .unwrap();
    assert!(out.status.success());

    // Initially guard-missing has broken ref, while guard-utils is fresh (not stale)
    let (code, stdout, stderr) = mem_out(&repo, &["query", "--all"]);
    assert_eq!(code, 0, "{stdout}{stderr}");
    assert!(
        stdout.contains("[broken-ref]"),
        "must tag broken ref: {stdout}"
    );
    assert!(
        !stdout.contains("[modified-ref]"),
        "fresh note must not be modified: {stdout}"
    );

    // Now modify utils.py to bump mtime > created_at
    std::thread::sleep(std::time::Duration::from_millis(1100));
    write(&repo, "utils.py", &format!("{UTILS}\n# modified\n"));
    build(&repo);

    let (code, stdout, stderr) = mem_out(&repo, &["query", "--all"]);
    assert_eq!(code, 0, "{stdout}{stderr}");
    assert!(
        stdout.contains("[modified-ref]"),
        "must tag modified ref: {stdout}"
    );
    assert!(
        stdout.contains("[broken-ref]"),
        "must still tag broken ref: {stdout}"
    );

    // --stale filters exclusively to stale notes and doctor summarizes counts
    let (code, stale_out, stderr) = mem_out(&repo, &["query", "--stale"]);
    assert_eq!(code, 0, "{stale_out}{stderr}");
    assert!(stale_out.contains("guard-utils"), "{stale_out}");
    assert!(stale_out.contains("guard-missing"), "{stale_out}");

    let doc = eg(&repo).arg("doctor").output().unwrap();
    assert_eq!(doc.status.code(), Some(0));
    let doc_out = String::from_utf8_lossy(&doc.stdout);
    assert!(
        doc_out.contains("2 stale refs (1 broken, 1 modified — run eg mem query --stale)"),
        "{doc_out}"
    );

    // Touch guard-utils and verify it drops out of --stale; clean repo returns exit 1
    let (tcode, _, terr) = mem_out(&repo, &["touch", "guard-utils"]);
    assert_eq!(tcode, 0, "{terr}");
    let (code2, stale_out2, _) = mem_out(&repo, &["query", "--stale"]);
    assert_eq!(code2, 0);
    assert!(!stale_out2.contains("guard-utils"), "{stale_out2}");
    assert!(stale_out2.contains("guard-missing"), "{stale_out2}");

    let (dcode, _, derr) = mem_out(&repo, &["delete", "guard-missing"]);
    assert_eq!(dcode, 0, "{derr}");
    let (code3, _, err3) = mem_out(&repo, &["query", "--stale"]);
    assert_eq!(code3, 1);
    assert!(err3.contains("no stale memory notes found"), "{err3}");
}
