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

#[test]
fn sibling_veto_blocks_distinct_roles_and_preserves_true_clones() {
    use super::super::super::guards::LangFamily;
    use super::{sibling_veto::veto_d5_pair, EmbeddedSymbol, TargetSymbol};
    use std::collections::{HashMap, HashSet};

    let mk_target = |id: i64, qn: &str, file: &str| TargetSymbol {
        id,
        qualname: qn.to_string(),
        file_id: 1,
        file_path: file.to_string(),
        line_start: 1,
        line_end: 20,
        signature: "def f(t) -> bool".to_string(),
        inbound_callers: 0,
        pagerank_q: 0,
        lang_family: LangFamily::Python,
        lang_name: "python".to_string(),
        model_stamp: "m".to_string(),
        threshold: 0.52,
    };
    let mk_emb = |id: i64, qn: &str, file: &str| EmbeddedSymbol {
        id,
        qualname: qn.to_string(),
        file_id: 2,
        file_path: file.to_string(),
        line_start: 1,
        line_end: 20,
        signature: "def g(t) -> bool".to_string(),
        inbound_callers: 1,
        pagerank_q: 10,
        lang: "python".to_string(),
        model_stamp: "m".to_string(),
        body_hash: 1,
        vec: Vec::new(),
    };

    let callers = HashMap::from([
        (10i64, HashSet::from([100i64])),
        (20i64, HashSet::from([100i64])),
    ]);
    // 1. Disjoint domain family (sequence vs set) is vetoed.
    assert!(veto_d5_pair(
        &mk_target(1, "probe.is_mutable_sequence", "a_probe.py"),
        &mk_emb(
            2,
            "src.cattrs._compat.is_mutable_set",
            "src/cattrs/_compat.py"
        ),
        "def is_mutable_sequence(t): return True",
        "def is_mutable_set(t): return True",
        &HashMap::new(),
    ));
    // 2. Co-branch siblings with shared dispatcher are vetoed.
    assert!(veto_d5_pair(
        &mk_target(10, "src.cattrs.a.handle_alpha", "src/cattrs/a.py"),
        &mk_emb(20, "src.cattrs.b.handle_beta", "src/cattrs/b.py"),
        "def handle_alpha(x): return x + 1",
        "def handle_beta(x): return x + 2",
        &callers,
    ));
    // 3. Unresolved composition (deep_copy_with calling copy_with) is vetoed.
    assert!(veto_d5_pair(
        &mk_target(3, "probe.deep_copy_with", "a_probe.py"),
        &mk_emb(4, "src.cattrs._compat.copy_with", "src/cattrs/_compat.py"),
        "def deep_copy_with(t):\n    return copy_with(t, [])",
        "def copy_with(t, a):\n    return t",
        &HashMap::new(),
    ));
    // 4. True renamed clone is NOT vetoed.
    assert!(!veto_d5_pair(
        &mk_target(5, "probe.is_mutable_sequence", "a_probe.py"),
        &mk_emb(
            6,
            "src.cattrs._compat.is_mutable_sequence",
            "src/cattrs/_compat.py"
        ),
        "def is_mutable_sequence(t_n0):\n    return isinstance(t_n0, list)",
        "def is_mutable_sequence(t):\n    return isinstance(t, list)",
        &HashMap::new(),
    ));
}
