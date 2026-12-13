//! Python `src/`-layout import resolution fixtures (positive and negative).

use engram::extract::{extract_file, resolve, Confidence, EdgeKind};
use engram::parse::{parse_source, Lang};

fn run(files: &[(&str, &str)]) -> Vec<(EdgeKind, Confidence, String, String)> {
    let parsed: Vec<_> = files
        .iter()
        .map(|(_, src)| parse_source(src.as_bytes(), Lang::Python).unwrap())
        .collect();
    let fxs: Vec<_> = files
        .iter()
        .enumerate()
        .map(|(i, (rel, src))| extract_file(i, rel, src.as_bytes(), &parsed[i]))
        .collect();
    let res = resolve(fxs, Default::default());
    res.edges
        .iter()
        .map(|e| {
            (
                e.kind,
                e.confidence,
                res.symbols[e.src_idx].qualname.clone(),
                e.dst_name.clone(),
            )
        })
        .collect()
}

#[test]
fn src_layout_test_to_prod_imports_and_calls_resolve() {
    let edges = run(&[
        ("src/mypkg/__init__.py", ""),
        ("src/mypkg/core.py", "def helper():\n    return 42\n"),
        (
            "tests/test_core.py",
            "from mypkg.core import helper\n\ndef test_it():\n    return helper()\n",
        ),
    ]);
    assert!(
        edges.iter().any(|(k, c, src, dst)| *k == EdgeKind::Imports
            && *c == Confidence::Extracted
            && src == "tests.test_core"
            && dst == "src.mypkg.core.helper"),
        "expected import edge to src.mypkg.core.helper: {edges:?}"
    );
    assert!(
        edges.iter().any(|(k, c, src, dst)| *k == EdgeKind::Calls
            && *c == Confidence::Extracted
            && src == "tests.test_core.test_it"
            && dst == "src.mypkg.core.helper"),
        "expected call edge to src.mypkg.core.helper: {edges:?}"
    );
}

#[test]
fn src_layout_reexport_alias_and_star_resolve() {
    let edges = run(&[
        ("src/mypkg/__init__.py", "from .core import helper\n"),
        ("src/mypkg/core.py", "def helper():\n    return 1\n"),
        (
            "tests/test_reexport.py",
            "import mypkg.core as c\nfrom mypkg.core import *\n\ndef test_a():\n    return c.helper()\n\ndef test_b():\n    return helper()\n",
        ),
    ]);
    assert!(
        edges.iter().any(|(k, c, src, dst)| *k == EdgeKind::Calls
            && *c == Confidence::Extracted
            && src == "tests.test_reexport.test_a"
            && dst == "src.mypkg.core.helper"),
        "aliased src-layout call: {edges:?}"
    );
    assert!(
        edges.iter().any(|(k, c, src, dst)| *k == EdgeKind::Calls
            && *c == Confidence::Extracted
            && src == "tests.test_reexport.test_b"
            && dst == "src.mypkg.core.helper"),
        "star-imported src-layout call: {edges:?}"
    );
}

#[test]
fn src_layout_internal_absolute_import_resolves() {
    let edges = run(&[
        ("src/mypkg/__init__.py", ""),
        ("src/mypkg/core.py", "def helper():\n    return 1\n"),
        (
            "src/mypkg/consumer.py",
            "from mypkg.core import helper\n\ndef run():\n    return helper()\n",
        ),
    ]);
    assert!(
        edges.iter().any(|(k, c, src, dst)| *k == EdgeKind::Calls
            && *c == Confidence::Extracted
            && src == "src.mypkg.consumer.run"
            && dst == "src.mypkg.core.helper"),
        "internal absolute import: {edges:?}"
    );
}

#[test]
fn src_init_package_blocks_src_layout_rewrite() {
    let edges = run(&[
        ("src/__init__.py", ""),
        ("src/mypkg/__init__.py", ""),
        ("src/mypkg/core.py", "def helper():\n    return 1\n"),
        (
            "tests/test_core.py",
            "from mypkg.core import helper\n\ndef test_it():\n    return helper()\n",
        ),
    ]);
    assert!(
        !edges.iter().any(|(_, _, _, dst)| dst.starts_with("src.")),
        "src/__init__.py makes src a real package; must not rewrite: {edges:?}"
    );
}

#[test]
fn root_package_shadows_src_layout_package() {
    let edges = run(&[
        ("mypkg/__init__.py", ""),
        ("mypkg/core.py", "def helper():\n    return 1\n"),
        ("src/mypkg/__init__.py", ""),
        ("src/mypkg/core.py", "def helper():\n    return 2\n"),
        (
            "tests/test_core.py",
            "from mypkg.core import helper\n\ndef test_it():\n    return helper()\n",
        ),
    ]);
    assert!(
        edges.iter().any(|(k, c, src, dst)| *k == EdgeKind::Calls
            && *c == Confidence::Extracted
            && src == "tests.test_core.test_it"
            && dst == "mypkg.core.helper"),
        "root package must win over src/: {edges:?}"
    );
    assert!(
        !edges.iter().any(|(k, _, src, dst)| *k == EdgeKind::Calls
            && src == "tests.test_core.test_it"
            && dst.starts_with("src.")),
        "must not rewrite when root package exists: {edges:?}"
    );
}

#[test]
fn stdlib_name_under_src_is_not_rewritten() {
    let edges = run(&[
        ("src/json.py", "def loads(s):\n    return s\n"),
        (
            "tests/test_json.py",
            "import json\n\ndef test_it():\n    return json.loads('{}')\n",
        ),
    ]);
    assert!(
        !edges
            .iter()
            .any(|(_, _, _, dst)| dst.starts_with("src.json")),
        "stdlib module name must not be rewritten to src.json: {edges:?}"
    );
}
