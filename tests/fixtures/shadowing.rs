//! Pattern-bound names (loop variables, `with`/`except` aliases, walrus,
//! destructuring, `if let`, match arms, lambdas, closures, parameters) hide a
//! same-named outer symbol. Each case pairs a positive control (the plain
//! call still resolves) with the negative (the shadowed call stays out).

use engram::extract::{extract_file, resolve, EdgeKind};
use engram::parse::{parse_source, Lang};

use super::common::{edges_for, rust_call_edges};

fn extracted_calls(edges: &[(String, String, String)], dst: &str) -> usize {
    edges
        .iter()
        .filter(|(k, c, d)| k == "calls" && c == "EXTRACTED" && d == dst)
        .count()
}

fn ts_call_edges(src: &str) -> Vec<(String, String)> {
    let parsed = parse_source(src.as_bytes(), Lang::TypeScript).unwrap();
    let fx = extract_file(0, "store.ts", src.as_bytes(), &parsed);
    resolve(vec![fx], Default::default())
        .edges
        .iter()
        .filter(|e| e.kind == EdgeKind::Calls)
        .map(|e| (e.confidence.as_str().to_string(), e.dst_name.clone()))
        .collect()
}

fn count(edges: &[(String, String)], dst: &str) -> usize {
    edges
        .iter()
        .filter(|(c, d)| c == "EXTRACTED" && d == dst)
        .count()
}

const PY_HANDLER: &str = "def handler():\n    return 1\n\n\n";

#[test]
fn python_pattern_bindings_shadow_module_function() {
    let control = format!("{PY_HANDLER}def plain():\n    return handler()\n");
    assert_eq!(extracted_calls(&edges_for(&control), "pkg.mod.handler"), 1);

    let cases = [
        "def f(hs):\n    for handler in hs:\n        handler()\n",
        "def f(hs):\n    for i, handler in enumerate(hs):\n        handler()\n",
        "def f(cm):\n    with cm as handler:\n        handler()\n",
        "def f():\n    try:\n        pass\n    except Exception as handler:\n        handler()\n",
        "def f(hs):\n    if (handler := hs.get(1)):\n        handler()\n",
        "def f(hs):\n    return [handler() for handler in hs]\n",
        "def f():\n    return lambda handler: handler()\n",
    ];
    for case in cases {
        let edges = edges_for(&format!("{PY_HANDLER}{case}"));
        assert_eq!(
            extracted_calls(&edges, "pkg.mod.handler"),
            0,
            "shadowed call must stay unresolved: {case:?} -> {edges:?}"
        );
    }
}

#[test]
fn python_call_before_loop_binding_still_resolves() {
    let src =
        format!("{PY_HANDLER}def f(hs):\n    handler()\n    for handler in hs:\n        pass\n");
    assert_eq!(extracted_calls(&edges_for(&src), "pkg.mod.handler"), 1);
}

#[test]
fn python_untyped_parameter_hides_typed_module_variable() {
    let class =
        "class Database:\n    def execute(self):\n        return 1\n\n\ndb = Database()\n\n\n";
    let control = format!("{class}def run():\n    db.execute()\n");
    assert_eq!(
        extracted_calls(&edges_for(&control), "pkg.mod.Database.execute"),
        1
    );
    let shadowed = format!("{class}def migrate(db):\n    db.execute()\n");
    let edges = edges_for(&shadowed);
    assert_eq!(
        extracted_calls(&edges, "pkg.mod.Database.execute"),
        0,
        "{edges:?}"
    );
    let stale = format!("{class}def loop(items):\n    for db in items:\n        db.execute()\n");
    let edges = edges_for(&stale);
    assert_eq!(
        extracted_calls(&edges, "pkg.mod.Database.execute"),
        0,
        "{edges:?}"
    );
}

const TS_SAVE: &str = "export function save(): number {\n  return 1;\n}\n\n";

#[test]
fn typescript_pattern_bindings_shadow_module_function() {
    let control = format!("{TS_SAVE}export function plain(): number {{\n  return save();\n}}\n");
    assert_eq!(count(&ts_call_edges(&control), "store.save"), 1);

    let cases = [
        "export function f(opts: any): void {\n  const { save } = opts;\n  save();\n}\n",
        "export function f(pair: any): void {\n  const [save] = pair;\n  save();\n}\n",
        "export function f({ save }: any): void {\n  save();\n}\n",
        "export function f(xs: any[]): void {\n  for (const save of xs) {\n    save();\n  }\n}\n",
        "export function f(): void {\n  try {\n  } catch (save) {\n    save();\n  }\n}\n",
        "export const f = (xs: any[]) => xs.map(({ save }) => save());\n",
    ];
    for case in cases {
        let edges = ts_call_edges(&format!("{TS_SAVE}{case}"));
        assert_eq!(
            count(&edges, "store.save"),
            0,
            "shadowed call must stay unresolved: {case:?} -> {edges:?}"
        );
    }
}

const RS_HANDLER: &str = "fn handler() -> i32 {\n    1\n}\n\n";

#[test]
fn rust_pattern_bindings_shadow_module_function() {
    let control = format!("{RS_HANDLER}fn plain() -> i32 {{\n    handler()\n}}\n");
    assert_eq!(
        count(&rust_call_edges(&[("src/lib.rs", &control)]), "src.handler"),
        1
    );

    let cases = [
        "fn f(hs: Vec<fn() -> i32>) {\n    for handler in hs {\n        handler();\n    }\n}\n",
        "fn f(h: Option<fn() -> i32>) {\n    if let Some(handler) = h {\n        handler();\n    }\n}\n",
        "fn f(h: Option<fn() -> i32>) {\n    match h {\n        Some(handler) => {\n            handler();\n        }\n        None => {}\n    }\n}\n",
        "fn f(p: (fn() -> i32, i32)) {\n    let (handler, _n) = p;\n    handler();\n}\n",
        "fn f() {\n    let g = |handler: fn() -> i32| handler();\n    let _ = g;\n}\n",
    ];
    for case in cases {
        let src = format!("{RS_HANDLER}{case}");
        let edges = rust_call_edges(&[("src/lib.rs", &src)]);
        assert_eq!(
            count(&edges, "src.handler"),
            0,
            "shadowed call must stay unresolved: {case:?} -> {edges:?}"
        );
    }
}

#[test]
fn rust_match_arm_binding_does_not_leak_past_the_arm() {
    let src = format!(
        "{RS_HANDLER}fn f(h: Option<i32>) -> i32 {{\n    match h {{\n        Some(handler) => handler,\n        None => 0,\n    }};\n    handler()\n}}\n"
    );
    assert_eq!(
        count(&rust_call_edges(&[("src/lib.rs", &src)]), "src.handler"),
        1
    );
}
