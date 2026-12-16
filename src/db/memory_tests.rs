//! `db` unit tests (split by area; fs mutations go through `test_support`).

use super::test_support::remove_tree;
use super::*;

pub(super) fn note<'a>(key: &'a str, body: &'a str, kind: &'a str) -> MemNoteInput<'a> {
    MemNoteInput {
        key,
        kind,
        tags: "",
        refs: "",
        ref_records: &[],
        session: "",
        body,
        source: "cli",
        created_at: None,
        updated_at: None,
        initial_rev: None,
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

    let current = memory_current_rows(&conn, &MemFilter { kind: None, now }, None).unwrap();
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

#[test]
fn memory_current_rows_matches_is_current_predicate() {
    let root = temp_root("mem-current-predicate");
    let mut conn = open_memory_store(&root).unwrap();
    let now = unix_now();
    memory_write(&mut conn, &note("d1", "durable body", "fact"), now).unwrap();
    memory_write(&mut conn, &note("d2", "gotcha body", "gotcha"), now).unwrap();
    memory_write(&mut conn, &note("d3", "old rev", "decision"), now).unwrap();
    memory_write(&mut conn, &note("d3", "new rev", "decision"), now).unwrap();

    let all_rows: Vec<MemRow> = {
        let mut stmt = conn
            .prepare(&format!("SELECT {MEM_ROW_SQL} FROM memories"))
            .unwrap();
        stmt.query_map([], mem_row)
            .unwrap()
            .collect::<std::result::Result<Vec<_>, _>>()
            .unwrap()
    };
    assert_eq!(all_rows.len(), 3);
    for kind in [
        None,
        Some(crate::memory::MemKind::Fact),
        Some(crate::memory::MemKind::Decision),
    ] {
        let filter = MemFilter { kind, now };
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
        assert_eq!(got, expected, "kind={kind:?}");
    }
    drop(conn);
    remove_tree(&root);
}

#[test]
fn touch_and_overlap_queries_work_on_v6_schema() {
    let root = temp_root("mem-v6-touch-overlap");
    let mut conn = open_memory_store(&root).unwrap();
    let rec = MemoryRefRecord {
        ref_raw: "src/lib.rs".into(),
        file_path: "src/lib.rs".into(),
        symbol_name: String::new(),
        anchor_hash: 42,
    };
    let mut n1 = note("k1", "first", "directive");
    n1.tags = "rust always";
    n1.refs = "src/lib.rs";
    n1.ref_records = std::slice::from_ref(&rec);
    memory_write(&mut conn, &n1, 100).unwrap();

    let mut n2 = note("k2", "second", "directive");
    n2.tags = "rust";
    n2.refs = "src/lib.rs";
    n2.ref_records = std::slice::from_ref(&rec);
    memory_write(&mut conn, &n2, 200).unwrap();

    let rev = memory_touch_with_refs(&mut conn, "k1", 500, |_| vec![rec.clone()])
        .unwrap()
        .unwrap();
    assert_eq!(rev, 1);
    let (row, _) = memory_get(&conn, "k1").unwrap().unwrap();
    assert_eq!(row.updated_at, 100);
    assert_eq!(row.anchored_at, 500);

    let (count, keys) = overlapping_ref_keys(&conn, "k1", "src/lib.rs", 5).unwrap();
    assert_eq!(count, 1);
    assert_eq!(keys, vec!["k2"]);

    let dir_keys = overlapping_directive_keys(&conn, "k1", "rust", 5).unwrap();
    assert_eq!(dir_keys, vec!["k2"]);
    drop(conn);
    remove_tree(&root);
}
