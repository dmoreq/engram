//! Integration tests for Phase 3 bidirectional Graph <-> Memory <-> Reuse synergy.

use super::common::*;

#[test]
fn graph_to_memory_one_hop_surfacing_on_context_and_callers() {
    let repo = temp_repo("cross-pillar-g2m");
    write(&repo, "leaf.py", "def leaf_op(x):\n    return x + 1\n");
    write(
        &repo,
        "mid.py",
        "from leaf import leaf_op\n\ndef mid_op(x):\n    return leaf_op(x)\n",
    );
    write(
        &repo,
        "top.py",
        "from mid import mid_op\n\ndef top_op(x):\n    return mid_op(x)\n",
    );
    let (c, _, e) = build(&repo);
    assert_eq!(c, 0, "{e}");

    // Baseline outputs with 0 memory notes must have zero extra bytes.
    let base_callers = eg(&repo).args(["callers", "mid_op"]).output().unwrap();
    assert_eq!(base_callers.status.code(), Some(0));

    // Anchor a gotcha on 1-hop callee `leaf.leaf_op`, plus a broken-ref note that must be skipped.
    let (c, _, e) = mem_out(
        &repo,
        &[
            "write",
            "leaf-gotcha",
            "--kind",
            "gotcha",
            "--refs",
            "leaf.py#leaf.leaf_op",
            "--body",
            "leaf_op overflows on negative inputs",
        ],
    );
    assert_eq!(c, 0, "{e}");
    let _ = mem_out(
        &repo,
        &[
            "write",
            "broken-leaf",
            "--kind",
            "gotcha",
            "--refs",
            "gone.py#gone_fn",
            "--body",
            "must never appear",
        ],
    );

    let ctx_out = String::from_utf8_lossy(
        &eg(&repo)
            .args(["context", "mid_op"])
            .output()
            .unwrap()
            .stdout,
    )
    .into_owned();
    assert!(ctx_out.contains("memory (1):"), "{ctx_out}");
    assert!(ctx_out.contains("leaf-gotcha"), "{ctx_out}");
    assert!(ctx_out.contains("(via callee leaf.leaf_op)"), "{ctx_out}");
    assert!(!ctx_out.contains("broken-leaf"), "{ctx_out}");

    let callers_out = String::from_utf8_lossy(
        &eg(&repo)
            .args(["callers", "mid_op"])
            .output()
            .unwrap()
            .stdout,
    )
    .into_owned();
    assert!(callers_out.contains("memory (1):"), "{callers_out}");
    assert!(callers_out.contains("leaf-gotcha"), "{callers_out}");
    assert!(
        callers_out.contains("(via callee leaf.leaf_op)"),
        "{callers_out}"
    );
    assert!(
        callers_out.len() > base_callers.stdout.len(),
        "callers should append 1-hop memory"
    );
}

#[test]
fn memory_to_graph_associative_query_and_missing_index_fallback() {
    let repo = temp_repo("cross-pillar-m2g");
    write(
        &repo,
        "alpha.py",
        "from beta import storage_commit\n\ndef orchestrate_sync(item):\n    return storage_commit(item)\n",
    );
    write(
        &repo,
        "beta.py",
        "def storage_commit(item):\n    return item\n",
    );
    let (c, _, e) = build(&repo);
    assert_eq!(c, 0, "{e}");

    // Note body & key share NO lexical tokens with `orchestrate_sync`; only
    // 1-hop call graph links `orchestrate_sync` -> `storage_commit`.
    let (c, _, e) = mem_out(
        &repo,
        &[
            "write",
            "wal-flush-rule",
            "--kind",
            "gotcha",
            "--refs",
            "beta.py#beta.storage_commit",
            "--body",
            "Always fsync before returning",
        ],
    );
    assert_eq!(c, 0, "{e}");

    let out = eg(&repo)
        .args(["mem", "query", "orchestrate_sync", "--local"])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(0));
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(stdout.contains("wal-flush-rule"), "{stdout}");

    // Removing index.db degrades cleanly without erroring out internally.
    std::fs::remove_file(repo.join(".engram/index.db")).unwrap();
    let no_idx = eg(&repo)
        .args(["mem", "query", "orchestrate_sync", "--local"])
        .output()
        .unwrap();
    assert_eq!(no_idx.status.code(), Some(1));
}

#[test]
fn reuse_surfaces_anchored_decision_and_preserves_zero_bytes_when_absent() {
    let repo = temp_repo("cross-pillar-reuse");
    let body =
        "def parse_alpha(x, y):\n    a = x.strip()\n    b = y.strip()\n    return f\"{a}:{b}\"\n";
    write(&repo, "dup_a.py", body);
    write(
        &repo,
        "dup_b.py",
        "def parse_beta(x, y):\n    a = x.strip()\n    b = y.strip()\n    return f\"{a}:{b}\"\n",
    );
    let (c, _, e) = build(&repo);
    assert_eq!(c, 0, "{e}");

    let base = eg(&repo)
        .args(["reuse", "dup_a.py", "--min-confidence", "low"])
        .output()
        .unwrap();
    assert_eq!(base.status.code(), Some(0));
    let base_out = String::from_utf8_lossy(&base.stdout);
    assert!(!base_out.contains("decisions ("), "{base_out}");

    let (c, _, e) = mem_out(
        &repo,
        &[
            "write",
            "parser-boundary",
            "--kind",
            "decision",
            "--refs",
            "dup_a.py",
            "--body",
            "Consolidate string parsers in dup_b.py",
        ],
    );
    assert_eq!(c, 0, "{e}");

    let with_dec = eg(&repo)
        .args(["reuse", "dup_a.py", "--min-confidence", "low"])
        .output()
        .unwrap();
    assert_eq!(with_dec.status.code(), Some(0));
    let dec_out = String::from_utf8_lossy(&with_dec.stdout);
    assert!(dec_out.contains("decisions (1):"), "{dec_out}");
    assert!(dec_out.contains("[decision:parser-boundary]"), "{dec_out}");
}
