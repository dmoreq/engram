//! Cross-repo parity test validating `engram` veto/syntax/registry behavior
//! matches `engram-judge-core` golden vectors.

#[test]
fn judge_core_parity_golden_vectors() {
    // 1. Python f-string inner expression tokenization parity:
    //    `f"val={x + 1}"` vs `f"val={x - 1}"` must NOT normalize to identical tokens.
    let a =
        engram::query::reuse::judge::veto::normalize_snippet("return f\"val={x + 1}\"", "python");
    let b =
        engram::query::reuse::judge::veto::normalize_snippet("return f\"val={x - 1}\"", "python");
    assert_ne!(a, b, "f-string inner operators must remain distinguishable");

    // 2. Single-site behavioral mutant veto parity:
    assert!(engram::query::reuse::judge::veto::single_site_veto(
        "fn check(x: i32) -> bool { x > 10 }",
        "fn check(x: i32) -> bool { x >= 10 }",
        "rust"
    ));
    assert!(!engram::query::reuse::judge::veto::single_site_veto(
        "fn sum_a(xs: &[i32]) -> i32 { xs.iter().sum() }",
        "fn sum_b(values: &[i32]) -> i32 { values.iter().sum() }",
        "rust"
    ));

    // 3. Syntax factor parity: one-liner penalty = 0.72, full function > 0.85
    let one_liner = engram::query::reuse::judge::syntax::syntax_factor(
        "fn foo() { 1 + 1 }",
        "fn bar() { println!(\"hello\"); }",
    );
    assert!((one_liner - 0.72).abs() < 1e-6, "got {one_liner}");

    let full_a = "fn total(xs: &[u32]) -> u32 {\n    let mut acc = 0;\n    for x in xs { acc += *x; }\n    acc\n}";
    let full_b = "fn sum_all(values: &[u32]) -> u32 {\n    let mut total = 0;\n    for value in values { total += *value; }\n    total\n}";
    let full = engram::query::reuse::judge::syntax::syntax_factor(full_a, full_b);
    assert!(full > 0.85, "got {full}");
}
