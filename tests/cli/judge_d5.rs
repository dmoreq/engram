//! D5 semantic clone detection, `build --embed`, and doctor judge checks.

use super::common::*;

#[cfg(not(feature = "judge"))]
#[test]
fn doctor_reports_disabled_when_built_without_judge_feature() {
    let repo = temp_repo("doctor-no-judge");
    write(&repo, "alpha.py", "def alpha(x):\n    return x + 1\n");
    assert_eq!(
        eg(&repo).args(["build"]).output().unwrap().status.code(),
        Some(0)
    );
    let doc = eg(&repo).args(["doctor"]).output().unwrap();
    assert_eq!(doc.status.code(), Some(0));
    let out = String::from_utf8_lossy(&doc.stdout);
    assert!(out.contains("judge: disabled"), "{out}");
}

#[cfg(feature = "judge")]
#[test]
fn build_embed_populates_d5_and_doctor_reports_in_process() {
    let repo = temp_repo("reuse-d5-inproc");
    write(
        &repo,
        "alpha.py",
        "def collect_names(rows):\n    out = []\n    for row in rows:\n        name = row.name\n        out.append(name)\n    return out\n",
    );
    write(
        &repo,
        "beta.py",
        "def names_of(records):\n    collected = []\n    for record in records:\n        val = record.name\n        collected.append(val)\n    return collected\n",
    );
    let models = super::judge_batch::install_synthetic_models(&repo);

    let b = eg(&repo)
        .env("EG_ENGRAM_MODELS", &models)
        .args(["build", "--embed"])
        .output()
        .unwrap();
    assert_eq!(
        b.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&b.stderr)
    );
    let b_err = String::from_utf8_lossy(&b.stderr);
    assert!(b_err.contains("embedded 2/2 symbols"), "{b_err}");

    let doc = eg(&repo)
        .env("EG_ENGRAM_MODELS", &models)
        .args(["doctor"])
        .output()
        .unwrap();
    assert_eq!(doc.status.code(), Some(0));
    let doc_out = String::from_utf8_lossy(&doc.stdout);
    assert!(doc_out.contains("judge: in-process"), "{doc_out}");
    assert!(doc_out.contains("embedded=2/2"), "{doc_out}");

    let r = eg(&repo)
        .env("EG_ENGRAM_MODELS", &models)
        .args(["reuse", "beta.py", "--deep", "--explain"])
        .output()
        .unwrap();
    assert_eq!(r.status.code(), Some(0));
}
