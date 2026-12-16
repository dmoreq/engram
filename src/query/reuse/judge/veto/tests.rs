//! Unit tests for the deterministic single-site veto.

use super::single_site_veto;

fn py(a: &str, b: &str) -> bool {
    single_site_veto(a, b, "python")
}

fn rs(a: &str, b: &str) -> bool {
    single_site_veto(a, b, "rust")
}

#[test]
fn arithmetic_swap() {
    assert!(py("x = a + b", "x = a - b"));
}

#[test]
fn comparison_swap() {
    assert!(rs("if n >= 3 {}", "if n > 3 {}"));
}

#[test]
fn equality_swap() {
    assert!(py("if a == b:", "if a != b:"));
}

#[test]
fn logical_and_or() {
    assert!(py("return a and b", "return a or b"));
}

#[test]
fn logical_symbolic() {
    assert!(rs("let ok = a && b;", "let ok = a || b;"));
}

#[test]
fn multi_clause_uniform_boolop() {
    assert!(py("return a and b and c", "return a or b or c"));
}

#[test]
fn is_not_insert() {
    assert!(py("return a is b", "return a is not b"));
}

#[test]
fn not_in_insert() {
    assert!(py("return a in b", "return a not in b"));
}

#[test]
fn leading_negation() {
    assert!(py("if flag:", "if not flag:"));
}

#[test]
fn rust_bang_negation() {
    assert!(rs("if ok {}", "if !ok {}"));
}

#[test]
fn numeric_literal() {
    assert!(py("return f(x + 1)", "return f(x + 2)"));
}

#[test]
fn boolean_literal() {
    assert!(py("return True", "return False"));
}

#[test]
fn alpha_renamed_operator_swap() {
    assert!(rs(
        "fn f(alpha: i32) -> i32 { alpha + 1 }",
        "fn g(beta: i32) -> i32 { beta - 1 }"
    ));
}

#[test]
fn redundant_parentheses() {
    assert!(py("if (a > b):", "if a >= b:"));
}

#[test]
fn identical_is_not_vetoed() {
    assert!(!py("return a + b", "return a + b"));
}

#[test]
fn pure_rename_is_not_vetoed() {
    assert!(!py(
        "def f(alpha):\n    return alpha",
        "def g(beta):\n    return beta"
    ));
}

#[test]
fn structural_rewrite_is_not_vetoed() {
    assert!(!py(
        "def f(xs):\n    out = []\n    for x in xs:\n        out.append(x)\n    return out",
        "def f(xs):\n    return [x for x in xs]"
    ));
}

#[test]
fn unrelated_functions_are_not_vetoed() {
    assert!(!py(
        "def f(a):\n    return a + 1",
        "def g(b):\n    print(b)"
    ));
}

#[test]
fn comment_only_change_is_not_vetoed() {
    assert!(!py("# one\nreturn a + b", "# two\nreturn a + b"));
}

#[test]
fn string_literal_swap_is_vetoed() {
    assert!(py("return 'GET'", "return 'DELETE'"));
    assert!(py("return 'a + b'", "return 'a - b'"));
    assert!(!py("return 'GET'", "return \"GET\""));
}

#[test]
fn python_triple_quoted_and_rust_raw_strings_veto() {
    assert!(py("return \"\"\"GET\"\"\"", "return \"\"\"POST\"\"\""));
    assert!(rs("let s = r#\"GET\"#;", "let s = r#\"DELETE\"#;"));
    assert!(!rs("let s = r#\"GET\"#;", "let s = \"GET\";"));
    assert!(single_site_veto(
        "function a() { return 'GET'; }",
        "function b() { return 'DELETE'; }",
        "typescript"
    ));
    assert!(single_site_veto(
        "function a() { return `GET`; }",
        "function b() { return `DELETE`; }",
        "typescript"
    ));
}

#[test]
fn unary_minus_digit_folding_vetoes_sign_flip() {
    assert!(py("def f(x):\n    return -1", "def g(y):\n    return 1"));
    assert!(rs(
        "fn f(x: i32) -> i32 { x + -1 }",
        "fn g(y: i32) -> i32 { y + 1 }"
    ));
    assert!(py("return -1_000.5", "return 1_000.5"));
    assert!(py("return \"\"\"doc\"\"\"", "return \"\"\"other\"\"\""));
    assert!(rs("let s = r#\"raw\"#;", "let s = r#\"other\"#;"));
}

#[test]
fn two_site_operator_and_literal_mutants_are_vetoed() {
    assert!(py(
        "def f(xs, limit):\n    total = 0\n    for x in xs:\n        if x > limit:\n            total = total + x\n    return total",
        "def g(ys, cap):\n    total = 1\n    for y in ys:\n        if y <= cap:\n            total = total + y\n    return total"
    ));
}

#[test]
fn three_site_mutant_is_vetoed_but_four_site_is_not() {
    let base = "fn f(a: i32, b: i32, c: i32) -> i32 { let mut s = 0; if a > 0 && b < 10 && c == 1 { s = a + b; } s }";
    let three = "fn g(x: i32, y: i32, z: i32) -> i32 { let mut t = 0; if x >= 0 && y <= 10 && z != 1 { t = x + y; } t }";
    let four = "fn h(x: i32, y: i32, z: i32) -> i32 { let mut t = 0; if x >= 0 && y <= 10 && z != 1 { t = x - y; } t }";
    assert!(rs(base, three));
    assert!(!rs(base, four));
}

#[test]
fn python_fstring_and_docstring_whitespace_preserve_single_site_veto() {
    let orig = "def sentinel_structure(value: Any, target: Any) -> Any:\n    \"\"\"Restore a sentinel from its name.\n\n    .. versionadded:: NEXT\n    \"\"\"\n    if isinstance(value, str) and value == target.__name__:\n        return target\n    raise CattrsError(f\"{value!r} is not the name of sentinel {target!r}\")";
    let mutant = "def sentinel_structure(value_d341: Any, target_d340: Any) -> Any:\n    \"\"\"Restore a sentinel from its name.\n\n    .. versionadded:: NEXT\n    \"\"\"\n    if isinstance(value_d341, str) and value_d341 != target_d340.__name__:\n        return target_d340\n    raise CattrsError(f'{value_d341!r} is not the name of sentinel {target_d340!r}')";
    assert!(py(orig, mutant));
    assert!(py(
        "def send_get(u):\n    return req(f\"GET {u}\")",
        "def send_post(v):\n    return req(f\"POST {v}\")"
    ));
    assert!(!py(
        "def send_get(u):\n    return req(f\"GET {u}\")",
        "def send_get(v):\n    return req(f\"GET {v}\")"
    ));
}
