//! Integration tests: reuse section.

use super::common::*;

#[test]
fn reuse_empty_reports_zero_candidates() {
    let repo = temp_repo("reuse-empty");
    write(&repo, "a.py", "def unique_one():\n    return 1\n");
    build(&repo);
    let out = eg(&repo)
        .args(["reuse", "--all", "--min-confidence", "low"])
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert_eq!(out.status.code(), Some(0), "{stdout}");
    assert!(
        stdout.contains("eg: reuse — 0 duplication candidate(s) found"),
        "{stdout}"
    );
}

#[test]
fn reuse_detects_candidate_duplicates() {
    let repo = temp_repo("reuse-dupes");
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
        .args(["reuse", "--all", "--min-confidence", "low"])
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert_eq!(out.status.code(), Some(0), "{stdout}");
    assert!(
        stdout.contains("duplication candidate(s) found"),
        "{stdout}"
    );
    assert!(stdout.contains("parse_token"), "{stdout}");
    // Verify telemetry recorded the surfaced duplicate candidates
    let usage = eg(&repo).args(["usage", "--quality"]).output().unwrap();
    let usage_stdout = String::from_utf8_lossy(&usage.stdout);
    assert!(
        usage_stdout.contains("Anti-Reinvention: 1 duplicate candidates surfaced"),
        "{usage_stdout}"
    );
}

#[test]
fn search_outputs_interface_cards_and_callers_ranking() {
    let repo = temp_repo("search-cards");
    write(
        &repo,
        "util.py",
        "def popular_helper(x: int) -> int:\n    return x + 1\n\ndef lone_helper(x: int) -> int:\n    return x + 2\n",
    );
    write(
        &repo,
        "main.py",
        "from util import popular_helper\ndef run():\n    return popular_helper(1) + popular_helper(2)\n",
    );
    build(&repo);
    let out = eg(&repo).args(["search", "helper"]).output().unwrap();
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert_eq!(out.status.code(), Some(0), "{stdout}");
    assert!(
        stdout.contains(
            "util.py:1 function util.popular_helper def popular_helper(x: int) -> int [2L] [callers=1]"
        ),
        "{stdout}"
    );
    assert!(
        stdout.contains(
            "util.py:4 function util.lone_helper def lone_helper(x: int) -> int [2L] [callers=0]"
        ),
        "{stdout}"
    );
    let pop_idx = stdout.find("util.popular_helper").unwrap();
    let lone_idx = stdout.find("util.lone_helper").unwrap();
    assert!(
        pop_idx < lone_idx,
        "popular helper must rank ahead: {stdout}"
    );
}

#[test]
fn incremental_build_emits_reuse_hint_on_stderr() {
    let repo = temp_repo("build-reuse-hint");
    write(
        &repo,
        "core.py",
        "def transform_data(data: str):\n    return data.strip().lower()\n",
    );
    build(&repo);

    write(
        &repo,
        "extra.py",
        "def transform_data(data: str):\n    return data.strip().lower()\n",
    );
    let (code, _stdout, stderr) = build(&repo);
    assert_eq!(code, 0, "{stderr}");
    assert!(
        stderr.contains("eg: reuse-hint:"),
        "expected reuse hint on stderr: {stderr}"
    );
    assert!(stderr.contains("transform_data"), "{stderr}");
}

#[test]
fn reuse_scoped_path_filters_targets_and_no_duplicate_pairs() {
    let repo = temp_repo("reuse-scope-dedup");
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

    // Unscoped: exactly 1 candidate found (not duplicated as A->B and B->A)
    let out = eg(&repo)
        .args(["reuse", "--all", "--min-confidence", "low"])
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert_eq!(out.status.code(), Some(0), "{stdout}");
    assert!(
        stdout.contains("eg: reuse — 1 duplication candidate(s) found"),
        "must report exactly 1 candidate pair: {stdout}"
    );

    // Scoped to duplicate file b.py: reports candidate
    let out_b = eg(&repo)
        .args(["reuse", "b.py", "--min-confidence", "low"])
        .output()
        .unwrap();
    let stdout_b = String::from_utf8_lossy(&out_b.stdout);
    assert_eq!(out_b.status.code(), Some(0), "{stdout_b}");
    assert!(
        stdout_b.contains("eg: reuse — 1 duplication candidate(s) found"),
        "must report b.py duplicate: {stdout_b}"
    );

    // Scoped to the canonical file a.py: the named target still reports the
    // duplicate it has, pointing at b.py. Scoping decides which symbols are
    // targets, not which direction of the pair may be shown.
    let out_a = eg(&repo)
        .args(["reuse", "a.py", "--min-confidence", "low"])
        .output()
        .unwrap();
    let stdout_a = String::from_utf8_lossy(&out_a.stdout);
    assert_eq!(out_a.status.code(), Some(0), "{stdout_a}");
    assert!(
        stdout_a.contains("eg: reuse — 1 duplication candidate(s) found"),
        "named target must report its duplicate: {stdout_a}"
    );
    assert!(stdout_a.contains("in b.py:"), "{stdout_a}");

    // Negative: an unrelated file in the same scope stays empty.
    write(
        &repo,
        "c.py",
        "def render_url(base: str) -> str:\n    return base.upper()\n",
    );
    build(&repo);
    let out_c = eg(&repo)
        .args(["reuse", "c.py", "--min-confidence", "low"])
        .output()
        .unwrap();
    let stdout_c = String::from_utf8_lossy(&out_c.stdout);
    assert!(
        stdout_c.contains("eg: reuse — 0 duplication candidate(s) found"),
        "unrelated c.py must stay empty: {stdout_c}"
    );
}

#[test]
fn reuse_d1_callee_footprint_requires_resolved_callees() {
    let repo = temp_repo("reuse-d1");
    write(
        &repo,
        "core.py",
        "def helper1():\n    return 1\ndef helper2():\n    return 2\ndef helper3():\n    return 3\ndef canonical_pipeline():\n    return helper1() + helper2() + helper3()\n",
    );
    write(
        &repo,
        "main.py",
        "from core import canonical_pipeline\ndef run():\n    return canonical_pipeline() + canonical_pipeline()\n",
    );
    write(
        &repo,
        "dup.py",
        "from core import helper1, helper2, helper3\ndef duplicate_pipeline():\n    return helper1() + helper2() + helper3()\n",
    );
    build(&repo);

    let out = eg(&repo)
        .args(["reuse", "--all", "--min-confidence", "low"])
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert_eq!(out.status.code(), Some(0), "{stdout}");
    assert!(
        stdout.contains("duplicate_pipeline"),
        "must identify duplicate_pipeline: {stdout}"
    );
    assert!(
        stdout.contains("callee footprint"),
        "must be detected via D1 callee footprint: {stdout}"
    );
    assert!(
        stdout.contains("shared callees: [helper1, helper2, helper3]"),
        "must list shared resolved callees: {stdout}"
    );
}

#[test]
fn reuse_d3_raw_client_bypass_detects_matching_canonical_wrapper() {
    let repo = temp_repo("reuse-d3");
    write(
        &repo,
        "client.py",
        "import requests\ndef fetch_api(url: str):\n    return requests.get(url)\n",
    );
    write(
        &repo,
        "app.py",
        "from client import fetch_api\ndef run_a():\n    return fetch_api('http://a')\ndef run_b():\n    return fetch_api('http://b')\n",
    );
    write(
        &repo,
        "bypass.py",
        "import requests\ndef rogue_fetch(endpoint: str):\n    return requests.get(endpoint)\n",
    );
    write(
        &repo,
        "other.py",
        "import requests\ndef post_data(endpoint: str):\n    return requests.post(endpoint)\n",
    );
    build(&repo);

    let out = eg(&repo)
        .args(["reuse", "--all", "--min-confidence", "low"])
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert_eq!(out.status.code(), Some(0), "{stdout}");
    assert!(
        stdout.contains("rogue_fetch"),
        "must identify rogue_fetch: {stdout}"
    );
    assert!(
        stdout.contains("bypasses canonical client 'client.fetch_api'"),
        "must detect D3 raw client bypass: {stdout}"
    );
    assert!(
        stdout.contains("raw external client requests.get"),
        "must display raw external client requests.get: {stdout}"
    );
    assert!(
        !stdout.contains("post_data"),
        "post_data calling requests.post must not match requests.get wrapper: {stdout}"
    );
}

#[test]
fn reuse_journals_surfaced_candidate_ids() {
    let repo = temp_repo("reuse-journal-ids");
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
        .args(["reuse", "--all", "--min-confidence", "low"])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(0));

    // The invocation line carries the surfaced identities so the dashboard can
    // report per-candidate usage.
    let log = fs::read_to_string(repo.join(".engram/usage.log")).unwrap();
    let last = log.lines().last().expect("journal line");
    let val: serde_json::Value = serde_json::from_str(last).unwrap();
    let candidates = val["args"]["candidates"].as_str().unwrap_or("");
    assert!(
        candidates.contains("parse_token->") || candidates.contains("->parse_token"),
        "candidate ids missing: {last}"
    );
    assert!(
        candidates.lines().count() >= 1,
        "at least one surfaced id: {last}"
    );
    assert_eq!(val["mode"], "scan", "typed mode: {last}");
    assert_eq!(val["truncated"], false, "typed truncation: {last}");
    let reuse = &val["reuse"];
    let provisional = reuse["provisional"].as_u64().unwrap_or(0);
    let low = reuse["low"].as_u64().unwrap_or(0);
    let medium = reuse["medium"].as_u64().unwrap_or(0);
    let high = reuse["high"].as_u64().unwrap_or(0);
    assert!(
        provisional + low + medium + high >= 1,
        "typed confidence counts missing: {last}"
    );
    for key in ["guarded_out", "below_threshold", "omitted", "capped"] {
        assert!(reuse[key].as_u64().is_some(), "missing {key}: {last}");
    }
}

#[test]
fn reuse_diff_scoped_default_and_clean_tree_tip() {
    let repo = temp_repo("reuse-diff-scope");
    std::process::Command::new("git")
        .args(["init", "-q"])
        .current_dir(&repo)
        .status()
        .unwrap();
    std::process::Command::new("git")
        .args(["config", "user.email", "t@example.com"])
        .current_dir(&repo)
        .status()
        .unwrap();
    std::process::Command::new("git")
        .args(["config", "user.name", "t"])
        .current_dir(&repo)
        .status()
        .unwrap();
    write(
        &repo,
        "a.py",
        "def compute_total(items):\n    total = 0\n    for item in items:\n        total += item\n    return total\n",
    );
    std::process::Command::new("git")
        .args(["add", "a.py"])
        .current_dir(&repo)
        .status()
        .unwrap();
    std::process::Command::new("git")
        .args(["commit", "-q", "-m", "init"])
        .current_dir(&repo)
        .status()
        .unwrap();
    build(&repo);

    let clean = eg(&repo).args(["reuse"]).output().unwrap();
    assert_eq!(clean.status.code(), Some(0));
    let clean_err = String::from_utf8_lossy(&clean.stderr);
    assert!(clean_err.contains("pass --all"), "{clean_err}");

    write(
        &repo,
        "b.py",
        "def sum_values(records):\n    acc = 0\n    for rec in records:\n        acc += rec\n    return acc\n",
    );
    build(&repo);
    let dirty = eg(&repo).args(["reuse"]).output().unwrap();
    assert_eq!(dirty.status.code(), Some(0));
    let dirty_out = String::from_utf8_lossy(&dirty.stdout);
    assert!(dirty_out.contains("sum_values"), "{dirty_out}");
}

#[test]
fn scan_sanitizes_echoed_input() {
    let repo = temp_repo("reuse-sanitize");
    write(&repo, "a.py", "def unique_one():\n    return 1\n");
    build(&repo);
    let out = eg(&repo).args(["reuse", "missing\n.py"]).output().unwrap();
    assert_eq!(out.status.code(), Some(1));
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains(r"missing\n.py"), "{stderr}");
    assert!(!stderr.contains("missing\n.py"), "{stderr}");
}

#[test]
fn reuse_min_confidence_filters_low() {
    let repo = temp_repo("reuse-min-confidence-low");
    let mut source = String::new();
    for i in 0..7 {
        source.push_str(&format!("def h{i}():\n    return {i}\n"));
    }
    source.push_str("def big():\n    return h0() + h1() + h2() + h3() + h4() + h5() + h6()\n");
    write(&repo, "a.py", &source);
    write(
        &repo,
        "b.py",
        "from a import h0, h1, h2\ndef small():\n    return h0() + h1() + h2()\n",
    );
    build(&repo);
    let all = eg(&repo)
        .args(["reuse", "--all", "--min-confidence", "low"])
        .output()
        .unwrap();
    let all_stdout = String::from_utf8_lossy(&all.stdout);
    assert!(all_stdout.contains("confidence=low"), "{all_stdout}");

    let filtered = eg(&repo)
        .args(["reuse", "--all", "--min-confidence", "provisional"])
        .output()
        .unwrap();
    let filtered_stdout = String::from_utf8_lossy(&filtered.stdout);
    assert!(
        filtered_stdout.contains("below threshold"),
        "expected filtered summary: {filtered_stdout}"
    );
}
