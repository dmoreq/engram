//! D5 semantic clone detection, build `--embed`, and doctor judge checks.

use super::common::*;
use super::judge_batch::install_stub;

#[cfg(unix)]
#[test]
fn build_embed_carries_forward_and_d5_detects_type4_clone() {
    let repo = temp_repo("reuse-d5-embed");
    write(
        &repo,
        "alpha.py",
        "def compute_total(items):\n    total = 0\n    for item in items:\n        total += item\n    return total\n\ndef caller_one(items):\n    return compute_total(items)\n",
    );
    write(
        &repo,
        "beta.py",
        "def sum_values(records):\n    acc = 0\n    for rec in records:\n        acc += rec\n    return acc\n",
    );

    let script = "#!/bin/sh\nwhile IFS= read -r line; do\n  case \"$line\" in\n    *\"text_a\"*) printf '%s\\n' '{\"decision\":\"duplicate\",\"similarity\":0.92}' ;;\n    *) printf '%s\\n' '{\"dim\":4,\"embedding\":[0.5,0.5,0.5,0.5]}' ;;\n  esac\ndone\n";
    let bin = install_stub(&repo, script);

    let b1 = eg(&repo)
        .env("EG_JUDGE_BIN", &bin)
        .env("EG_ENGRAM_MODELS", repo.join("models"))
        .args(["build", "--embed"])
        .output()
        .unwrap();
    assert_eq!(
        b1.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&b1.stderr)
    );

    write(&repo, "notes.py", "def tiny():\n    return 1\n");
    let b2 = eg(&repo)
        .env("EG_JUDGE_BIN", repo.join("missing-bin"))
        .env("EG_ENGRAM_MODELS", repo.join("models"))
        .args(["build"])
        .output()
        .unwrap();
    assert_eq!(b2.status.code(), Some(0));

    let doc = eg(&repo)
        .env("EG_JUDGE_BIN", &bin)
        .env("EG_ENGRAM_MODELS", repo.join("models"))
        .args(["doctor"])
        .output()
        .unwrap();
    let doc_out = String::from_utf8_lossy(&doc.stdout);
    assert!(doc_out.contains("embedded=2/"), "{doc_out}");

    let out = eg(&repo)
        .env("EG_JUDGE_BIN", &bin)
        .env("EG_ENGRAM_MODELS", repo.join("models"))
        .args(["reuse", "beta.py", "--judge", "--explain"])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(0));
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        stdout.contains("semantically similar to existing"),
        "{stdout}"
    );
    assert!(stdout.contains("detector=D5"), "{stdout}");
    assert!(stdout.contains("judge_sim=0.920"), "{stdout}");
}

#[cfg(unix)]
#[test]
fn d5_respects_allowlist_and_show_suppressed() {
    let repo = temp_repo("reuse-d5-allow");
    write(
        &repo,
        "alpha.py",
        "def compute_total(items):\n    total = 0\n    for item in items:\n        total += item\n    return total\n\ndef caller_one(items):\n    return compute_total(items)\n",
    );
    write(
        &repo,
        "beta.py",
        "def sum_values(records):\n    acc = 0\n    for rec in records:\n        acc += rec\n    return acc\n",
    );
    let script = "#!/bin/sh\nwhile IFS= read -r line; do\n  case \"$line\" in\n    *\"text_a\"*) printf '%s\\n' '{\"decision\":\"duplicate\",\"similarity\":0.92}' ;;\n    *) printf '%s\\n' '{\"dim\":4,\"embedding\":[0.5,0.5,0.5,0.5]}' ;;\n  esac\ndone\n";
    let bin = install_stub(&repo, script);

    assert_eq!(
        eg(&repo)
            .env("EG_JUDGE_BIN", &bin)
            .env("EG_ENGRAM_MODELS", repo.join("models"))
            .args(["build", "--embed"])
            .output()
            .unwrap()
            .status
            .code(),
        Some(0)
    );
    assert_eq!(
        eg(&repo)
            .args([
                "mem",
                "write",
                "reuse-allow/beta.sum_values->alpha.compute_total",
                "--body",
                "intentional",
                "--kind",
                "decision",
                "--confirm",
            ])
            .output()
            .unwrap()
            .status
            .code(),
        Some(0)
    );

    let suppressed = eg(&repo)
        .env("EG_JUDGE_BIN", &bin)
        .env("EG_ENGRAM_MODELS", repo.join("models"))
        .args(["reuse", "beta.py", "--judge"])
        .output()
        .unwrap();
    let sup_out = String::from_utf8_lossy(&suppressed.stdout);
    assert!(sup_out.contains("0 duplication candidate(s)"), "{sup_out}");
    assert!(sup_out.contains("1 suppressed"), "{sup_out}");

    let shown = eg(&repo)
        .env("EG_JUDGE_BIN", &bin)
        .env("EG_ENGRAM_MODELS", repo.join("models"))
        .args(["reuse", "beta.py", "--judge", "--show-suppressed"])
        .output()
        .unwrap();
    let shown_out = String::from_utf8_lossy(&shown.stdout);
    assert!(
        shown_out.contains("semantically similar to existing"),
        "{shown_out}"
    );
}

#[cfg(unix)]
#[test]
fn d5_error_response_not_cached_and_build_embed_missing_judge_warns() {
    let repo = temp_repo("reuse-d5-err");
    write(
        &repo,
        "alpha.py",
        "def compute_total(items):\n    total = 0\n    for item in items:\n        total += item\n    return total\n\ndef caller_one(items):\n    return compute_total(items)\n",
    );
    write(
        &repo,
        "beta.py",
        "def sum_values(records):\n    acc = 0\n    for rec in records:\n        acc += rec\n    return acc\n",
    );
    let miss = eg(&repo)
        .env("EG_JUDGE_BIN", repo.join("missing-bin"))
        .env("EG_ENGRAM_MODELS", repo.join("missing-models"))
        .args(["build", "--embed"])
        .output()
        .unwrap();
    assert_eq!(miss.status.code(), Some(0));
    let miss_err = String::from_utf8_lossy(&miss.stderr);
    assert!(
        miss_err.contains("build --embed: judge unavailable"),
        "{miss_err}"
    );

    let script = "#!/bin/sh\nwhile IFS= read -r line; do\n  case \"$line\" in\n    *\"text_a\"*) printf '%s\\n' '{\"decision\":\"error\",\"error\":\"boom\"}' ;;\n    *) printf '%s\\n' '{\"dim\":4,\"embedding\":[0.5,0.5,0.5,0.5]}' ;;\n  esac\ndone\n";
    let bin = install_stub(&repo, script);
    assert_eq!(
        eg(&repo)
            .env("EG_JUDGE_BIN", &bin)
            .env("EG_ENGRAM_MODELS", repo.join("models"))
            .args(["build", "--embed"])
            .output()
            .unwrap()
            .status
            .code(),
        Some(0)
    );
    let out = eg(&repo)
        .env("EG_JUDGE_BIN", &bin)
        .env("EG_ENGRAM_MODELS", repo.join("models"))
        .args(["reuse", "beta.py", "--judge"])
        .output()
        .unwrap();
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(err.contains("arbitration failed"), "{err}");
    assert!(!repo.join(".engram/judge-cache.jsonl").exists());
}

#[cfg(unix)]
#[test]
fn doctor_warns_on_outdated_judge_version() {
    let repo = temp_repo("doctor-judge-ver");
    write(&repo, "a.py", "def f(x):\n    return x\n");
    build(&repo);
    let script =
        "#!/bin/sh\nif [ \"$1\" = \"--version\" ]; then echo 'eg-judge 1.1.2'; exit 0; fi\n";
    let bin = install_stub(&repo, script);
    let doc = eg(&repo)
        .env("EG_JUDGE_BIN", &bin)
        .env("EG_ENGRAM_MODELS", repo.join("models"))
        .args(["doctor"])
        .output()
        .unwrap();
    let out = String::from_utf8_lossy(&doc.stdout);
    assert!(out.contains("[outdated: requires >= 1.1.3]"), "{out}");
}
