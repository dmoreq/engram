//! Judge batch contract: one NDJSON payload, one persistent serve subprocess,
//! per-line verdicts, and structured journal counts.

use super::common::*;

#[cfg(unix)]
pub(super) fn install_stub(repo: &Path, script: &str) -> std::path::PathBuf {
    use std::os::unix::fs::PermissionsExt;

    let bin = repo.join("judge.sh");
    std::fs::write(&bin, script).unwrap();
    let mut perms = std::fs::metadata(&bin).unwrap().permissions();
    perms.set_mode(0o755);
    std::fs::set_permissions(&bin, perms).unwrap();
    let models = repo.join("models");
    let py = models.join("python-6l");
    std::fs::create_dir_all(&py).unwrap();
    std::fs::write(py.join("model.safetensors"), "{}\n").unwrap();
    std::fs::write(
        models.join("index.json"),
        r#"{"schema":1,"default":"python","languages":{"python":{"dir":"python-6l","checkpoint":"engram/python-6l","threshold":0.52,"max_len":512}}}"#,
    )
    .unwrap();
    bin
}

/// Per-line stub: echoes one verdict per stdin line so a two-pair batch
/// exercises the NDJSON contract end to end.
#[cfg(unix)]
const LINE_STUB: &str = "#!/bin/sh\nwhile IFS= read -r line; do\n  case \"$line\" in\n    *token_value*) printf '%s\\n' '{\"decision\":\"distinct\",\"similarity\":0.4}' ;;\n    *) printf '%s\\n' '{\"decision\":\"duplicate\",\"similarity\":0.9}' ;;\n  esac\ndone\n";

#[cfg(unix)]
#[test]
fn judge_batch_reviews_two_pairs_and_routes_by_registry() {
    let repo = temp_repo("reuse-judge-batch");
    // Two independent gray-band pairs: token_value (rejected by the stub) and
    // render_widget (kept).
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
    write(
        &repo,
        "c.py",
        "def mount(value):\n    return value\n\ndef render_widget_extra(value):\n    return mount(value)\n",
    );
    write(
        &repo,
        "d.py",
        "def mount(value):\n    return value\n\ndef render_widget(value):\n    return mount(value)\n",
    );
    build(&repo);

    let args_file = repo.join("judge-args");
    let script = format!(
        "#!/bin/sh\nwhile IFS= read -r line; do\n  case \"$line\" in\n    *token_value*) printf '%s\\n' '{{\"decision\":\"distinct\",\"similarity\":0.4}}' ;;\n    *) printf '%s\\n' '{{\"decision\":\"duplicate\",\"similarity\":0.9}}' ;;\n  esac\ndone\nprintf '%s\\n' \"$*\" >> '{}'\n",
        args_file.display()
    );
    let bin = install_stub(&repo, &script);

    let baseline = eg(&repo)
        .args(["reuse", "--all", "--min-confidence", "low"])
        .output()
        .unwrap();
    let baseline_out = String::from_utf8_lossy(&baseline.stdout);
    assert!(
        baseline_out.contains("2 duplication candidate(s) found"),
        "{baseline_out}"
    );

    let out = eg(&repo)
        .env("EG_JUDGE_BIN", &bin)
        .env("EG_ENGRAM_MODELS", repo.join("models"))
        .args(["reuse", "--all", "--min-confidence", "low", "--deep"])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(0));
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        stdout.contains("1 duplication candidate(s) found"),
        "{stdout}"
    );
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.contains("eg: judge: reviewed 2, rejected 1"),
        "{stderr}"
    );
    assert!(!stderr.contains("judge unavailable"), "{stderr}");

    // Unified serve routing: child receives --model <models> serve and no --recipe.
    let args = std::fs::read_to_string(&args_file).unwrap();
    assert!(args.contains("--model"), "{args}");
    assert!(args.contains("serve"), "{args}");
    assert!(!args.contains("--recipe"), "{args}");

    // Structured journal counts land on the reuse --judge line.
    let log = std::fs::read_to_string(repo.join(".engram/usage.log")).unwrap();
    let last = log.lines().next_back().unwrap();
    let line: serde_json::Value = serde_json::from_str(last).unwrap();
    assert_eq!(line["tool"], "reuse");
    assert_eq!(line["judge"]["reviewed"], 2);
    assert_eq!(line["judge"]["rejected"], 1);
    assert_eq!(line["judge"]["failed"], 0);
    assert_eq!(line["judged"], true);
}

#[cfg(unix)]
#[test]
fn judge_noop_note_when_nothing_is_judgeable() {
    // When no candidate passes judge eligibility, the judge has nothing to
    // arbitrate and says so instead of staying silent.
    let repo = temp_repo("reuse-judge-noop");
    write(&repo, "a.py", "def alpha_one():\n    return 1\n");
    write(&repo, "b.py", "def beta_two():\n    return 2\n");
    build(&repo);
    let bin = install_stub(&repo, LINE_STUB);

    let out = eg(&repo)
        .env("EG_JUDGE_BIN", &bin)
        .env("EG_ENGRAM_MODELS", repo.join("models"))
        .args(["reuse", "--all", "--min-confidence", "low", "--deep"])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(0));
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.contains("eg: judge: 0 judgeable candidates"),
        "{stderr}"
    );
    let log = std::fs::read_to_string(repo.join(".engram/usage.log")).unwrap();
    let last = log.lines().next_back().unwrap();
    let line: serde_json::Value = serde_json::from_str(last).unwrap();
    assert_eq!(line["judged"], false);
    assert_eq!(line["judge"]["reviewed"], 0);
}

/// Token-overlap consolidation hint fires deterministically without invoking the judge.
#[cfg(unix)]
#[test]
fn mem_write_consolidation_hint_skips_judge() {
    use std::os::unix::fs::PermissionsExt;

    let repo = temp_repo("mem-judge-hint");
    let bin = repo.join("judge.sh");
    std::fs::write(
        &bin,
        "#!/bin/sh\necho '{\"decision\":\"duplicate\",\"similarity\":0.862,\"threshold\":0.106}'\n",
    )
    .unwrap();
    let mut perms = std::fs::metadata(&bin).unwrap().permissions();
    perms.set_mode(0o755);
    std::fs::set_permissions(&bin, perms).unwrap();
    std::fs::create_dir_all(repo.join("models/python-6l")).unwrap();
    std::fs::write(repo.join("models/python-6l/model.safetensors"), "{}\n").unwrap();
    std::fs::write(
        repo.join("models/index.json"),
        r#"{"schema":1,"default":"python","languages":{"python":{"dir":"python-6l","threshold":0.52}}}"#,
    )
    .unwrap();

    // Same token set, different prose: the 80% consolidation hint fires, but
    // the bodies are not content-hash duplicates.
    let base = "the resolver keeps confidence tiers; ambiguous edges keep dst_id null";
    let first = eg(&repo)
        .args(["mem", "write", "hints/a", "--body", base, "--kind", "fact"])
        .output()
        .unwrap();
    assert_eq!(
        first.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&first.stderr)
    );

    // Token-overlap consolidation hint still fires without judge similarity.
    let control = eg(&repo)
        .env("EG_JUDGE_BIN", &bin)
        .env("EG_ENGRAM_MODELS", repo.join("models"))
        .args([
            "mem",
            "write",
            "hints/c",
            "--body",
            "null dst_id keep edges ambiguous tiers confidence keeps resolver the",
            "--kind",
            "fact",
        ])
        .output()
        .unwrap();
    assert_eq!(control.status.code(), Some(0));
    let stdout = String::from_utf8_lossy(&control.stdout);
    assert!(!stdout.contains("(similarity="), "{stdout}");
}

/// A second `--judge` run on unchanged sources must reuse the cached
/// verdicts instead of spawning the judge child again.
#[cfg(unix)]
#[test]
fn judge_verdicts_are_cached_by_content_hash() {
    let repo = temp_repo("reuse-judge-cache");
    write(
        &repo,
        "a.py",
        "def normalize(value):\n    return value\n\ndef parse_token_value(value):\n    return normalize(value)\n",
    );
    write(
        &repo,
        "b.py",
        "def normalize(value):\n    return value\n\ndef parse_token_value_copy(value):\n    return normalize(value)\n",
    );
    build(&repo);

    let calls = repo.join("judge-calls");
    let script = format!(
        "#!/bin/sh\nprintf 'x\\n' >> '{}'\nwhile IFS= read -r _; do\n  printf '%s\\n' '{{\"decision\":\"distinct\",\"similarity\":0.4}}'\ndone\n",
        calls.display()
    );
    let bin = install_stub(&repo, &script);

    let run = || {
        eg(&repo)
            .env("EG_JUDGE_BIN", &bin)
            .env("EG_ENGRAM_MODELS", repo.join("models"))
            .args(["reuse", "--all", "--min-confidence", "low", "--deep"])
            .output()
            .unwrap()
    };
    let first = run();
    assert_eq!(first.status.code(), Some(0));
    assert_eq!(
        std::fs::read_to_string(&calls).unwrap().lines().count(),
        1,
        "first run must invoke the judge once"
    );
    let cache = std::fs::read_to_string(repo.join(".engram/judge-cache.jsonl")).unwrap();
    assert!(!cache.trim().is_empty(), "verdicts were not cached");

    let second = run();
    assert_eq!(second.status.code(), Some(0));
    assert_eq!(
        std::fs::read_to_string(&calls).unwrap().lines().count(),
        1,
        "cached run must not spawn the judge child"
    );
    assert_eq!(
        String::from_utf8_lossy(&second.stdout),
        String::from_utf8_lossy(&first.stdout),
        "cached run must produce the same output"
    );
}

#[cfg(unix)]
#[test]
fn judge_routes_python_rust_and_skips_unsupported_ts() {
    let repo = temp_repo("reuse-judge-multilang");
    write(
        &repo,
        "a.py",
        "def norm(x):\n    return x\n\ndef parse_item_extra(x):\n    return norm(x)\n",
    );
    write(
        &repo,
        "b.py",
        "def norm(x):\n    return x\n\ndef parse_item(x):\n    return norm(x)\n",
    );
    write(
        &repo,
        "c.rs",
        "fn helper(x: i32) -> i32 { x }\nfn build_widget_extra(x: i32) -> i32 { helper(x) }\n",
    );
    write(
        &repo,
        "d.rs",
        "fn helper(x: i32) -> i32 { x }\nfn build_widget(x: i32) -> i32 { helper(x) }\n",
    );
    write(
        &repo,
        "e.ts",
        "function fmt(x: number) { return x; }\nfunction renderCardExtra(x: number) { return fmt(x); }\n",
    );
    write(
        &repo,
        "f.ts",
        "function fmt(x: number) { return x; }\nfunction renderCard(x: number) { return fmt(x); }\n",
    );
    build(&repo);

    let req_log = repo.join("judge-reqs.log");
    let script = format!(
        "#!/bin/sh\nwhile IFS= read -r line; do\n  printf '%s\\n' \"$line\" >> '{}'\n  printf '%s\\n' '{{\"decision\":\"duplicate\",\"similarity\":0.91}}'\ndone\n",
        req_log.display()
    );
    let bin = install_stub(&repo, &script);
    let rust_dir = repo.join("models/rust-6l");
    std::fs::create_dir_all(&rust_dir).unwrap();
    std::fs::write(rust_dir.join("model.safetensors"), "{}\n").unwrap();
    std::fs::write(
        repo.join("models/index.json"),
        r#"{"schema":1,"default":"python","languages":{"python":{"dir":"python-6l","threshold":0.52},"rust":{"dir":"rust-6l","threshold":0.53,"max_len":2048}}}"#,
    )
    .unwrap();

    let out = eg(&repo)
        .env("EG_JUDGE_BIN", &bin)
        .env("EG_ENGRAM_MODELS", repo.join("models"))
        .args([
            "reuse",
            "--all",
            "--min-confidence",
            "low",
            "--deep",
            "--explain",
        ])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(0));
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.contains("eg: judge: reviewed 2, rejected 0"),
        "{stderr}"
    );
    assert!(
        stderr.contains("skipped 1 unsupported-language"),
        "{stderr}"
    );
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(stdout.contains("judge_sim=0.910"), "{stdout}");
    let logged = std::fs::read_to_string(&req_log).unwrap();
    assert!(logged.contains("parse_item"), "{logged}");
    assert!(logged.contains("build_widget"), "{logged}");
    assert!(!logged.contains("renderCard"), "{logged}");
}

#[cfg(unix)]
#[test]
fn judge_cache_invalidates_when_index_json_threshold_changes() {
    let repo = temp_repo("reuse-judge-cache-inv");
    write(
        &repo,
        "a.py",
        "def normalize(value):\n    return value\n\ndef parse_token_value(value):\n    return normalize(value)\n",
    );
    write(
        &repo,
        "b.py",
        "def normalize(value):\n    return value\n\ndef parse_token_value_copy(value):\n    return normalize(value)\n",
    );
    build(&repo);

    let calls = repo.join("judge-calls");
    let script = format!(
        "#!/bin/sh\nprintf 'x\\n' >> '{}'\nwhile IFS= read -r _; do\n  printf '%s\\n' '{{\"decision\":\"distinct\",\"similarity\":0.4}}'\ndone\n",
        calls.display()
    );
    let bin = install_stub(&repo, &script);
    let run = || {
        eg(&repo)
            .env("EG_JUDGE_BIN", &bin)
            .env("EG_ENGRAM_MODELS", repo.join("models"))
            .args(["reuse", "--all", "--min-confidence", "low", "--deep"])
            .output()
            .unwrap()
    };
    assert_eq!(run().status.code(), Some(0));
    assert_eq!(std::fs::read_to_string(&calls).unwrap().lines().count(), 1);

    std::fs::write(
        repo.join("models/index.json"),
        r#"{"schema":1,"default":"python","languages":{"python":{"dir":"python-6l","checkpoint":"engram/python-6l","threshold":0.60,"max_len":512}}}"#,
    )
    .unwrap();
    assert_eq!(run().status.code(), Some(0));
    assert_eq!(
        std::fs::read_to_string(&calls).unwrap().lines().count(),
        2,
        "changing index.json threshold must invalidate judge cache"
    );
}
