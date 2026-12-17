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
