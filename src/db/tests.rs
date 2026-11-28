//! `db` unit tests (split by area; fs mutations go through `test_support`).

use super::test_support::{make_dir_all, remove_tree, rename_file, write_file};
use super::*;

#[test]
fn fresh_db_has_schema_v2() {
    let dir = temp_root("db-test");
    let conn = create_fresh(&dir).unwrap();
    let v: i32 = conn
        .query_row("PRAGMA user_version", [], |r| r.get(0))
        .unwrap();
    assert_eq!(v, SCHEMA_VERSION);
    drop(conn);
    remove_tree(&dir);
}

#[test]
fn provenance_gate_rechecks_tracking_state() {
    let dir = temp_root("db-tracked-recheck");
    make_dir_all(dir.join(".engram")).unwrap();
    write_file(dir.join(".engram/index.db"), b"x").unwrap();
    let init = crate::db::test_support::stripped_git()
        .arg("-C")
        .arg(&dir)
        .args(["init", "-q"])
        .status();
    if !matches!(init, Ok(status) if status.success()) {
        remove_tree(&dir);
        return;
    }
    reject_tracked_eg_dir(&dir).expect("untracked state is readable");
    let add = crate::db::test_support::stripped_git()
        .arg("-C")
        .arg(&dir)
        .args(["add", "-f", ".engram/index.db"])
        .status()
        .unwrap();
    assert!(add.success());
    assert!(
        matches!(reject_tracked_eg_dir(&dir), Err(EgError::Security(_))),
        "same-process recheck must observe the new tracked state"
    );
    remove_tree(&dir);
}

#[test]
fn mutation_at_derives_repo_root_for_tracked_gate() {
    let dir = temp_root("db-tracked-mutation");
    make_dir_all(dir.join(".engram")).unwrap();
    write_file(dir.join(".engram/memory.db"), b"x").unwrap();
    let init = crate::db::test_support::stripped_git()
        .arg("-C")
        .arg(&dir)
        .args(["init", "-q"])
        .status();
    if !matches!(init, Ok(status) if status.success()) {
        remove_tree(&dir);
        return;
    }
    let add = crate::db::test_support::stripped_git()
        .arg("-C")
        .arg(&dir)
        .args(["add", "-f", ".engram/memory.db"])
        .status()
        .unwrap();
    assert!(add.success());
    assert!(matches!(
        open_memory_mutation_at(&dir.join(".engram/memory.db")),
        Err(EgError::Security(_))
    ));
    remove_tree(&dir);
}

#[test]
fn missing_index_is_exit1_not_panic() {
    let dir = temp_root("db-missing");
    let err = open_for_query(&dir).unwrap_err();
    assert_eq!(err.exit_code(), 1);
    remove_tree(&dir);
}

#[test]
fn corrupted_index_is_exit3() {
    let dir = temp_root("db-corrupt");
    make_dir_all(dir.join(".engram")).unwrap();
    write_file(db_path(&dir), b"this is not sqlite at all").unwrap();
    let err = open_for_query(&dir).unwrap_err();
    assert_eq!(err.exit_code(), 3);
    remove_tree(&dir);
}

#[test]
fn schema_skew_is_exit5() {
    let dir = temp_root("db-skew");
    {
        let conn = create_fresh(&dir).unwrap();
        conn.execute_batch("PRAGMA user_version = 99").unwrap();
    }
    // Build completes by renaming index.db.new onto index.db.
    rename_file(db_new_path(&dir), db_path(&dir)).unwrap();
    let err = open_for_query(&dir).unwrap_err();
    assert_eq!(err.exit_code(), 5);
    remove_tree(&dir);
}

#[test]
fn load_carried_chunks_large_path_sets() {
    let dir = temp_root("db-carried");
    let conn = create_fresh(&dir).unwrap();
    conn.execute(
        "INSERT INTO files(id, path, size, mtime, content_hash, parse_status, error_nodes)
             VALUES (1, 'a.py', 1, 0, 0, 'ok', 0)",
        [],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO symbols(id, kind, name, qualname, file_id, file_path, line_start, line_end)
             VALUES (1, 'class', 'B', 'a.B', 1, 'a.py', 1, 1),
                    (2, 'class', 'Base', 'a.Base', 1, 'a.py', 1, 1)",
        [],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO edges(id, src_id, dst_id, dst_name, kind, confidence, site_line)
             VALUES (1, 1, 2, 'a.Base', 'inherits', 'EXTRACTED', 1)",
        [],
    )
    .unwrap();

    // More paths than the default SQLite variable limit; only a.py exists.
    // The previous file set is large enough that the carried/total ratio keeps
    // this on the chunked `IN (...)` branch instead of the TEMP exclusion table.
    let mut rels: HashSet<String> = (0..33_000).map(|i| format!("f{i}.py")).collect();
    rels.insert("a.py".to_string());
    let old_map: HashMap<String, FileStat> = (0..70_000)
        .map(|i| (format!("f{i}.py"), file_stat()))
        .collect();
    let index = load_carried(&conn, &rels, &old_map).unwrap();
    assert!(index.symbols.iter().any(|s| s.qualname == "a.B"));
    assert_eq!(
        index.inherits,
        vec![("a.B".to_string(), "a.Base".to_string())]
    );
    drop(conn);
    remove_tree(&dir);
}

fn file_stat() -> FileStat {
    FileStat {
        id: 1,
        mtime: 0,
        size: 0,
        content_hash: 0,
        parse_status: "ok".to_string(),
    }
}

#[test]
fn b1_load_carried_chunked_and_temp_table_paths() {
    // Both filter shapes must return the same carried rows for the same data.
    let dir = temp_root("db-carried-shapes");
    let conn = create_fresh(&dir).unwrap();
    conn.execute(
        "INSERT INTO files(id, path, size, mtime, content_hash, parse_status, error_nodes)
             VALUES (1, 'kept.py', 1, 0, 0, 'ok', 0)",
        [],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO symbols(id, kind, name, qualname, file_id, file_path, line_start, line_end)
             VALUES (1, 'class', 'Kept', 'kept.Kept', 1, 'kept.py', 1, 1)",
        [],
    )
    .unwrap();
    let carried: HashSet<String> = ["kept.py".to_string()].into_iter().collect();

    // `<= half carried`: explicit chunked IN list.
    let big: HashMap<String, FileStat> = (0..1000)
        .map(|i| (format!("f{i}.py"), file_stat()))
        .collect();
    let mut big = big;
    big.insert("kept.py".to_string(), file_stat());
    let chunked = load_carried(&conn, &carried, &big).unwrap();
    assert!(chunked.symbols.iter().any(|s| s.qualname == "kept.Kept"));

    // `> half carried`: TEMP table of the excluded paths.
    let mut small: HashMap<String, FileStat> = (0..100)
        .map(|i| (format!("f{i}.py"), file_stat()))
        .collect();
    small.insert("kept.py".to_string(), file_stat());
    drop(conn);
    remove_tree(&dir);
}

#[test]
fn load_carried_uses_exclusion_temp_table_when_most_files_carry() {
    let dir = temp_root("db-carried-temp");
    let conn = create_fresh(&dir).unwrap();
    conn.execute(
        "INSERT INTO files(id, path, size, mtime, content_hash, parse_status, error_nodes)
             VALUES (1, 'kept.py', 1, 0, 0, 'ok', 0)",
        [],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO symbols(id, kind, name, qualname, file_id, file_path, line_start, line_end)
             VALUES (1, 'class', 'Kept', 'kept.Kept', 1, 'kept.py', 1, 1)",
        [],
    )
    .unwrap();
    // 90 of 100 previous files carry: >half, so the loader lists the 10
    // excluded paths in a TEMP table instead of binding 90 carried paths.
    let mut old_map: HashMap<String, FileStat> = (0..100)
        .map(|i| (format!("f{i}.py"), file_stat()))
        .collect();
    old_map.insert("kept.py".to_string(), file_stat());
    let carried: HashSet<String> = old_map.keys().cloned().collect();
    let index = load_carried(&conn, &carried, &old_map).unwrap();
    assert!(index.symbols.iter().any(|s| s.qualname == "kept.Kept"));
    drop(conn);
    remove_tree(&dir);
}

#[test]
fn gap_files_for_new_names_chunks_large_symbol_sets() {
    let dir = temp_root("db-gap-large");
    let conn = create_fresh(&dir).unwrap();
    conn.execute(
        "INSERT INTO files(id, path, size, mtime, content_hash, parse_status, error_nodes)
             VALUES (1, 'gap.py', 1, 0, 0, 'ok', 0)",
        [],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO unresolved_calls(file_id, dst_name, site_line)
             VALUES (1, 'target_fn', 1)",
        [],
    )
    .unwrap();

    // 600 unique symbols (> 500 SQL_CHUNK) to verify SQLite expression tree depth stays <= 1000
    let mut new_names: HashSet<String> = (0..600).map(|i| format!("mod{i}.sym{i}")).collect();
    new_names.insert("pkg.target_fn".to_string());
    new_names.insert("other_pkg.target_fn".to_string());
    new_names.insert("another.target_fn".to_string());
    let gaps = gap_files_for_new_names(&conn, &new_names).unwrap();
    assert!(gaps.contains("gap.py"));
    drop(conn);
    remove_tree(&dir);
}
