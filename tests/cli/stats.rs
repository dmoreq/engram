//! Integration tests: stats section.

use super::common::*;

#[test]
fn stats_path_scopes_counts() {
    // `--path` scopes every counter; the global line keeps its byte shape
    // (no `scope=` segment), and a scope with no indexed files is a
    // no-results, not an empty success line.
    let repo = temp_repo("stats-scope");
    write(
        &repo,
        "a.py",
        "def a1():\n    return a2()\n\ndef a2():\n    return 1\n",
    );
    write(
        &repo,
        "sub/c.py",
        "def c1():\n    return c2()\n\ndef c2():\n    return 1\n",
    );
    write(&repo, "sub/e.py", "def e1():\n    return 1\n");
    build(&repo);

    let out = eg(&repo).args(["stats"]).output().unwrap();
    assert_eq!(out.status.code(), Some(0));
    let global = String::from_utf8_lossy(&out.stdout).into_owned();
    assert!(
        global.starts_with("eg stats: files=3 symbols=8 edges="),
        "global stats: {global}"
    );
    assert!(
        !global.contains("scope="),
        "global stats must not carry a scope: {global}"
    );

    let out = eg(&repo).args(["stats", "--path", "sub"]).output().unwrap();
    assert_eq!(out.status.code(), Some(0));
    let scoped = String::from_utf8_lossy(&out.stdout).into_owned();
    assert!(
        scoped.starts_with("eg stats: scope=sub files=2 symbols=5 edges="),
        "scoped stats: {scoped}"
    );
    assert!(
        scoped.contains(" parse_errors=0 unresolved=0 "),
        "scoped stats: {scoped}"
    );

    // Trailing-slash and ./-prefixed spellings normalize to the same scope.
    let out = eg(&repo)
        .args(["stats", "--path", "./sub/"])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(0));
    assert_eq!(
        String::from_utf8_lossy(&out.stdout),
        scoped,
        "./sub/ must normalize to sub"
    );

    // Scoped totals shrink with the scope on this fixture. Edge-kind totals
    // are not pinned: new kinds extend both lines.
    let field = |line: &str, key: &str| -> i64 {
        let start = line.find(&format!("{key}=")).unwrap() + key.len() + 1;
        line[start..]
            .chars()
            .take_while(char::is_ascii_digit)
            .collect::<String>()
            .parse()
            .unwrap()
    };
    assert!(
        field(&scoped, "calls") < field(&global, "calls"),
        "{scoped} vs {global}"
    );
    assert!(
        field(&scoped, "edges") < field(&global, "edges"),
        "{scoped} vs {global}"
    );

    let out = eg(&repo)
        .args(["stats", "--path", "nope"])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(1));
    assert_eq!(String::from_utf8_lossy(&out.stdout), "");
    assert_eq!(
        String::from_utf8_lossy(&out.stderr),
        "eg: no-results: no indexed files in 'nope'\n"
    );

    let out = eg(&repo).args(["stats", "--path", "."]).output().unwrap();
    assert_eq!(out.status.code(), Some(2));
    assert!(
        String::from_utf8_lossy(&out.stderr).contains("invalid scope '.'"),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
}

#[test]
fn partial_secondary_index_rebuilds_fresh() {
    let repo = fixture("partial-index");
    build(&repo);
    let idx = repo.join(".engram/index.db");
    let status = std::process::Command::new("sqlite3")
        .args([
            idx.to_string_lossy().as_ref(),
            "DROP INDEX symbols_file_path;",
        ])
        .output()
        .unwrap();
    assert!(
        status.status.success(),
        "sqlite3 demotion failed (fixture-only tool)"
    );
    let (code, stdout, stderr) = build(&repo);
    assert_eq!(
        code, 0,
        "rebuild over partial index failed: {stdout}{stderr}"
    );
}

#[test]
fn partial_v7_file_path_column_rebuilds_fresh() {
    let repo = fixture("partial-file-path");
    build(&repo);
    let idx = repo.join(".engram/index.db");
    let status = std::process::Command::new("sqlite3")
        .args([
            idx.to_string_lossy().as_ref(),
            "DROP INDEX symbols_file_path;
             ALTER TABLE symbols DROP COLUMN file_path;",
        ])
        .output()
        .unwrap();
    assert!(
        status.status.success(),
        "sqlite3 demotion failed (fixture-only tool)"
    );
    let (code, stdout, stderr) = build(&repo);
    assert_eq!(
        code, 0,
        "rebuild over missing file_path failed: {stdout}{stderr}"
    );
    let out = eg(&repo).args(["search", "normalize"]).output().unwrap();
    assert_eq!(out.status.code(), Some(0));
    assert!(
        String::from_utf8_lossy(&out.stdout).contains("utils.py"),
        "fresh index lost symbols after v12 rebuild"
    );
}

#[test]
fn old_version_database_rebuilds_to_v13() {
    // A v6 user_version disables the fast path; build rewrites the index at
    // the current schema version instead of carrying v6 rows.
    let repo = fixture("v6-to-v8");
    build(&repo);
    let idx = repo.join(".engram/index.db");
    let status = std::process::Command::new("sqlite3")
        .args([idx.to_string_lossy().as_ref(), "PRAGMA user_version = 6;"])
        .output()
        .unwrap();
    assert!(status.status.success(), "sqlite3 version demotion failed");
    let out = eg(&repo).args(["stats"]).output().unwrap();
    assert_eq!(out.status.code(), Some(5), "v6 query open must exit 5");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.contains("schema v6, binary expects v13 — run eg build"),
        "{stderr}"
    );
    let (code, stdout, stderr) = build(&repo);
    assert_eq!(code, 0, "v6 rebuild failed: {stdout}{stderr}");
    let out = std::process::Command::new("sqlite3")
        .args([idx.to_string_lossy().as_ref(), "PRAGMA user_version;"])
        .output()
        .unwrap();
    assert_eq!(
        String::from_utf8_lossy(&out.stdout).trim(),
        "13",
        "build did not stamp v13"
    );
}

#[test]
fn partial_v10_index_rebuilds_fresh() {
    let repo = fixture("partial-v4");
    build(&repo);
    let idx = repo.join(".engram/index.db");
    let status = std::process::Command::new("sqlite3")
        .args([
            idx.to_string_lossy().as_ref(),
            "ALTER TABLE symbols DROP COLUMN signature;",
        ])
        .output()
        .unwrap();
    assert!(
        status.status.success(),
        "sqlite3 demotion failed (fixture-only tool)"
    );
    let (code, stdout, stderr) = build(&repo);
    assert_eq!(
        code, 0,
        "rebuild over partial index failed: {stdout}{stderr}"
    );
    assert!(!stderr.contains("signature"), "{stdout}{stderr}");
}
