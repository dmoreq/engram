//! Opt-D3 integration tests: `build --embed` and `--deep` carry-forward.

use super::common::*;

#[cfg(not(feature = "judge"))]
#[test]
fn build_embed_and_deep_degrade_gracefully_without_judge_feature() {
    let repo = temp_repo("opt-d3-no-judge");
    write(&repo, "a.py", "def helper_one(x):\n    return x + 1\n");

    let b = eg(&repo).args(["build", "--embed"]).output().unwrap();
    assert_eq!(b.status.code(), Some(0));
    let b_err = String::from_utf8_lossy(&b.stderr);
    assert!(b_err.contains("build --embed skipped"), "{b_err}");

    let r = eg(&repo)
        .args(["reuse", "--all", "--deep"])
        .output()
        .unwrap();
    assert_eq!(r.status.code(), Some(0));
    let r_err = String::from_utf8_lossy(&r.stderr);
    assert!(r_err.contains("built without judge feature"), "{r_err}");
}

#[cfg(feature = "judge")]
#[test]
fn build_carries_forward_symbol_embeddings_on_unchanged_symbols() {
    let repo = temp_repo("opt-d3-carry-forward");
    write(
        &repo,
        "alpha.py",
        "def compute_total(items):\n    total = 0\n    for item in items:\n        total += item\n    return total\n",
    );
    let models = super::judge_batch::install_synthetic_models(&repo);

    assert_eq!(
        eg(&repo)
            .env("EG_ENGRAM_MODELS", &models)
            .args(["build", "--embed"])
            .output()
            .unwrap()
            .status
            .code(),
        Some(0)
    );

    write(&repo, "extra.py", "def tiny():\n    return 1\n");
    assert_eq!(
        eg(&repo).args(["build"]).output().unwrap().status.code(),
        Some(0)
    );

    let doc = eg(&repo)
        .env("EG_ENGRAM_MODELS", &models)
        .args(["doctor"])
        .output()
        .unwrap();
    let doc_out = String::from_utf8_lossy(&doc.stdout);
    assert!(
        doc_out.contains("embedded=1/1"),
        "unchanged symbol embedding must carry forward: {doc_out}"
    );
}
