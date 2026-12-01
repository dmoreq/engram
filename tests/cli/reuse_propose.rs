//! Integration tests: reuse proposal mode and judge review.

use super::common::*;

fn proposal_repo(name: &str) -> TempRepo {
    let repo = temp_repo(name);
    write(
        &repo,
        "a.py",
        "def normalize(value):\n    return value\n\ndef helper(value):\n    return value\n\ndef parse_token(value):\n    return normalize(value) + helper(value)\n",
    );
    build(&repo);
    repo
}

#[test]
fn proposal_finds_canonical_by_callee() {
    let repo = proposal_repo("reuse-proposal-callee");
    let out = eg(&repo)
        .args([
            "reuse",
            "--propose",
            "def parse_token(value)",
            "--callees",
            "normalize,helper",
            "--explain",
        ])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(0));
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(stdout.contains("existing 'a.parse_token'"), "{stdout}");
    assert!(stdout.contains("confidence=high"), "{stdout}");
    assert!(stdout.contains("detector=D1"), "{stdout}");
}

#[test]
fn proposal_respects_signature_language() {
    let repo = temp_repo("reuse-proposal-language");
    write(
        &repo,
        "a.py",
        "def normalize(value):\n    return value\n\ndef helper(value):\n    return value\n\ndef parse_token(value):\n    return normalize(value) + helper(value)\n",
    );
    write(
        &repo,
        "b.rs",
        "fn normalize(value: i32) -> i32 { value }\nfn helper(value: i32) -> i32 { value }\nfn parse_token(value: i32) -> i32 { normalize(value) + helper(value) }\n",
    );
    build(&repo);
    let out = eg(&repo)
        .args([
            "reuse",
            "--propose",
            "def parse_token(value)",
            "--callees",
            "normalize,helper",
        ])
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(stdout.contains("a.parse_token"), "{stdout}");
    assert!(!stdout.contains("b.parse_token"), "{stdout}");
}

#[test]
fn proposal_ignores_unresolved_only_callees() {
    let repo = temp_repo("reuse-proposal-unresolved");
    write(
        &repo,
        "a.py",
        "def parse_token(value):\n    return external.normalize(value) + external.helper(value)\n",
    );
    build(&repo);
    let out = eg(&repo)
        .args([
            "reuse",
            "--propose",
            "def parse_token(value)",
            "--callees",
            "normalize,helper",
        ])
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        stdout.contains("0 duplication candidate(s) found"),
        "{stdout}"
    );
}

#[test]
fn proposal_rejects_paths_and_orphan_callees() {
    let repo = proposal_repo("reuse-proposal-validation");
    let paths = eg(&repo)
        .args(["reuse", "a.py", "--propose", "def parse_token(value)"])
        .output()
        .unwrap();
    assert_eq!(paths.status.code(), Some(2));
    let orphan = eg(&repo)
        .args(["reuse", "--callees", "normalize"])
        .output()
        .unwrap();
    assert_eq!(orphan.status.code(), Some(2));
}

#[test]
fn proposal_journals_propose_mode_and_uptake_ids() {
    let repo = proposal_repo("reuse-proposal-journal");
    let out = eg(&repo)
        .args([
            "reuse",
            "--propose",
            "def parse_token(value)",
            "--callees",
            "normalize,helper",
        ])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(0));
    let log = std::fs::read_to_string(repo.join(".engram/usage.log")).unwrap();
    let last = log.lines().last().unwrap();
    let value: serde_json::Value = serde_json::from_str(last).unwrap();
    assert_eq!(value["mode"], "propose");
    assert!(value["args"]["candidates"]
        .as_str()
        .is_some_and(|v| v.contains("parse_token")));
}

#[test]
fn proposal_high_threshold_filters_token_only_signal() {
    let repo = proposal_repo("reuse-proposal-high-filter");
    let out = eg(&repo)
        .args([
            "reuse",
            "--propose",
            "def parse_token(value)",
            "--min-confidence",
            "high",
        ])
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(stdout.contains("below threshold"), "{stdout}");
}

#[test]
fn proposal_min_confidence_filters_weaker_signal() {
    let repo = proposal_repo("reuse-proposal-threshold");
    let out = eg(&repo)
        .args([
            "reuse",
            "--propose",
            "def parse_token(value)",
            "--callees",
            "normalize,helper",
            "--min-confidence",
            "high",
        ])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(0));
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(stdout.contains("confidence=high"), "{stdout}");
}

#[test]
fn proposal_matches_one_token_exact_names() {
    // The 1-token protection: a proposed single-word function must surface
    // the existing implementation at Medium, not vanish at shared_len < 2.
    let repo = temp_repo("propose-one-token");
    write(&repo, "a.py", "def normalize(value):\n    return value\n");
    write(&repo, "b.py", "def other(value):\n    return value\n");
    build(&repo);
    let out = eg(&repo)
        .args(["reuse", "--propose", "def normalize(value)"])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(0), "{out:?}");
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(stdout.contains("normalize"), "{stdout}");
    assert!(stdout.contains("confidence=medium"), "{stdout}");
}

#[test]
fn reuse_limit_zero_is_count_only() {
    let repo = temp_repo("reuse-limit-zero");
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
    build(&repo);
    let out = eg(&repo).args(["reuse", "--limit", "0"]).output().unwrap();
    assert_eq!(out.status.code(), Some(0), "{out:?}");
    let stdout = String::from_utf8_lossy(&out.stdout);
    // Count-only: the real total in the header, zero candidate rows.
    assert!(
        stdout.contains("duplication candidate(s) found (count-only: --limit 0)"),
        "{stdout}"
    );
    assert!(!stdout.contains("[confidence="), "{stdout}");
}

#[cfg(unix)]
#[test]
fn judge_reviews_proposal_candidates() {
    use std::os::unix::fs::PermissionsExt;

    let repo = temp_repo("reuse-judge-proposal");
    write(
        &repo,
        "a.py",
        "def normalize(value):\n    return value\n\ndef helper(value):\n    return value\n\ndef parse_token(value):\n    return normalize(value) + helper(value)\n",
    );
    build(&repo);
    let bin = repo.join("judge.sh");
    std::fs::write(
        &bin,
        "#!/bin/sh\nbody=$(cat)\ncase \"$body\" in *'\"text_a\"'*) printf '%s\\n' '{\"decision\":\"distinct\",\"probability\":0.2}' ;; *) printf '%s\\n' '{\"decision\":\"duplicate\",\"probability\":0.9}' ;; esac\n",
    )
    .unwrap();
    let mut perms = std::fs::metadata(&bin).unwrap().permissions();
    perms.set_mode(0o755);
    std::fs::set_permissions(&bin, perms).unwrap();
    std::fs::create_dir_all(repo.join("model")).unwrap();
    std::fs::write(repo.join("model/lazy.json"), "{\"head_layers\":1}\n").unwrap();
    let baseline = eg(&repo)
        .args([
            "reuse",
            "--propose",
            "def parse_token(value)",
            "--callees",
            "normalize,helper",
        ])
        .output()
        .unwrap();
    assert!(String::from_utf8_lossy(&baseline.stdout).contains("1 duplication candidate(s) found"));

    let out = eg(&repo)
        .env("EG_JUDGE_BIN", &bin)
        .env("EG_JUDGE_MODEL", repo.join("model"))
        .args([
            "reuse",
            "--propose",
            "def parse_token(value)",
            "--callees",
            "normalize,helper",
            "--judge",
        ])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(0));
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        stdout.contains("0 duplication candidate(s) found"),
        "{stdout}"
    );
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(!stderr.contains("judge unavailable"), "{stderr}");
}

#[cfg(unix)]
#[test]
fn judge_receives_source_on_stdin_and_filters_distinct() {
    use std::os::unix::fs::PermissionsExt;

    let repo = temp_repo("reuse-judge-stdin");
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
    build(&repo);
    let bin = repo.join("judge.sh");
    std::fs::write(
        &bin,
        "#!/bin/sh\nbody=$(cat)\ncase \"$body\" in *'\"text_a\"'*) printf '%s\\n' '{\"decision\":\"distinct\",\"probability\":0.4}' ;; *) printf '%s\\n' '{\"decision\":\"duplicate\",\"probability\":0.9}' ;; esac\n",
    )
    .unwrap();
    let mut perms = std::fs::metadata(&bin).unwrap().permissions();
    perms.set_mode(0o755);
    std::fs::set_permissions(&bin, perms).unwrap();
    std::fs::create_dir_all(repo.join("model")).unwrap();
    std::fs::write(repo.join("model/lazy.json"), "{\"head_layers\":1}\n").unwrap();

    let baseline = eg(&repo).args(["reuse"]).output().unwrap();
    assert!(String::from_utf8_lossy(&baseline.stdout).contains("1 duplication candidate(s) found"));
    let out = eg(&repo)
        .env("EG_JUDGE_BIN", &bin)
        .env("EG_JUDGE_MODEL", repo.join("model"))
        .args(["reuse", "--judge"])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(0));
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        stdout.contains("0 duplication candidate(s) found"),
        "{stdout}"
    );
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(!stderr.contains("judge unavailable"), "{stderr}");
}

#[cfg(unix)]
#[test]
fn judge_malformed_output_keeps_static_result_with_note() {
    use std::os::unix::fs::PermissionsExt;

    let repo = temp_repo("reuse-judge-malformed");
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
    build(&repo);
    let bin = repo.join("judge.sh");
    std::fs::write(&bin, "#!/bin/sh\ncat >/dev/null\nprintf 'not-json\\n'\n").unwrap();
    let mut perms = std::fs::metadata(&bin).unwrap().permissions();
    perms.set_mode(0o755);
    std::fs::set_permissions(&bin, perms).unwrap();
    std::fs::create_dir_all(repo.join("model")).unwrap();
    std::fs::write(repo.join("model/lazy.json"), "{\"head_layers\":1}\n").unwrap();

    let baseline = eg(&repo).args(["reuse"]).output().unwrap();
    assert!(String::from_utf8_lossy(&baseline.stdout).contains("1 duplication candidate(s) found"));
    let out = eg(&repo)
        .env("EG_JUDGE_BIN", &bin)
        .env("EG_JUDGE_MODEL", repo.join("model"))
        .args(["reuse", "--judge"])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(0));
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        stdout.contains("1 duplication candidate(s) found"),
        "{stdout}"
    );
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert_eq!(stderr.matches("judge unavailable").count(), 1, "{stderr}");
}

#[cfg(unix)]
#[test]
fn reuse_min_confidence_medium_judges_gray_candidates() {
    use std::os::unix::fs::PermissionsExt;

    let repo = temp_repo("reuse-judge-gate");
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
    build(&repo);

    // Counting stub: the judge runs with a cleared environment, so the count
    // file path is baked into the script text.
    let count_file = repo.join("judge-counts");
    let bin = repo.join("judge.sh");
    std::fs::write(
        &bin,
        format!(
            "#!/bin/sh\ncat >/dev/null\nprintf 'x\\n' >> '{}'\nprintf '%s\\n' '{{\"decision\":\"duplicate\",\"probability\":0.9}}'\n",
            count_file.display()
        ),
    )
    .unwrap();
    let mut perms = std::fs::metadata(&bin).unwrap().permissions();
    perms.set_mode(0o755);
    std::fs::set_permissions(&bin, perms).unwrap();
    std::fs::create_dir_all(repo.join("model")).unwrap();
    std::fs::write(repo.join("model/lazy.json"), "{\"head_layers\":1}\n").unwrap();

    // Gray-band pool with --min-confidence medium: the judge arbitrates the
    // gray candidate BEFORE the gate, the duplicate verdict promotes it into
    // the display, and nothing stays below threshold.
    let judged = eg(&repo)
        .env("EG_JUDGE_BIN", &bin)
        .env("EG_JUDGE_MODEL", repo.join("model"))
        .args(["reuse", "--judge", "--min-confidence", "medium"])
        .output()
        .unwrap();
    assert_eq!(judged.status.code(), Some(0));
    let stdout = String::from_utf8_lossy(&judged.stdout);
    assert!(
        stdout.contains("1 duplication candidate(s) found"),
        "{stdout}"
    );
    assert!(stdout.contains("1 medium"), "{stdout}");
    assert!(stdout.contains("0 below threshold"), "{stdout}");
    // The judge note travels on stderr: one spawn, one promotion.
    let stderr = String::from_utf8_lossy(&judged.stderr);
    assert!(
        stderr.contains("reviewed 1, rejected 0, promoted 1"),
        "{stderr}"
    );
    let counts = std::fs::read_to_string(&count_file).unwrap();
    assert_eq!(counts.lines().count(), 1, "one judge spawn: {counts}");

    // Control: without --judge the static gate still filters the gray
    // candidate as below threshold, and nothing spawns.
    let gated = eg(&repo)
        .env("EG_JUDGE_BIN", &bin)
        .env("EG_JUDGE_MODEL", repo.join("model"))
        .args(["reuse", "--min-confidence", "medium"])
        .output()
        .unwrap();
    assert_eq!(gated.status.code(), Some(0));
    let stdout = String::from_utf8_lossy(&gated.stdout);
    assert!(
        stdout.contains("0 duplication candidate(s) found"),
        "{stdout}"
    );
    assert!(stdout.contains("1 below threshold"), "{stdout}");
}

#[test]
fn judge_missing_binary_degrades_with_one_note() {
    let repo = temp_repo("reuse-judge-missing");
    write(
        &repo,
        "a.py",
        "def parse_token(token: str):\n    return token.strip()\n",
    );
    write(
        &repo,
        "b.py",
        "def parse_token(token: str):\n    return token.strip()\n",
    );
    build(&repo);
    let out = eg(&repo)
        .env("EG_JUDGE_BIN", "/nonexistent/eg-judge")
        .env("EG_JUDGE_MODEL", "/nonexistent/model")
        .args(["reuse", "--judge"])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(0));
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        stdout.contains("1 duplication candidate(s) found"),
        "{stdout}"
    );
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert_eq!(stderr.matches("judge unavailable").count(), 1, "{stderr}");
}
