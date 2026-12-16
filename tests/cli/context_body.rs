//! Integration tests for FS-3: `[NL]` line-cost tags and `eg context --body`.

use super::common::*;

#[test]
fn line_cost_tags_and_context_body_flag() {
    let repo = temp_repo("fs3-line-cost-body");
    let mut long_body = String::from("def long_fn():\n");
    for i in 1..=205 {
        long_body.push_str(&format!("    x_{i} = {i}\n"));
    }
    write(
        &repo,
        "mod.py",
        &format!(
            "def multi():\n    a = 1\n    b = 2\n    c = 3\n    return a + b + c\n\n{long_body}"
        ),
    );
    build(&repo);

    let sym = eg(&repo).args(["symbols", "mod.py"]).output().unwrap();
    assert_eq!(sym.status.code(), Some(0));
    let sym_out = String::from_utf8_lossy(&sym.stdout);
    assert!(
        sym_out.contains("mod.py:1 function mod.multi [5L]"),
        "{sym_out}"
    );

    let search = eg(&repo).args(["search", "multi"]).output().unwrap();
    assert_eq!(search.status.code(), Some(0));
    let search_out = String::from_utf8_lossy(&search.stdout);
    assert!(
        search_out.contains("[5L] [callers=0]"),
        "expected [5L] before [callers=0]: {search_out}"
    );

    let ctx_body = eg(&repo)
        .args(["context", "multi", "--body", "--max-lines", "2"])
        .output()
        .unwrap();
    assert_eq!(ctx_body.status.code(), Some(0));
    let body_out = String::from_utf8_lossy(&ctx_body.stdout);
    assert!(
        body_out.contains("mod.py:1-5 function mod.multi [5L]"),
        "{body_out}"
    );
    assert!(
        body_out.contains("body:\ndef multi():\n    a = 1\n... truncated (+3 lines)"),
        "{body_out}"
    );

    // --max-lines 0 clamps to 1.
    let clamped_min = eg(&repo)
        .args(["context", "multi", "--body", "--max-lines", "0"])
        .output()
        .unwrap();
    assert_eq!(clamped_min.status.code(), Some(0));
    let min_out = String::from_utf8_lossy(&clamped_min.stdout);
    assert!(
        min_out.contains("body:\ndef multi():\n... truncated (+4 lines)"),
        "{min_out}"
    );

    // --max-lines > 200 clamps to 200.
    let clamped_max = eg(&repo)
        .args(["context", "long_fn", "--body", "--max-lines", "999"])
        .output()
        .unwrap();
    assert_eq!(clamped_max.status.code(), Some(0));
    let max_out = String::from_utf8_lossy(&clamped_max.stdout);
    assert!(max_out.contains("... truncated (+6 lines)"), "{max_out}");

    // Shortened file where lines.len() < def.line handled gracefully without panicking.
    write(&repo, "mod.py", "# shortened\n");
    let shortened = eg(&repo)
        .args(["context", "long_fn", "--body"])
        .output()
        .unwrap();
    assert_eq!(shortened.status.code(), Some(0));
    let shortened_out = String::from_utf8_lossy(&shortened.stdout);
    assert!(
        shortened_out.contains("body: (unavailable: file shortened)"),
        "{shortened_out}"
    );

    // Missing file handled gracefully without panicking.
    std::fs::remove_file(repo.join("mod.py")).unwrap();
    let missing = eg(&repo)
        .args(["context", "multi", "--body"])
        .output()
        .unwrap();
    assert_eq!(missing.status.code(), Some(0));
    let missing_out = String::from_utf8_lossy(&missing.stdout);
    assert!(missing_out.contains("body: (missing)"), "{missing_out}");

    // Symlink escape rejected.
    #[cfg(unix)]
    {
        let outside = repo.parent().unwrap().join("fs3-outside.py");
        std::fs::write(&outside, "def secret():\n    return 42\n").unwrap();
        std::os::unix::fs::symlink(&outside, repo.join("mod.py")).unwrap();
        let escaped = eg(&repo)
            .args(["context", "multi", "--body"])
            .output()
            .unwrap();
        assert_eq!(escaped.status.code(), Some(0));
        let escaped_out = String::from_utf8_lossy(&escaped.stdout);
        assert!(
            escaped_out.contains("body: (rejected: path outside repository root)"),
            "{escaped_out}"
        );
        let _ = std::fs::remove_file(&outside);
    }
}

#[test]
fn context_batch_fail_fast_and_max_bytes_on_context_and_search() {
    let repo = fixture("context-batch-bytes");
    write(
        &repo,
        "alpha.py",
        "def helper_one(x):\n    return x + 1\n\ndef helper_two(y):\n    return helper_one(y) + 2\n",
    );
    assert!(eg(&repo).arg("build").output().unwrap().status.success());

    // Batch context returns both symbols separated by `---`
    let batch = eg(&repo)
        .args(["context", "helper_one", "helper_two"])
        .output()
        .unwrap();
    assert_eq!(batch.status.code(), Some(0));
    let batch_out = String::from_utf8_lossy(&batch.stdout);
    assert!(batch_out.contains("alpha.helper_one"), "{batch_out}");
    assert!(batch_out.contains("---"), "{batch_out}");
    assert!(batch_out.contains("alpha.helper_two"), "{batch_out}");

    // Fail-fast when any symbol in batch is missing
    let missing = eg(&repo)
        .args(["context", "helper_one", "does_not_exist"])
        .output()
        .unwrap();
    assert_eq!(missing.status.code(), Some(1));

    // --max-bytes caps context output at clean line boundary
    let capped_ctx = eg(&repo)
        .args([
            "context",
            "helper_one",
            "helper_two",
            "--body",
            "--max-bytes",
            "160",
        ])
        .output()
        .unwrap();
    assert_eq!(capped_ctx.status.code(), Some(0));
    let ctx_str = String::from_utf8_lossy(&capped_ctx.stdout);
    assert!(
        ctx_str.len() <= 160,
        "len={} > 160:\n{ctx_str}",
        ctx_str.len()
    );
    assert!(ctx_str.contains("[budget capped:"), "{ctx_str}");

    // --max-bytes caps search output at clean line boundary
    let capped_search = eg(&repo)
        .args(["search", "helper", "--max-bytes", "128"])
        .output()
        .unwrap();
    assert_eq!(capped_search.status.code(), Some(0));
    let search_str = String::from_utf8_lossy(&capped_search.stdout);
    assert!(
        search_str.len() <= 128,
        "len={} > 128:\n{search_str}",
        search_str.len()
    );
    assert!(search_str.contains("[budget capped:"), "{search_str}");
}

#[test]
fn ppr_ranked_symbols_seed_diff_and_context_overloads_and_ego() {
    let repo = temp_repo("ppr-ego-phase2");
    write(
        &repo,
        "src/lib.rs",
        "\
pub struct Val(i32);
impl From<i32> for Val {
    fn from(v: i32) -> Self { Val(v) }
}
impl From<u32> for Val {
    fn from(v: u32) -> Self { Val(v as i32) }
}
pub fn core_hub(x: i32) -> i32 { x + 1 }
pub fn mid_step(x: i32) -> i32 { core_hub(x) }
pub fn entry_top(x: i32) -> i32 { mid_step(x) }
",
    );
    write(
        &repo,
        "src/a_leaf.rs",
        "pub fn alpha_leaf_a() -> i32 { 1 }\npub fn alpha_leaf_b() -> i32 { 2 }\n",
    );
    build(&repo);

    // 1. --ranked prioritizes core_hub over alphabetical a_leaf and respects budget.
    let ranked = eg(&repo)
        .args(["symbols", ".", "--ranked", "--max-tokens", "200"])
        .output()
        .unwrap();
    assert_eq!(ranked.status.code(), Some(0));
    let ranked_out = String::from_utf8_lossy(&ranked.stdout);
    assert!(ranked_out.contains("eg: ranked symbols ."), "{ranked_out}");
    assert!(ranked_out.contains("core_hub"), "{ranked_out}");

    // 2. --seed focuses on seeded neighborhood.
    let seeded = eg(&repo)
        .args(["symbols", ".", "--seed", "entry_top", "--max-tokens", "200"])
        .output()
        .unwrap();
    assert_eq!(seeded.status.code(), Some(0));
    let seeded_out = String::from_utf8_lossy(&seeded.stdout);
    assert!(seeded_out.contains("entry_top"), "{seeded_out}");

    // 3. Qualified same-file overloads (`src::Val::from`) resolve with exit 0.
    let overload = eg(&repo)
        .args(["context", "src::Val::from", "--body"])
        .output()
        .unwrap();
    assert_eq!(
        overload.status.code(),
        Some(0),
        "qualified same-file overloads must exit 0: {}",
        String::from_utf8_lossy(&overload.stderr)
    );
    let overload_out = String::from_utf8_lossy(&overload.stdout);
    assert!(overload_out.contains("src.Val.from"), "{overload_out}");

    // 4. Multi-seed context reports 2-hop bridge and --hops 2 reports 2-hop hubs.
    let ego = eg(&repo)
        .args(["context", "entry_top", "core_hub", "--hops", "2"])
        .output()
        .unwrap();
    assert_eq!(ego.status.code(), Some(0));
    let ego_out = String::from_utf8_lossy(&ego.stdout);
    assert!(
        ego_out.contains("bridges (")
            && ego_out.contains("src.entry_top -> src.mid_step -> src.core_hub"),
        "{ego_out}"
    );
    assert!(
        eg(&repo)
            .args(["context", "core_hub", "--hops", "3"])
            .output()
            .unwrap()
            .status
            .code()
            == Some(2)
    );
}
