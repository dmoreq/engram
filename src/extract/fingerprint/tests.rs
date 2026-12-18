use super::*;

#[test]
fn trivial_passthrough_positive_and_negative() {
    let py_yes = "def wrapper(a, b):\n    return inner(a, b)\n";
    let p = crate::parse::parse_source(py_yes.as_bytes(), Lang::Python).unwrap();
    let fn_node = p.tree.root_node().named_child(0).unwrap();
    assert!(is_trivial_passthrough(
        Lang::Python,
        fn_node,
        py_yes.as_bytes()
    ));

    let py_no = "def wrapper(a, b):\n    return inner(a, b + 1)\n";
    let p2 = crate::parse::parse_source(py_no.as_bytes(), Lang::Python).unwrap();
    let fn_node2 = p2.tree.root_node().named_child(0).unwrap();
    assert!(!is_trivial_passthrough(
        Lang::Python,
        fn_node2,
        py_no.as_bytes()
    ));
}

#[test]
fn minhash_stable_under_var_rename() {
    let a = "def calc(x, y):\n    total = x + y\n    if total > 10:\n        return total * 2\n    return total\n";
    let b = "def compute(alpha, beta):\n    sum_val = alpha + beta\n    if sum_val > 10:\n        return sum_val * 2\n    return sum_val\n";
    let pa = crate::parse::parse_source(a.as_bytes(), Lang::Python).unwrap();
    let pb = crate::parse::parse_source(b.as_bytes(), Lang::Python).unwrap();
    let fa = compute_fingerprint(
        Lang::Python,
        "a.py",
        SymbolKind::Function,
        "calc",
        pa.tree.root_node().named_child(0).unwrap(),
        a.as_bytes(),
    );
    let fb = compute_fingerprint(
        Lang::Python,
        "b.py",
        SymbolKind::Function,
        "compute",
        pb.tree.root_node().named_child(0).unwrap(),
        b.as_bytes(),
    );
    assert_eq!(fa.ast_minhash.len(), 64);
    assert_eq!(fa.ast_minhash, fb.ast_minhash);
}
