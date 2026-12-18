//! In-process judge & synthetic checkpoint tests (CLI + registry invalidation).

#[cfg(feature = "judge")]
use std::path::{Path, PathBuf};

#[path = "../synthetic_judge.rs"]
mod synthetic_judge;

use super::common::*;

#[cfg(feature = "judge")]
pub(super) fn install_synthetic_models(root: &Path) -> PathBuf {
    synthetic_judge::install_synthetic_models(root)
}

#[test]
fn judge_core_veto_and_syntax_available_in_default_build() {
    let repo = temp_repo("judge-core-default");
    write(
        &repo,
        "a.py",
        "def check_a(x):\n    if x > 10:\n        return 1\n    return 0\n",
    );
    write(
        &repo,
        "b.py",
        "def check_b(y):\n    if y >= 10:\n        return 1\n    return 0\n",
    );
    assert_eq!(
        eg(&repo).args(["build"]).output().unwrap().status.code(),
        Some(0)
    );
    let out = eg(&repo).args(["reuse", "--all"]).output().unwrap();
    assert_eq!(out.status.code(), Some(0));
}

#[cfg(feature = "judge")]
#[test]
fn in_process_judge_arbitrates_and_invalidates_on_threshold_change() {
    let repo = temp_repo("inproc-judge-batch");
    write(
        &repo,
        "a.py",
        "def normalize(value):\n    return value\n\ndef parse_token_value_data_extra(value):\n    return normalize(value)\n",
    );
    write(
        &repo,
        "b.py",
        "def normalize(value):\n    return value\n\ndef parse_token_value(value):\n    return normalize(value)\n",
    );
    let models = install_synthetic_models(&repo);
    assert_eq!(
        eg(&repo).args(["build"]).output().unwrap().status.code(),
        Some(0)
    );
    let r1 = eg(&repo)
        .env("EG_ENGRAM_MODELS", &models)
        .args(["reuse", "--all", "--deep"])
        .output()
        .unwrap();
    assert_eq!(r1.status.code(), Some(0));
    let err1 = String::from_utf8_lossy(&r1.stderr);
    assert!(err1.contains("eg: judge:"), "{err1}");

    std::fs::write(
        models.join("index.json"),
        r#"{"schema":1,"default":"python","languages":{"python":{"dir":"python","checkpoint":"synthetic-2l","threshold":0.99,"max_len":64},"rust":{"dir":"rust","checkpoint":"synthetic-2l","threshold":0.5,"max_len":64}}}"#,
    )
    .unwrap();
    let r2 = eg(&repo)
        .env("EG_ENGRAM_MODELS", &models)
        .args(["reuse", "--all", "--deep"])
        .output()
        .unwrap();
    assert_eq!(r2.status.code(), Some(0));
    let err2 = String::from_utf8_lossy(&r2.stderr);
    assert!(err2.contains("eg: judge:"), "{err2}");
}

#[cfg(feature = "judge")]
#[test]
fn mem_write_embeds_into_memory_embeddings_v7() {
    let repo = temp_repo("mem-write-embed-v7");
    let models = install_synthetic_models(&repo);
    let out = eg(&repo)
        .env("EG_ENGRAM_MODELS", &models)
        .args([
            "mem",
            "write",
            "auth-flow",
            "--body",
            "OAuth2 token refresh handles expired sessions",
            "--kind",
            "fact",
        ])
        .output()
        .unwrap();
    assert_eq!(
        out.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let db = rusqlite::Connection::open(repo.join(".engram/memory.db")).unwrap();
    let count: i64 = db
        .query_row(
            "SELECT COUNT(*) FROM memory_embeddings WHERE length(vec) > 0",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(count, 1);
    let q = eg(&repo)
        .env("EG_ENGRAM_MODELS", &models)
        .args(["mem", "query", "token"])
        .output()
        .unwrap();
    assert_eq!(q.status.code(), Some(0));
    assert!(String::from_utf8_lossy(&q.stdout).contains("key=auth-flow"));
}

#[cfg(feature = "judge")]
#[test]
fn build_embed_populates_search_vec_and_hybrid_search_runs() {
    let repo = temp_repo("search-hybrid-rrf");
    write(
        &repo,
        "a.py",
        "def normalize(value):\n    cleaned = value.strip()\n    lowered = cleaned.lower()\n    if not lowered:\n        return \"\"\n    return lowered\n",
    );
    write(
        &repo,
        "b.py",
        "def compute_total(items):\n    total = 0\n    for item in items:\n        if item > 0:\n            total += item\n    return total\n",
    );
    let models = install_synthetic_models(&repo);
    let build = eg(&repo)
        .env("EG_ENGRAM_MODELS", &models)
        .args(["build", "--embed"])
        .output()
        .unwrap();
    assert_eq!(
        build.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&build.stderr)
    );
    let db = rusqlite::Connection::open(repo.join(".engram/index.db")).unwrap();
    let vec_count: i64 = db
        .query_row(
            "SELECT COUNT(*) FROM symbol_embeddings WHERE length(search_vec) > 0",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(vec_count, 2);

    // Exact identity stays Tier 1 even under --semantic.
    let s1 = eg(&repo)
        .env("EG_ENGRAM_MODELS", &models)
        .args(["search", "normalize", "--semantic"])
        .output()
        .unwrap();
    assert_eq!(s1.status.code(), Some(0));
    let out1 = String::from_utf8_lossy(&s1.stdout);
    assert!(out1.contains("normalize"), "{out1}");

    // Zero-lexical-hit query auto-activates semantic fallback.
    let s2 = eg(&repo)
        .env("EG_ENGRAM_MODELS", &models)
        .args(["search", "nonexistent_lexical_token"])
        .output()
        .unwrap();
    assert_eq!(
        s2.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&s2.stderr)
    );
    let out2 = String::from_utf8_lossy(&s2.stdout);
    assert!(
        out2.contains("normalize") || out2.contains("compute_total"),
        "{out2}"
    );
}

#[test]
fn search_semantic_flag_accepted_in_all_builds() {
    let repo = temp_repo("search-semantic-flag");
    write(&repo, "a.py", "def check_a(x):\n    return x + 1\n");
    assert_eq!(
        eg(&repo).args(["build"]).output().unwrap().status.code(),
        Some(0)
    );
    let out = eg(&repo)
        .args(["search", "check_a", "--semantic"])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(0));
    assert!(String::from_utf8_lossy(&out.stdout).contains("check_a"));
}
