//! Integration tests: the lazy-build gate also refreshes a stale index.
//!
//! With `EG_AUTO_BUILD=1`, an answer that shows changed files, or a new source
//! file the index has not seen, is repaired by one incremental build and one
//! retry. Gate off must keep today's stale warning and not-indexed exit.

use super::common::*;

fn built_repo(name: &str) -> TempRepo {
    let repo = temp_repo(name);
    write(
        &repo,
        "app.py",
        "def hello():\n    return greet()\n\ndef greet():\n    return 1\n",
    );
    let out = eg(&repo).arg("build").output().unwrap();
    assert_eq!(out.status.code(), Some(0), "{out:?}");
    repo
}

fn run(repo: &Path, gate: bool, args: &[&str]) -> (i32, String, String) {
    let mut cmd = eg(repo);
    if gate {
        cmd.env("EG_AUTO_BUILD", "1");
    }
    let out = cmd.args(args).output().unwrap();
    (
        out.status.code().unwrap_or(-1),
        String::from_utf8_lossy(&out.stdout).into_owned(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
    )
}

const EDITED: &str = "def hello():\n    return greet()\n\ndef again():\n    return greet()\n\ndef greet():\n    return 1\n";

#[test]
fn stale_answer_without_gate_keeps_the_warning() {
    let repo = built_repo("refresh-off");
    write(&repo, "app.py", EDITED);
    let (code, stdout, stderr) = run(&repo, false, &["callers", "greet"]);
    let all = format!("{stdout}{stderr}");
    assert_eq!(code, 0, "{all}");
    assert!(all.contains("changed since build"), "{all}");
    assert!(
        !all.contains("again"),
        "stale index must not see the edit: {all}"
    );
}

#[test]
fn stale_answer_with_gate_refreshes_and_retries_once() {
    let repo = built_repo("refresh-on");
    write(&repo, "app.py", EDITED);
    let (code, stdout, stderr) = run(&repo, true, &["callers", "greet"]);
    let all = format!("{stdout}{stderr}");
    assert_eq!(code, 0, "{all}");
    assert!(!all.contains("changed since build"), "{all}");
    assert!(
        all.contains("app.py:5"),
        "refreshed index sees the new caller: {all}"
    );
}

#[test]
fn new_source_file_is_indexed_on_demand_only_with_the_gate() {
    let repo = built_repo("refresh-new-file");
    write(&repo, "extra.py", "def added():\n    return 2\n");
    let (code, _, stderr) = run(&repo, false, &["symbols", "extra.py"]);
    assert_eq!(code, 1, "gate off keeps the miss");
    assert!(stderr.contains("not indexed"), "{stderr}");

    let (code, stdout, stderr) = run(&repo, true, &["symbols", "extra.py"]);
    assert_eq!(code, 0, "{stderr}");
    assert!(stdout.contains("added"), "{stdout}");
}

#[test]
fn doctor_never_refreshes() {
    let repo = built_repo("refresh-doctor");
    write(&repo, "app.py", EDITED);
    let before = std::fs::metadata(repo.join(".engram/index.db"))
        .unwrap()
        .modified()
        .unwrap();
    let (code, _, _) = run(&repo, true, &["doctor"]);
    assert_eq!(code, 0);
    let after = std::fs::metadata(repo.join(".engram/index.db"))
        .unwrap()
        .modified()
        .unwrap();
    assert_eq!(before, after, "doctor must not mutate the index");
}

#[test]
fn skewed_index_rebuilds_only_when_gate_is_on() {
    let repo = built_repo("refresh-skew");
    let conn = rusqlite::Connection::open(repo.join(".engram/index.db")).unwrap();
    conn.execute_batch("PRAGMA user_version = 1;").unwrap();
    drop(conn);

    let (code, _, stderr) = run(&repo, false, &["callers", "greet"]);
    assert_eq!(code, 5, "gate off must preserve exit 5: {stderr}");

    let (code, stdout, stderr) = run(&repo, true, &["callers", "greet"]);
    assert_eq!(code, 0, "gate on must rebuild skewed index: {stderr}");
    assert!(stdout.contains("app.py:2"), "{stdout}");
}

#[test]
fn doctor_never_rebuilds_skewed_index() {
    let repo = built_repo("refresh-doctor-skew");
    let conn = rusqlite::Connection::open(repo.join(".engram/index.db")).unwrap();
    conn.execute_batch("PRAGMA user_version = 1;").unwrap();
    drop(conn);

    let (code, _, stderr) = run(&repo, true, &["doctor"]);
    assert_eq!(
        code, 5,
        "doctor must report skew without rebuilding: {stderr}"
    );
}
