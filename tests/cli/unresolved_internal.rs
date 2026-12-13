//! Integration tests: unresolved --internal view.

use super::common::*;

#[test]
fn unresolved_internal_filters_to_indexed_names() {
    use std::process::Command;

    let repo = temp_repo("unresolved-internal");
    write(
        &repo,
        "m.py",
        "def known():\n    return 1\n\ndef go():\n    return ghost()\n",
    );
    build(&repo);

    // Inject the resolver-gap case: a called name that does exist in the
    // index but never bound to a call edge.
    let db = repo.join(".engram/index.db");
    let sql = "INSERT INTO unresolved_calls(file_id, dst_name, kind, site_line) \
               SELECT id, 'known', 'call', 6 FROM files WHERE path = 'm.py';";
    let out = Command::new("sqlite3").arg(&db).arg(sql).output().unwrap();
    assert!(out.status.success(), "sqlite3 failed: {out:?}");

    // Off mode keeps both rows and tags only the indexed name.
    let out = eg(&repo).args(["unresolved", "--names"]).output().unwrap();
    assert_eq!(out.status.code(), Some(0));
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        stdout.contains("m.py:5 call ghost") && !stdout.contains("ghost [internal]"),
        "{stdout}"
    );
    assert!(stdout.contains("m.py:6 call known [internal]"), "{stdout}");

    // --internal keeps only the indexed name, in both views.
    let out = eg(&repo)
        .args(["unresolved", "--names", "--internal"])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(0));
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(stdout.contains("eg: unresolved=1 rows"), "{stdout}");
    assert!(stdout.contains("known [internal]"), "{stdout}");
    assert!(!stdout.contains("ghost"), "{stdout}");

    let out = eg(&repo)
        .args(["unresolved", "--internal"])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(0));
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(stdout.contains("1 distinct names (internal=1)"), "{stdout}");
    assert!(stdout.contains("known n=1 [internal]"), "{stdout}");
    assert!(!stdout.contains("ghost"), "{stdout}");
}
