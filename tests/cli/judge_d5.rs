//! D5 semantic clone detection, lazy embedding via `--deep`, and doctor judge checks.

use super::common::*;
use super::judge_batch::install_stub;

#[cfg(unix)]
#[test]
fn build_embed_carries_forward_and_d5_detects_type4_clone() {
    let repo = temp_repo("reuse-d5-embed");
    write(
        &repo,
        "alpha.py",
        "def collect_names(rows):\n    out = []\n    for row in rows:\n        name = row.name\n        out.append(name)\n    return out\n\ndef caller_one(rows):\n    return collect_names(rows)\n",
    );
    write(
        &repo,
        "beta.py",
        "def names_of(records):\n    def name_of(record):\n        return record.name\n\n    collected = [name_of(record) for record in records]\n    return collected\n",
    );

    let script = "#!/bin/sh\nwhile IFS= read -r line; do\n  case \"$line\" in\n    *\"text_a\"*) printf '%s\\n' '{\"decision\":\"duplicate\",\"similarity\":0.92}' ;;\n    *) printf '%s\\n' '{\"dim\":4,\"embedding\":[0.5,0.5,0.5,0.5]}' ;;\n  esac\ndone\n";
    let bin = install_stub(&repo, script);

    let b1 = eg(&repo)
        .env("EG_JUDGE_BIN", repo.join("missing-bin"))
        .env("EG_ENGRAM_MODELS", repo.join("models"))
        .args(["build"])
        .output()
        .unwrap();
    assert_eq!(
        b1.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&b1.stderr)
    );

    let out = eg(&repo)
        .env("EG_JUDGE_BIN", &bin)
        .env("EG_ENGRAM_MODELS", repo.join("models"))
        .args(["reuse", "beta.py", "--deep", "--explain"])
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
}

#[cfg(unix)]
#[test]
fn d5_respects_allowlist_and_show_suppressed() {
    let repo = temp_repo("reuse-d5-allow");
    write(
        &repo,
        "alpha.py",
        "def collect_names(rows):\n    out = []\n    for row in rows:\n        name = row.name\n        out.append(name)\n    return out\n\ndef caller_one(rows):\n    return collect_names(rows)\n",
    );
    write(
        &repo,
        "beta.py",
        "def names_of(records):\n    def name_of(record):\n        return record.name\n\n    collected = [name_of(record) for record in records]\n    return collected\n",
    );
    let script = "#!/bin/sh\nwhile IFS= read -r line; do\n  case \"$line\" in\n    *\"text_a\"*) printf '%s\\n' '{\"decision\":\"duplicate\",\"similarity\":0.92}' ;;\n    *) printf '%s\\n' '{\"dim\":4,\"embedding\":[0.5,0.5,0.5,0.5]}' ;;\n  esac\ndone\n";
    let bin = install_stub(&repo, script);

    assert_eq!(
        eg(&repo)
            .env("EG_JUDGE_BIN", &bin)
            .env("EG_ENGRAM_MODELS", repo.join("models"))
            .args(["build"])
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
                "reuse-allow/beta.names_of->alpha.collect_names",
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
        .args(["reuse", "beta.py", "--deep"])
        .output()
        .unwrap();
    let sup_out = String::from_utf8_lossy(&suppressed.stdout);
    assert!(sup_out.contains("0 duplication candidate(s)"), "{sup_out}");
    assert!(sup_out.contains("1 suppressed"), "{sup_out}");

    let shown = eg(&repo)
        .env("EG_JUDGE_BIN", &bin)
        .env("EG_ENGRAM_MODELS", repo.join("models"))
        .args(["reuse", "beta.py", "--deep", "--show-suppressed"])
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
        "def collect_names(rows):\n    out = []\n    for row in rows:\n        name = row.name\n        out.append(name)\n    return out\n\ndef caller_one(rows):\n    return collect_names(rows)\n",
    );
    write(
        &repo,
        "beta.py",
        "def names_of(records):\n    def name_of(record):\n        return record.name\n\n    collected = [name_of(record) for record in records]\n    return collected\n",
    );
    let miss_build = eg(&repo).args(["build"]).output().unwrap();
    assert_eq!(miss_build.status.code(), Some(0));
    let miss = eg(&repo)
        .env("EG_JUDGE_BIN", repo.join("missing-bin"))
        .env("EG_ENGRAM_MODELS", repo.join("missing-models"))
        .args(["reuse", "beta.py", "--deep"])
        .output()
        .unwrap();
    assert_eq!(miss.status.code(), Some(0));
    let miss_err = String::from_utf8_lossy(&miss.stderr);
    assert!(miss_err.contains("judge unavailable"), "{miss_err}");

    let script = "#!/bin/sh\nwhile IFS= read -r line; do\n  case \"$line\" in\n    *\"text_a\"*) printf '%s\\n' '{\"decision\":\"error\",\"error\":\"boom\"}' ;;\n    *) printf '%s\\n' '{\"dim\":4,\"embedding\":[0.5,0.5,0.5,0.5]}' ;;\n  esac\ndone\n";
    let bin = install_stub(&repo, script);
    assert_eq!(
        eg(&repo)
            .env("EG_JUDGE_BIN", &bin)
            .env("EG_ENGRAM_MODELS", repo.join("models"))
            .args(["build"])
            .output()
            .unwrap()
            .status
            .code(),
        Some(0)
    );
    let out = eg(&repo)
        .env("EG_JUDGE_BIN", &bin)
        .env("EG_ENGRAM_MODELS", repo.join("models"))
        .args(["reuse", "beta.py", "--deep"])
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

#[cfg(unix)]
#[test]
fn d5_scoped_scan_reports_clone_that_sorts_after_the_target() {
    // Regression: a scoped scan of the lexically earlier file used to return
    // zero candidates because D5 required the canonical side to win the
    // (callers, file, line, qualname) ordering. A named target must be reported
    // against every duplicate it has, whichever side is canonical.
    let repo = temp_repo("reuse-d5-scoped-asym");
    write(
        &repo,
        "a_new.py",
        "def collect_names(rows):\n    out = []\n    for row in rows:\n        name = row.name\n        out.append(name)\n    return out\n",
    );
    write(
        &repo,
        "z_utils.py",
        "def names_of(records):\n    def name_of(record):\n        return record.name\n\n    collected = [name_of(record) for record in records]\n    return collected\n",
    );
    let script = "#!/bin/sh\nwhile IFS= read -r line; do\n  case \"$line\" in\n    *\"text_a\"*) printf '%s\\n' '{\"decision\":\"duplicate\",\"similarity\":0.92}' ;;\n    *) printf '%s\\n' '{\"dim\":4,\"embedding\":[0.5,0.5,0.5,0.5]}' ;;\n  esac\ndone\n";
    let bin = install_stub(&repo, script);
    assert_eq!(
        eg(&repo)
            .env("EG_JUDGE_BIN", &bin)
            .env("EG_ENGRAM_MODELS", repo.join("models"))
            .args(["build"])
            .output()
            .unwrap()
            .status
            .code(),
        Some(0)
    );

    let scoped = eg(&repo)
        .env("EG_JUDGE_BIN", &bin)
        .env("EG_ENGRAM_MODELS", repo.join("models"))
        .args(["reuse", "a_new.py", "--deep"])
        .output()
        .unwrap();
    let out = String::from_utf8_lossy(&scoped.stdout);
    assert!(out.contains("1 duplication candidate(s)"), "{out}");
    assert!(
        out.contains("a_new.collect_names' is semantically similar to existing 'z_utils.names_of'"),
        "{out}"
    );

    // Negative: the repo-wide scan must still report the pair exactly once.
    let repo_wide = eg(&repo)
        .env("EG_JUDGE_BIN", &bin)
        .env("EG_ENGRAM_MODELS", repo.join("models"))
        .args(["reuse", "--all", "--deep"])
        .output()
        .unwrap();
    let wide = String::from_utf8_lossy(&repo_wide.stdout);
    assert!(wide.contains("1 duplication candidate(s)"), "{wide}");
}

#[cfg(unix)]
#[test]
fn d5_scoped_scan_ignores_unrelated_file() {
    // Negative control for the scoped relaxation: an unrelated file must stay
    // empty when the judge votes distinct.
    let repo = temp_repo("reuse-d5-scoped-neg");
    write(
        &repo,
        "a_new.py",
        "def render(value):\n    return str(value)\n",
    );
    write(
        &repo,
        "z_utils.py",
        "def sum_values(records):\n    acc = 0\n    for rec in records:\n        acc += rec\n    return acc\n",
    );
    let script = "#!/bin/sh\nwhile IFS= read -r line; do\n  case \"$line\" in\n    *\"text_a\"*) printf '%s\\n' '{\"decision\":\"distinct\",\"similarity\":0.11}' ;;\n    *) printf '%s\\n' '{\"dim\":4,\"embedding\":[0.5,0.5,0.5,0.5]}' ;;\n  esac\ndone\n";
    let bin = install_stub(&repo, script);
    assert_eq!(
        eg(&repo)
            .env("EG_JUDGE_BIN", &bin)
            .env("EG_ENGRAM_MODELS", repo.join("models"))
            .args(["build"])
            .output()
            .unwrap()
            .status
            .code(),
        Some(0)
    );
    let scoped = eg(&repo)
        .env("EG_JUDGE_BIN", &bin)
        .env("EG_ENGRAM_MODELS", repo.join("models"))
        .args(["reuse", "a_new.py", "--deep"])
        .output()
        .unwrap();
    let out = String::from_utf8_lossy(&scoped.stdout);
    assert!(out.contains("0 duplication candidate(s)"), "{out}");
}

#[cfg(unix)]
#[test]
fn d5_near_miss_operator_mutant_is_vetoed() {
    // The stub judge always answers `duplicate`; the native single-site veto must
    // still stop the `>=` vs `>` mutant from being reported.
    let repo = temp_repo("reuse-d5-veto-op");
    write(
        &repo,
        "a_probe.py",
        "def at_least(count):\n    if count >= 3:\n        return count\n    return 0\n",
    );
    write(
        &repo,
        "z_utils.py",
        "def above(count):\n    if count > 3:\n        return count\n    return 0\n",
    );
    let script = "#!/bin/sh\nwhile IFS= read -r line; do\n  case \"$line\" in\n    *\"text_a\"*) printf '%s\\n' '{\"decision\":\"duplicate\",\"similarity\":0.95}' ;;\n    *) printf '%s\\n' '{\"dim\":4,\"embedding\":[0.5,0.5,0.5,0.5]}' ;;\n  esac\ndone\n";
    let bin = install_stub(&repo, script);
    assert_eq!(
        eg(&repo)
            .env("EG_JUDGE_BIN", &bin)
            .env("EG_ENGRAM_MODELS", repo.join("models"))
            .args(["build"])
            .output()
            .unwrap()
            .status
            .code(),
        Some(0)
    );
    let out = eg(&repo)
        .env("EG_JUDGE_BIN", &bin)
        .env("EG_ENGRAM_MODELS", repo.join("models"))
        .args(["reuse", "a_probe.py", "--deep"])
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(stdout.contains("0 duplication candidate(s)"), "{stdout}");
    assert!(!stdout.contains("semantically similar"), "{stdout}");
}

#[cfg(unix)]
#[test]
fn d5_type4_semantic_clone_survives_veto() {
    // A restructured (loop -> comprehension) clone is not a single-site edit, so
    // the veto must stay silent and the judge verdict must still surface.
    let repo = temp_repo("reuse-d5-veto-type4");
    write(
        &repo,
        "a_probe.py",
        "def collect_names(rows):\n    out = []\n    for row in rows:\n        name = row.name\n        out.append(name)\n    return out\n",
    );
    write(
        &repo,
        "z_utils.py",
        "def names_of(records):\n    def name_of(record):\n        return record.name\n\n    collected = [name_of(record) for record in records]\n    return collected\n",
    );
    let script = "#!/bin/sh\nwhile IFS= read -r line; do\n  case \"$line\" in\n    *\"text_a\"*) printf '%s\\n' '{\"decision\":\"duplicate\",\"similarity\":0.93}' ;;\n    *) printf '%s\\n' '{\"dim\":4,\"embedding\":[0.5,0.5,0.5,0.5]}' ;;\n  esac\ndone\n";
    let bin = install_stub(&repo, script);
    assert_eq!(
        eg(&repo)
            .env("EG_JUDGE_BIN", &bin)
            .env("EG_ENGRAM_MODELS", repo.join("models"))
            .args(["build"])
            .output()
            .unwrap()
            .status
            .code(),
        Some(0)
    );
    let out = eg(&repo)
        .env("EG_JUDGE_BIN", &bin)
        .env("EG_ENGRAM_MODELS", repo.join("models"))
        .args(["reuse", "a_probe.py", "--deep"])
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(stdout.contains("1 duplication candidate(s)"), "{stdout}");
    assert!(stdout.contains("semantically similar"), "{stdout}");
}
