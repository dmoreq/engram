//! `db` unit tests (split by area; fs mutations go through `test_support`).

use super::memory_tests::note;
use super::test_support::remove_tree;
use super::*;

#[test]
fn gc_retention_clock_is_superseded_at_not_created_at() {
    let root = temp_root("mem-gc-retention");
    let mut conn = open_memory_store(&root).unwrap();
    let now = unix_now();
    let day: i64 = 86_400;
    memory_write(
        &mut conn,
        &note("old-key", "v1 body", "fact"),
        now - 40 * day,
    )
    .unwrap();
    memory_write(&mut conn, &note("old-key", "v2 body", "fact"), now - day).unwrap();
    memory_write(
        &mut conn,
        &note("ancient-key", "v1 body", "fact"),
        now - 32 * day,
    )
    .unwrap();
    memory_write(
        &mut conn,
        &note("ancient-key", "v2 body", "fact"),
        now - 31 * day,
    )
    .unwrap();

    let (_, removed_superseded, durable) = memory_gc(&mut conn, now).unwrap();
    assert_eq!(removed_superseded, 1);
    assert_eq!(durable, 2);
    let (row, revs) = memory_get(&conn, "old-key").unwrap().unwrap();
    assert_eq!((row.rev, revs), (2, 2));
    drop(conn);
    remove_tree(&root);
}

#[cfg(unix)]
#[test]
fn global_store_is_owner_only() {
    use std::os::unix::fs::PermissionsExt;
    let tmp = temp_root("global-mem-modes");
    let prev = std::env::var("ENGRAM_GLOBAL_DIR").ok();
    std::env::set_var("ENGRAM_GLOBAL_DIR", &tmp);

    let conn = open_global_memory_store().unwrap();
    drop(conn);
    let dir_mode = std::fs::metadata(&tmp).unwrap().permissions().mode() & 0o777;
    assert_eq!(dir_mode, 0o700);
    let file_mode = std::fs::metadata(tmp.join("memory.db"))
        .unwrap()
        .permissions()
        .mode()
        & 0o777;
    assert_eq!(file_mode, 0o600);

    if let Some(val) = prev {
        std::env::set_var("ENGRAM_GLOBAL_DIR", val);
    } else {
        std::env::remove_var("ENGRAM_GLOBAL_DIR");
    }
    remove_tree(&tmp);
}
