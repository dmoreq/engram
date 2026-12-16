//! Opt-D3 integration tests: Layer 1 AST short-circuit + Layer 2 `--deep` lazy-embed.

use super::common::*;
use super::judge_batch::install_stub;

#[cfg(unix)]
#[test]
fn build_rejects_embed_flag_and_never_invokes_judge() {
    let repo = temp_repo("opt-d3-build-no-embed");
    write(&repo, "a.py", "def helper_one(x):\n    return x + 1\n");

    let called = repo.join("judge-called");
    let script = format!("#!/bin/sh\necho called >> '{}'\nexit 1\n", called.display());
    let bin = install_stub(&repo, &script);

    let bad = eg(&repo)
        .env("EG_JUDGE_BIN", &bin)
        .env("EG_ENGRAM_MODELS", repo.join("models"))
        .args(["build", "--embed"])
        .output()
        .unwrap();
    assert_eq!(bad.status.code(), Some(2), "build --embed must exit 2");
    assert!(
        !called.exists(),
        "eg build --embed must never spawn eg-judge"
    );

    let ok = eg(&repo)
        .env("EG_JUDGE_BIN", &bin)
        .env("EG_ENGRAM_MODELS", repo.join("models"))
        .args(["build"])
        .output()
        .unwrap();
    assert_eq!(ok.status.code(), Some(0));
    assert!(!called.exists(), "eg build must never spawn eg-judge");
}

#[cfg(unix)]
#[test]
fn build_carries_forward_symbol_embeddings_on_unchanged_symbols() {
    let repo = temp_repo("opt-d3-carry-forward");
    write(
        &repo,
        "alpha.py",
        "def compute_total(items):\n    total = 0\n    for item in items:\n        total += item\n    return total\n",
    );
    let script = "#!/bin/sh\nwhile IFS= read -r _; do\n  printf '%s\\n' '{\"dim\":4,\"embedding\":[0.5,0.5,0.5,0.5]}'\ndone\n";
    let bin = install_stub(&repo, script);

    assert_eq!(
        eg(&repo).args(["build"]).output().unwrap().status.code(),
        Some(0)
    );
    assert_eq!(
        eg(&repo)
            .env("EG_JUDGE_BIN", &bin)
            .env("EG_ENGRAM_MODELS", repo.join("models"))
            .args(["reuse", "--all", "--deep"])
            .output()
            .unwrap()
            .status
            .code(),
        Some(0)
    );

    write(&repo, "extra.py", "def tiny():\n    return 1\n");
    assert_eq!(
        eg(&repo)
            .env("EG_JUDGE_BIN", repo.join("missing-bin"))
            .args(["build"])
            .output()
            .unwrap()
            .status
            .code(),
        Some(0)
    );

    let doc = eg(&repo)
        .env("EG_JUDGE_BIN", &bin)
        .env("EG_ENGRAM_MODELS", repo.join("models"))
        .args(["doctor"])
        .output()
        .unwrap();
    let doc_out = String::from_utf8_lossy(&doc.stdout);
    assert!(
        doc_out.contains("embedded=1/1"),
        "unchanged symbol embedding must carry forward: {doc_out}"
    );
}

#[cfg(unix)]
#[test]
fn deep_bypasses_authoritative_layer1_and_arbitrates_d2() {
    let repo = temp_repo("opt-d3-short-circuit");
    // D4 pass-through wrapper + D2 interface-token pair + High D1 callee footprint pair.
    write(
        &repo,
        "core.py",
        "def leaf_a(x):\n    return x + 1\n\ndef leaf_b(x):\n    return x + 2\n\ndef leaf_c(x):\n    return x + 3\n\ndef canon_fn(x):\n    a = leaf_a(x)\n    b = leaf_b(a)\n    return leaf_c(b)\n\ndef canon_call(x):\n    return canon_fn(x)\n\ndef parse_user_token_record(user_id, token_val, scope_name):\n    return f'{user_id}:{token_val}:{scope_name}'\n",
    );
    write(
        &repo,
        "dup.py",
        "from core import leaf_a, leaf_b, leaf_c, canon_fn\n\ndef wrapper_fn(x):\n    return canon_fn(x)\n\ndef high_d1_clone(x):\n    a = leaf_a(x)\n    b = leaf_b(a)\n    return leaf_c(b)\n\ndef parse_user_token_entry(user_id, token_val, scope_name):\n    return 42\n",
    );
    build(&repo);

    // Judge always votes `distinct`: authoritative Layer 1 (D4, High D1) must
    // survive while ambiguous D2 is arbitrated and rejected.
    let req_log = repo.join("judge-reqs.log");
    let script = format!(
        "#!/bin/sh\nwhile IFS= read -r line; do\n  printf '%s\\n' \"$line\" >> '{}'\n  case \"$line\" in\n    *\"text_a\"*) printf '%s\\n' '{{\"decision\":\"distinct\",\"similarity\":0.10}}' ;;\n    *) printf '%s\\n' '{{\"dim\":4,\"embedding\":[0.5,0.5,0.5,0.5]}}' ;;\n  esac\ndone\n",
        req_log.display()
    );
    let bin = install_stub(&repo, &script);

    let out = eg(&repo)
        .env("EG_JUDGE_BIN", &bin)
        .env("EG_ENGRAM_MODELS", repo.join("models"))
        .args([
            "reuse",
            "dup.py",
            "--min-confidence",
            "low",
            "--deep",
            "--explain",
        ])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(0));
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        stdout.contains("wrapper_fn"),
        "D4 must bypass judge rejection: {stdout}"
    );
    assert!(
        stdout.contains("high_d1_clone"),
        "High D1 must bypass judge rejection: {stdout}"
    );
    assert!(
        !stdout.contains("parse_user_token_entry"),
        "ambiguous D2 must be arbitrated and rejected: {stdout}"
    );

    let logged = std::fs::read_to_string(&req_log).unwrap();
    assert!(
        logged.contains("parse_user_token_entry"),
        "D2 pair must be sent to judge: {logged}"
    );
    assert!(
        !logged.contains("wrapper_fn"),
        "D4 wrapper must not be sent for similarity rejection: {logged}"
    );
    assert!(
        !logged.contains("high_d1_clone"),
        "High D1 must not be sent for similarity rejection: {logged}"
    );
}

#[cfg(unix)]
#[test]
fn deep_lazily_embeds_and_detects_d5_cold_and_warm() {
    let repo = temp_repo("opt-d3-lazy-d5");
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
    build(&repo);

    let embed_calls = repo.join("embed-calls.log");
    let script = format!(
        "#!/bin/sh\nwhile IFS= read -r line; do\n  case \"$line\" in\n    *\"text_a\"*) printf '%s\\n' '{{\"decision\":\"duplicate\",\"similarity\":0.92}}' ;;\n    *) printf '%s\\n' \"$line\" >> '{}'; printf '%s\\n' '{{\"dim\":4,\"embedding\":[0.5,0.5,0.5,0.5]}}' ;;\n  esac\ndone\n",
        embed_calls.display()
    );
    let bin = install_stub(&repo, &script);

    // Cold run: lazily populates symbol_embeddings and catches D5 clone.
    let cold = eg(&repo)
        .env("EG_JUDGE_BIN", &bin)
        .env("EG_ENGRAM_MODELS", repo.join("models"))
        .args(["reuse", "beta.py", "--deep", "--explain"])
        .output()
        .unwrap();
    assert_eq!(cold.status.code(), Some(0));
    let cold_out = String::from_utf8_lossy(&cold.stdout);
    assert!(cold_out.contains("detector=D5"), "cold D5: {cold_out}");
    let cold_embeds = std::fs::read_to_string(&embed_calls)
        .unwrap()
        .lines()
        .count();
    assert!(cold_embeds > 0, "cold run must embed missing symbols");

    // Warm run: embeddings already persisted, zero new embed calls.
    let warm = eg(&repo)
        .env("EG_JUDGE_BIN", &bin)
        .env("EG_ENGRAM_MODELS", repo.join("models"))
        .args(["reuse", "beta.py", "--deep", "--explain"])
        .output()
        .unwrap();
    assert_eq!(warm.status.code(), Some(0));
    let warm_out = String::from_utf8_lossy(&warm.stdout);
    assert!(warm_out.contains("detector=D5"), "warm D5: {warm_out}");
    let warm_embeds = std::fs::read_to_string(&embed_calls)
        .unwrap()
        .lines()
        .count();
    assert_eq!(
        warm_embeds, cold_embeds,
        "warm run must reuse persisted symbol_embeddings"
    );
}

#[test]
fn search_uses_pure_fts5_and_to_or_fallback() {
    let repo = temp_repo("opt-d3-search-fts");
    write(
        &repo,
        "svc.py",
        "def fetch_user_profile(uid):\n    return uid\n\ndef load_account_summary(uid):\n    return uid\n",
    );
    build(&repo);

    // Multi-term query where no symbol contains both tokens: FTS5 AND -> OR fallback
    // still returns matching symbols without any hybrid embedding fallback.
    let out = eg(&repo)
        .args(["search", "profile summary"])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(0));
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(stdout.contains("fetch_user_profile"), "{stdout}");
    assert!(stdout.contains("load_account_summary"), "{stdout}");
}

#[cfg(unix)]
#[test]
fn upsert_symbol_embeddings_guards_symlink_lock_and_stale_snapshot() {
    use engram::db::{
        upsert_symbol_embeddings, BuildLock, SymbolEmbeddingRow, UpsertEmbeddingsOutcome,
        VerifiedEmbeddingRow,
    };

    let repo = temp_repo("opt-d3-upsert-guards");
    write(
        &repo,
        "a.py",
        "def compute_total(items):\n    total = 0\n    for item in items:\n        total += item\n    return total\n",
    );
    build(&repo);

    let conn = engram::db::open_for_query(&repo).unwrap();
    let (sym_id, line_start, line_end): (i64, i64, i64) = conn
        .query_row(
            "SELECT id, line_start, line_end FROM symbols WHERE qualname = 'a.compute_total'",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .unwrap();
    drop(conn);

    let row = VerifiedEmbeddingRow {
        row: SymbolEmbeddingRow {
            symbol_id: sym_id,
            lang: "python".to_string(),
            model_stamp: "stub".to_string(),
            body_hash: 1,
            dim: 4,
            vec: vec![0u8; 8],
        },
        file_path: "a.py".to_string(),
        line_start,
        line_end,
    };

    // 1. StaleSnapshot on BUILT_AT mismatch
    let stale = upsert_symbol_embeddings(&repo, Some("wrong-built-at"), std::slice::from_ref(&row))
        .unwrap();
    assert_eq!(stale, UpsertEmbeddingsOutcome::StaleSnapshot);

    // 2. LockBusy when BuildLock is held
    let lock = BuildLock::acquire(&repo).unwrap();
    let busy = upsert_symbol_embeddings(&repo, None, std::slice::from_ref(&row)).unwrap();
    assert_eq!(busy, UpsertEmbeddingsOutcome::LockBusy);
    drop(lock);

    // 3. Symlink rejection on index.db
    let idx = repo.join(".engram/index.db");
    let target = repo.join("outside.db");
    std::fs::copy(&idx, &target).unwrap();
    std::fs::remove_file(&idx).unwrap();
    std::os::unix::fs::symlink(&target, &idx).unwrap();
    assert!(upsert_symbol_embeddings(&repo, None, &[row]).is_err());
}

#[test]
fn git_status_source_entries_ignores_hijacked_git_dir_env() {
    let repo = temp_repo("opt-d3-git-dir-hijack");
    assert!(std::process::Command::new("git")
        .current_dir(&repo)
        .args(["init", "-q"])
        .status()
        .unwrap()
        .success());
    write(&repo, "a.py", "def alpha(x):\n    return x + 1\n");
    std::process::Command::new("git")
        .current_dir(&repo)
        .args(["add", "a.py"])
        .status()
        .unwrap();
    std::process::Command::new("git")
        .current_dir(&repo)
        .args([
            "-c",
            "user.name=t",
            "-c",
            "user.email=t@e",
            "commit",
            "-q",
            "-m",
            "init",
        ])
        .status()
        .unwrap();
    write(&repo, "b.py", "def orphan_helper(x):\n    return x + 2\n");
    build(&repo);

    let out = eg(&repo)
        .env("GIT_DIR", repo.join("nonexistent-git-dir"))
        .args(["reuse", "--min-confidence", "low"])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(0));
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        stdout.contains("orphan_helper"),
        "GIT_DIR hijack must not hide diff-scoped reuse: {stdout}"
    );
}

#[cfg(unix)]
#[test]
fn deep_lazily_embeds_over_32_symbols_across_batches_without_sqlite_busy() {
    let repo = temp_repo("opt-d3-multi-batch");
    let mut src = String::new();
    for i in 0..40 {
        src.push_str(&format!(
            "def batch_fn_{i}(items):\n    acc = {i}\n    for x in items:\n        acc += x\n    return acc\n\n"
        ));
    }
    write(&repo, "many.py", &src);
    build(&repo);

    let script = "#!/bin/sh\nexec python3 -c '\nimport json, sys\nfor line in sys.stdin:\n    d = json.loads(line)\n    if \"texts\" in d:\n        print(json.dumps({\"embeddings\": [[0.25, 0.25, 0.25, 0.25] for _ in d[\"texts\"]]}), flush=True)\n    elif \"text\" in d:\n        print(json.dumps({\"embedding\": [0.25, 0.25, 0.25, 0.25]}), flush=True)\n    else:\n        print(json.dumps({\"decision\": \"distinct\", \"similarity\": 0.1}), flush=True)\n'\n";
    let bin = install_stub(&repo, script);

    let out = eg(&repo)
        .env("EG_JUDGE_BIN", &bin)
        .env("EG_ENGRAM_MODELS", repo.join("models"))
        .args(["reuse", "many.py", "--deep", "--explain"])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(0));

    let conn = engram::db::open_for_query(&repo).unwrap();
    let emb_count: i64 = conn
        .query_row("SELECT COUNT(*) FROM symbol_embeddings", [], |r| r.get(0))
        .unwrap();
    assert_eq!(emb_count, 40, "all 40 symbols (>32 batch) must persist");
}
