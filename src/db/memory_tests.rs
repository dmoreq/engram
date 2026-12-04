//! `db` unit tests (split by area; fs mutations go through `test_support`).

use super::test_support::remove_tree;
use super::*;

pub(super) fn note<'a>(key: &'a str, body: &'a str, kind: &'a str) -> MemNoteInput<'a> {
    MemNoteInput {
        key,
        kind,
        tags: "",
        refs: "",
        scope: "durable",
        session: "",
        body,
        source: "cli",
        expires_at: 0,
        created_at: None,
        supersedes: None,
        touch: false,
    }
}

#[test]
fn memories_fts_is_pure_function_of_memories() {
    let root = temp_root("mem-purity");
    let mut conn = open_memory_store(&root).unwrap();
    let now = unix_now();
    memory_write(&mut conn, &note("k1", "first body text", "fact"), now).unwrap();
    memory_write(&mut conn, &note("k1", "second body", "fact"), now).unwrap();
    memory_write(&mut conn, &note("k2", "other note", "gotcha"), now).unwrap();
    memory_write(&mut conn, &note("k2", "other note", "gotcha"), now).unwrap(); // duplicate no-op
    memory_delete(&mut conn, "k2").unwrap();

    // Rebuild the derived FTS from the authoritative table and compare.
    let current = memory_current_rows(
        &conn,
        &MemFilter {
            kind: None,
            scope: None,
            now,
            include_superseded: false,
            window: crate::memory::TimeWindow::default(),
        },
        None,
    )
    .unwrap();
    let mut fts: Vec<(i64, String)> = {
        let mut stmt = conn
            .prepare("SELECT rowid, text FROM memories_fts ORDER BY rowid")
            .unwrap();
        stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
            .unwrap()
            .collect::<std::result::Result<Vec<_>, _>>()
            .unwrap()
    };
    fts.sort();
    let mut expected_fts: Vec<(i64, String)> = current
        .iter()
        .map(|row| {
            (
                row.id,
                crate::memory::mem_fts_text(&row.key, &row.tags, &row.body),
            )
        })
        .collect();
    expected_fts.sort();
    assert_eq!(
        fts, expected_fts,
        "memories_fts must be a pure function of memories"
    );
    drop(conn);
    remove_tree(&root);
}

/// The predicate-matrix fixture: one store holding a durable note, an
/// expired note, a future-expiry note, and a superseded revision pair.
fn current_rows_fixture() -> (PathBuf, Connection, i64, Vec<MemRow>) {
    let root = temp_root("mem-current-predicate");
    let mut conn = open_memory_store(&root).unwrap();
    let now = unix_now();
    memory_write(&mut conn, &note("d1", "durable body", "fact"), now).unwrap();
    let mut expired = note("d2", "stale body", "fact");
    expired.expires_at = now - 10;
    memory_write(&mut conn, &expired, now).unwrap();
    let mut expiring_soon = note("d3", "later body", "gotcha");
    expiring_soon.expires_at = now + 3600;
    memory_write(&mut conn, &expiring_soon, now).unwrap();
    memory_write(&mut conn, &note("d4", "old rev", "decision"), now).unwrap();
    memory_write(&mut conn, &note("d4", "new rev", "decision"), now).unwrap();

    let all_rows: Vec<MemRow> = {
        let mut stmt = conn
            .prepare(&format!("SELECT {MEM_ROW_SQL} FROM memories"))
            .unwrap();
        stmt.query_map([], mem_row)
            .unwrap()
            .collect::<std::result::Result<Vec<_>, _>>()
            .unwrap()
    };
    (root, conn, now, all_rows)
}

#[test]
fn memory_current_rows_matches_is_current_predicate() {
    // The `--all` SQL filter and the ranked resolver's Rust predicate must
    // stay row-by-row equal across every filter combination, or the two
    // query modes drift on expiry/supersession semantics.
    let (root, conn, now, all_rows) = current_rows_fixture();
    // The fixture must actually contain the superseded and expired rows
    // the filter combinations below exist to distinguish.
    assert!(all_rows.iter().any(|r| r.superseded_by.is_some()));
    assert!(all_rows
        .iter()
        .any(|r| r.expires_at != 0 && r.expires_at <= now));
    for include_superseded in [false, true] {
        for kind in [
            None,
            Some(crate::memory::MemKind::Fact),
            Some(crate::memory::MemKind::Decision),
        ] {
            // Session plays the old "project" role: a scope with no rows in
            // this fixture, so the all-empty column still gets exercised.
            for scope in [
                None,
                Some(crate::memory::MemScope::Durable),
                Some(crate::memory::MemScope::Session),
            ] {
                let filter = MemFilter {
                    kind,
                    scope,
                    now,
                    include_superseded,
                    window: crate::memory::TimeWindow::default(),
                };
                let mut expected: Vec<i64> = all_rows
                    .iter()
                    .filter(|row| memory_row_is_current(row, &filter))
                    .map(|row| row.id)
                    .collect();
                expected.sort();
                let mut got: Vec<i64> = memory_current_rows(&conn, &filter, None)
                    .unwrap()
                    .iter()
                    .map(|row| row.id)
                    .collect();
                got.sort();
                assert_eq!(
                    got, expected,
                    "kind={kind:?} scope={scope:?} include_superseded={include_superseded}"
                );
            }
        }
    }
    drop(conn);
    remove_tree(&root);
}
