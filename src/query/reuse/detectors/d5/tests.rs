use rusqlite::Connection;

use super::load::load_call_pairs_for_ids;

#[test]
fn load_call_pairs_batches_over_500_targets() {
    let conn = Connection::open_in_memory().unwrap();
    conn.execute_batch(
        "CREATE TABLE edges (src_id INTEGER NOT NULL, dst_id INTEGER, kind TEXT NOT NULL);",
    )
    .unwrap();
    // Insert edges spanning chunk boundaries (IDs 1..=550, chunk size 500).
    conn.execute_batch(
        "INSERT INTO edges VALUES (1, 900, 'calls');
         INSERT INTO edges VALUES (901, 250, 'calls');
         INSERT INTO edges VALUES (540, 902, 'calls');
         INSERT INTO edges VALUES (903, 550, 'calls');
         INSERT INTO edges VALUES (540, 904, 'imports');
         INSERT INTO edges VALUES (905, 906, 'calls');",
    )
    .unwrap();
    let ids: Vec<i64> = (1..=550).collect();
    let pairs = load_call_pairs_for_ids(&conn, &ids);
    assert!(pairs.contains(&(1, 900)));
    assert!(pairs.contains(&(901, 250)));
    assert!(pairs.contains(&(540, 902)));
    assert!(pairs.contains(&(903, 550)));
    assert!(!pairs.contains(&(540, 904)));
    assert!(!pairs.contains(&(905, 906)));
    assert_eq!(pairs.len(), 4);
}
