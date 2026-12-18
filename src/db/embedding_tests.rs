//! Hardening tests for `open_for_query` and `upsert_symbol_embeddings`.

use super::*;

#[test]
fn query_has_busy_timeout_and_upsert_sets_trusted_schema_off() {
    let root = temp_root("db-embed-hardening");
    test_support::write_file(root.join("a.py"), b"def f():\n    return 1\n").unwrap();
    crate::build::run_build(Some(&root), false, 0.05).unwrap();
    let qconn = open_for_query(&root).unwrap();
    let timeout: i64 = qconn
        .query_row("PRAGMA busy_timeout", [], |r| r.get(0))
        .unwrap();
    assert!(timeout >= 500, "busy_timeout={timeout}");
    let sql = "SELECT id, line_start, line_end FROM symbols WHERE qualname = 'a.f'";
    let (id, ls, le): (i64, i64, i64) = qconn
        .query_row(sql, [], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
        .unwrap();
    drop(qconn);
    let rw = open_embeddings_rw(&db_path(&root)).unwrap();
    let trusted: i64 = rw
        .query_row("PRAGMA trusted_schema", [], |r| r.get(0))
        .unwrap();
    assert_eq!(trusted, 0, "trusted_schema must be OFF");
    drop(rw);
    let emb = SymbolEmbeddingRow {
        symbol_id: id,
        lang: "python".into(),
        model_stamp: "stub".into(),
        body_hash: 1,
        dim: 2,
        vec: vec![0u8; 4],
        search_vec: Vec::new(),
    };
    let row = VerifiedEmbeddingRow {
        row: emb,
        file_path: "a.py".into(),
        line_start: ls,
        line_end: le,
    };
    let res = upsert_symbol_embeddings(&root, None, &[row]).unwrap();
    assert_eq!(res, UpsertEmbeddingsOutcome::Written(1));
    test_support::remove_tree(&root);
}
