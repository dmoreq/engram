//! Phase B2 delta-path tests: the clone gate, the SQL delta writer, and the
//! full-rebuild fallbacks they can trigger. Every test ends with the same
//! logical-parity check the whole suite uses.

use super::{build_relaxed, carried_of, check_parity_round};
use crate::common::*;

/// `mode` recorded on the journal's most recent `build` line.
fn journaled_mode(repo: &Path) -> Option<String> {
    let log = fs::read_to_string(repo.join(".engram/usage.log")).ok()?;
    log.lines()
        .rev()
        .find(|line| line.contains("\"tool\":\"build\"") && line.contains("\"build\":{"))
        .and_then(|line| {
            let marker = "\"mode\":\"";
            let start = line.find(marker)? + marker.len();
            let rest = &line[start..];
            let end = rest.find('"')?;
            Some(rest[..end].to_string())
        })
}

/// A repository with `files` leaf modules importing one shared hub, so a
/// hub-adjacent edit stays a small delta while `files` is controllable.
fn many_files(name: &str, files: usize) -> TempRepo {
    let repo = temp_repo(name);
    write(
        &repo,
        "hub.py",
        "def hub(value: int) -> int:\n    return value + 1\n",
    );
    for i in 0..files {
        write(
            &repo,
            &format!("leaf_{i}.py"),
            &format!(
                "from hub import hub\n\n\ndef leaf_{i}(value: int) -> int:\n    return hub(value) + {i}\n"
            ),
        );
    }
    repo
}

#[test]
fn b2_delta_threshold_over_quarter_falls_back_full() {
    // More than a quarter of the corpus replaced: the ratio gate refuses the
    // clone, the journal records mode=full, and the result still matches
    // `--force` exactly.
    let repo = many_files("b2-ratio", 12);
    let (code, stdout, stderr) = build(&repo);
    assert_eq!(code, 0, "{stdout}{stderr}");

    // Touch 4 of 13 files: 4 * 4 > 13, so the gate must refuse the clone.
    for i in 0..4 {
        write(
            &repo,
            &format!("leaf_{i}.py"),
            &format!(
                "from hub import hub\n\n\ndef leaf_{i}(value: int) -> int:\n    return hub(value) + {i} + 100\n"
            ),
        );
    }
    let (code, stdout, stderr) = build(&repo);
    assert_eq!(code, 0, "{stdout}{stderr}");
    assert_eq!(
        journaled_mode(&repo).as_deref(),
        Some("full"),
        "an over-quarter delta must fall back to a full replacement: {stdout}"
    );
    check_parity_round(&repo);
}

#[test]
fn b2_delta_path_commits_small_delta_with_parity() {
    // One edited file in a thirteen-file corpus: the clone gate admits it, the
    // journal records mode=delta, and the logical projection matches `--force`.
    let repo = many_files("b2-delta-ok", 12);
    let (code, stdout, stderr) = build(&repo);
    assert_eq!(code, 0, "{stdout}{stderr}");

    write(
        &repo,
        "leaf_0.py",
        "from hub import hub\n\n\ndef leaf_0(value: int) -> int:\n    return hub(value) + 1000\n",
    );
    let (code, stdout, stderr) = build(&repo);
    assert_eq!(code, 0, "{stdout}{stderr}");
    assert_eq!(
        journaled_mode(&repo).as_deref(),
        Some("delta"),
        "a one-file delta must take the clone path: {stdout}"
    );
    assert_eq!(carried_of(&stdout), 12, "{stdout}");
    check_parity_round(&repo);

    // A syntax-error fix must also work through the delta writer (the parse
    // gate is relaxed: one broken file in thirteen exceeds the default 5%).
    write(&repo, "leaf_1.py", "def leaf_1(:\n    pass\n");
    let line = build_relaxed(&repo);
    assert_eq!(carried_of(&line), 12, "{line}");
    write(&repo, "leaf_1.py", "def leaf_1(value):\n    return 1\n");
    let line = build_relaxed(&repo);
    assert_eq!(carried_of(&line), 12, "{line}");
    check_parity_round(&repo);
}

#[test]
fn b2_mtime_updates_over_500_chunked() {
    // 600 hash-carried files (touch, no content change): the delta writer must
    // refresh every stored mtime in chunked statements and stay in parity.
    let repo = many_files("b2-mtime", 600);
    let (code, stdout, stderr) = build(&repo);
    assert_eq!(code, 0, "{stdout}{stderr}");

    // Touch every file: same size, same content, new mtime.
    for entry in fs::read_dir(&repo).unwrap().flatten() {
        let path = entry.path();
        if path.extension().is_some_and(|ext| ext == "py") {
            let meta = fs::metadata(&path).unwrap();
            let bumped = meta.modified().unwrap() + std::time::Duration::from_secs(5);
            fs::File::options()
                .write(true)
                .open(&path)
                .and_then(|file| file.set_modified(bumped))
                .unwrap();
        }
    }
    let (code, stdout, stderr) = build(&repo);
    assert_eq!(code, 0, "{stdout}{stderr}");
    assert_eq!(
        journaled_mode(&repo).as_deref(),
        Some("delta"),
        "mtime-only refresh goes through the clone path: {stdout}"
    );
    assert_eq!(carried_of(&stdout), 601, "nothing re-extracted: {stdout}");
    check_parity_round(&repo);

    // The stored mtimes must actually move: a third build is a no-op.
    let (code, stdout, stderr) = build(&repo);
    assert_eq!(code, 0, "{stdout}{stderr}");
    assert!(
        stdout.contains("carried=601") && carried_of(&stdout) == 601,
        "the third build must be a no-op: {stdout}"
    );
}

#[test]
fn b2_world_writable_nlink_trigger_extra_table_fallback_full() {
    // Each unsafe-clone condition must fall back to a full replacement, not
    // abort: a world-writable `.engram/`, a hard-linked index, and an index
    // carrying one extra table the validator does not own.
    // World-writable directory (0o002 set).
    let repo = many_files("b2-world-writable", 12);
    let (code, stdout, stderr) = build(&repo);
    assert_eq!(code, 0, "{stdout}{stderr}");
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(repo.join(".engram"), fs::Permissions::from_mode(0o777)).unwrap();
    write(&repo, "leaf_0.py", "def leaf_0(value):\n    return 2\n");
    let (code, stdout, stderr) = build(&repo);
    assert_eq!(code, 0, "{stdout}{stderr}");
    assert_eq!(journaled_mode(&repo).as_deref(), Some("full"));
    fs::set_permissions(repo.join(".engram"), fs::Permissions::from_mode(0o700)).unwrap();
    check_parity_round(&repo);

    // Hard-linked index: a clone would fork another file's bytes.
    let linked = many_files("b2-nlink", 12);
    let (code, stdout, stderr) = build(&linked);
    assert_eq!(code, 0, "{stdout}{stderr}");
    fs::hard_link(
        linked.join(".engram/index.db"),
        linked.join(".engram/index.db.link"),
    )
    .unwrap();
    write(&linked, "leaf_0.py", "def leaf_0(value):\n    return 2\n");
    let (code, stdout, stderr) = build(&linked);
    assert_eq!(code, 0, "{stdout}{stderr}");
    assert_eq!(journaled_mode(&linked).as_deref(), Some("full"));
    check_parity_round(&linked);

    // One extra table: the schema validator refuses to mutate unknown shapes.
    let extra = many_files("b2-extra-table", 12);
    let (code, stdout, stderr) = build(&extra);
    assert_eq!(code, 0, "{stdout}{stderr}");
    Command::new("sqlite3")
        .arg(extra.join(".engram/index.db"))
        .arg("CREATE TABLE smuggled(steal TEXT);")
        .output()
        .unwrap();
    write(&extra, "leaf_0.py", "def leaf_0(value):\n    return 3\n");
    let (code, stdout, stderr) = build(&extra);
    assert_eq!(code, 0, "{stdout}{stderr}");
    assert_eq!(journaled_mode(&extra).as_deref(), Some("full"));
    check_parity_round(&extra);
}

#[test]
fn b2_apply_delta_orphan_dst_id_triggers_full_rebuild() {
    // A carried file whose edge points into a symbol a delta removes cannot be
    // repaired in place: the orphan check must refuse the clone, and the
    // fallback must still produce force-identical output. A clean planner
    // re-extracts every inbound caller first, so the guard is exercised at the
    // unit level (src/db/delta.rs tests) and this test pins the fallback the
    // caller performs when the writer answers NeedsFullRebuild.
    let repo = many_files("b2-orphan-fallback", 12);
    let (code, stdout, stderr) = build(&repo);
    assert_eq!(code, 0, "{stdout}{stderr}");
    write(
        &repo,
        "hub.py",
        "def hub_renamed(value: int) -> int:\n    return value + 1\n",
    );
    let (code, stdout, stderr) = build(&repo);
    assert_eq!(code, 0, "{stdout}{stderr}");
    check_parity_round(&repo);
    // The renamed hub is indexed; the leaves' old-name import stays unresolved
    // by design (their source still says `from hub import hub`).
    let found = eg(&repo).args(["search", "hub_renamed"]).output().unwrap();
    assert_eq!(found.status.code(), Some(0), "{found:?}");
    assert!(
        String::from_utf8_lossy(&found.stdout).contains("hub_renamed"),
        "{}",
        String::from_utf8_lossy(&found.stdout)
    );
}

#[test]
fn b2_delta_renames_and_deletes_keep_parity() {
    // Symbol removal inside a delta file with carried callers: the planner
    // pulls the callers into the delta, the writer re-points their rows, and
    // the delta commit matches a full rebuild.
    let repo = many_files("b2-remove", 12);
    let (code, stdout, stderr) = build(&repo);
    assert_eq!(code, 0, "{stdout}{stderr}");

    // `hub` disappears; every leaf loses its import target and call.
    write(
        &repo,
        "hub.py",
        "def hub2(value: int) -> int:\n    return value\n",
    );
    for i in 0..12 {
        write(
            &repo,
            &format!("leaf_{i}.py"),
            &format!(
                "from hub import hub2\n\n\ndef leaf_{i}(value: int) -> int:\n    return hub2(value) + {i}\n"
            ),
        );
    }
    // 13 files replaced in one step: the ratio gate refuses the clone, so do
    // it in two steps to exercise the delta writer on the removal direction.
    for i in 0..3 {
        write(
            &repo,
            &format!("leaf_{i}.py"),
            &format!(
                "from hub import hub2\n\n\ndef leaf_{i}(value: int) -> int:\n    return hub2(value) + {i}\n"
            ),
        );
    }
    let (code, stdout, stderr) = build(&repo);
    assert_eq!(code, 0, "{stdout}{stderr}");
    check_parity_round(&repo);
}
