//! Rust resolution fixtures: impl methods, inline mods, and path resolution.

use engram::extract::{extract_file, resolve, Confidence, EdgeKind, SymbolKind};
use engram::parse::{parse_source, Lang};

use super::common::rust_call_edges;

#[test]
fn rust_crate_three_segment_call_resolves() {
    // M2/Amendment 7a: crate::a::b must fall back to a direct qualname lookup
    // under the crate root when the intermediate segments are not indexed
    // modules (src/ layout without mod.rs) — the G2-self G01 gap.
    let src1 = "pub fn file_changed() -> bool {\n    true\n}\n";
    let src2 = "pub fn check() -> bool {\n    crate::query::file_changed()\n}\n";
    let parsed1 = engram::parse::parse_source(src1.as_bytes(), engram::parse::Lang::Rust).unwrap();
    let parsed2 = engram::parse::parse_source(src2.as_bytes(), engram::parse::Lang::Rust).unwrap();
    let fx1 = engram::extract::extract_file(0, "src/query.rs", src1.as_bytes(), &parsed1);
    let fx2 = engram::extract::extract_file(1, "src/doctor.rs", src2.as_bytes(), &parsed2);
    let resolution = resolve(vec![fx1, fx2], Default::default());
    assert!(
        resolution.edges.iter().any(|e| {
            e.kind == EdgeKind::Calls
                && e.confidence == Confidence::Extracted
                && e.dst_name == "src.query.file_changed"
        }),
        "crate::query::file_changed must resolve: {:?}",
        resolution.edges
    );
}

#[test]
fn rust_impl_methods_scope_to_the_impl_type() {
    // R6d A5: `impl Foo { fn make() -> Bar }` must yield m.Foo.make, not
    // m.Bar.make; `impl Bar { fn go(&self, other: Foo) -> Foo }` must yield
    // m.Bar.go, not m.Foo.go.
    let src = "struct Foo;\nstruct Bar;\n\nimpl Foo {\n    fn make() -> Bar {\n        Bar\n    }\n    fn plain() {}\n}\n\nimpl Bar {\n    fn go(&self, other: Foo) -> Foo {\n        other\n    }\n}\n";
    let parsed = engram::parse::parse_source(src.as_bytes(), engram::parse::Lang::Rust).unwrap();
    let fx = engram::extract::extract_file(0, "src/m.rs", src.as_bytes(), &parsed);
    let quals: Vec<&str> = fx.symbols.iter().map(|s| s.qualname.as_str()).collect();
    assert!(quals.contains(&"src.m.Foo.make"), "{quals:?}");
    assert!(quals.contains(&"src.m.Foo.plain"), "{quals:?}");
    assert!(quals.contains(&"src.m.Bar.go"), "{quals:?}");
    assert!(!quals.contains(&"src.m.Bar.make"), "{quals:?}");
    assert!(!quals.contains(&"src.m.Foo.go"), "{quals:?}");
}

#[test]
fn rust_inline_mods_are_scopes() {
    // R7 F1: inline `mod alpha { fn shared }` must qualify as
    // `pkg.mod.alpha.shared`; two mods may hold same-named items.
    let src = "mod alpha {\n    fn shared() {}\n}\nmod beta {\n    fn shared() {}\n}\n";
    let parsed = parse_source(src.as_bytes(), Lang::Rust).unwrap();
    let fx = extract_file(0, "pkg/mod.rs", src.as_bytes(), &parsed);
    let qns: Vec<&str> = fx.symbols.iter().map(|s| s.qualname.as_str()).collect();
    assert!(qns.iter().any(|q| q.ends_with(".alpha.shared")), "{qns:?}");
    assert!(qns.iter().any(|q| q.ends_with(".beta.shared")), "{qns:?}");
    assert!(
        !qns.contains(&"pkg.mod.shared"),
        "shared leaked to module scope: {qns:?}"
    );
    let mut uniq = qns.clone();
    uniq.sort_unstable();
    uniq.dedup();
    assert_eq!(uniq.len(), qns.len(), "duplicate qualnames: {qns:?}");
}

#[test]
fn rust_self_receiver_call_resolves() {
    let src = "struct Pointer;\nimpl Pointer {\n    fn render(&self) -> i32 { 1 }\n    fn go(&self) -> i32 { self.render() }\n}\n";
    let edges = rust_call_edges(&[("src/query.rs", src)]);
    assert!(
        edges
            .iter()
            .any(|(c, n)| c == "EXTRACTED" && n == "src.query.Pointer.render"),
        "self.render() must resolve to the impl method: {edges:?}"
    );
}

#[test]
fn rust_typed_parameter_receiver_resolves() {
    let src = "struct Pointer;\nimpl Pointer {\n    fn render(&self) -> i32 { 1 }\n}\nfn go(p: &Pointer) -> i32 { p.render() }\n";
    let edges = rust_call_edges(&[("src/query.rs", src)]);
    assert!(
        edges
            .iter()
            .any(|(c, n)| c == "EXTRACTED" && n == "src.query.Pointer.render"),
        "&Pointer parameter must type p: {edges:?}"
    );
}

#[test]
fn rust_let_constructor_receiver_resolves() {
    let src = "struct Pointer;\nimpl Pointer {\n    fn new() -> Pointer { Pointer }\n    fn render(&self) -> i32 { 1 }\n}\nfn go() -> i32 { let p = Pointer::new(); p.render() }\n";
    let edges = rust_call_edges(&[("src/query.rs", src)]);
    assert!(
        edges
            .iter()
            .any(|(c, n)| c == "EXTRACTED" && n == "src.query.Pointer.render"),
        "constructed local must type p: {edges:?}"
    );
}

#[test]
fn rust_self_assoc_and_super_module_calls_resolve() {
    let lib = "struct Foo;\nimpl Foo {\n    fn make() -> Foo { Foo }\n    fn go() -> Foo { Self::make() }\n}\npub fn helper() -> i32 { 1 }\n";
    let child = "fn go() -> i32 { super::helper() }\n";
    let edges = rust_call_edges(&[("src/lib.rs", lib), ("src/child.rs", child)]);
    assert!(
        edges
            .iter()
            .any(|(c, n)| c == "EXTRACTED" && n == "src.Foo.make"),
        "Self::make() must resolve through the impl target: {edges:?}"
    );
    assert!(
        edges
            .iter()
            .any(|(c, n)| c == "EXTRACTED" && n == "src.helper"),
        "super::helper() must resolve in the parent module: {edges:?}"
    );
}

#[test]
fn rust_inline_mod_functions_keep_function_kind() {
    let src = "mod child {\n    pub fn helper() -> i32 { 1 }\n}\n";
    let parsed = parse_source(src.as_bytes(), Lang::Rust).unwrap();
    let fx = extract_file(0, "src/lib.rs", src.as_bytes(), &parsed);
    let helper = fx
        .symbols
        .iter()
        .find(|s| s.name == "helper")
        .expect("helper symbol");
    assert_eq!(helper.qualname, "src.child.helper");
    assert_eq!(
        helper.kind,
        SymbolKind::Function,
        "free function in mod is not a method"
    );
}

#[test]
fn rust_unknown_receiver_without_candidates_stays_unresolved() {
    let src = "struct Pointer;\nimpl Pointer {\n    fn render(&self) -> i32 { 1 }\n}\nfn go(x: External) -> i32 { x.mystery() }\n";
    let edges = rust_call_edges(&[("src/query.rs", src)]);
    assert!(
        !edges.iter().any(|(_, n)| n.contains("mystery")),
        "unknown receiver must not manufacture an edge: {edges:?}"
    );
}

#[test]
fn rust_unknown_receiver_does_not_fan_out_ambiguous() {
    let src = "struct A;\nstruct B;\nimpl A { fn render(&self) -> i32 { 1 } }\nimpl B { fn render(&self) -> i32 { 2 } }\nfn go(p: Unknown) -> i32 { p.render() }\n";
    let edges = rust_call_edges(&[("src/query.rs", src)]);
    assert!(
        !edges
            .iter()
            .any(|(c, n)| c == "AMBIGUOUS" && n.ends_with(".render")),
        "several same-name impls must stay unresolved, not AMBIGUOUS: {edges:?}"
    );
}

#[test]
fn rust_inline_mod_self_and_super_paths_resolve() {
    let src = "mod child {\n    fn local() -> i32 { 1 }\n    fn go() -> i32 { self::local() + super::outer() }\n}\nfn outer() -> i32 { 2 }\n";
    let edges = rust_call_edges(&[("src/lib.rs", src)]);
    assert!(
        edges
            .iter()
            .any(|(c, n)| c == "EXTRACTED" && n == "src.child.local"),
        "self::local() must resolve inside the inline mod: {edges:?}"
    );
    assert!(
        edges
            .iter()
            .any(|(c, n)| c == "EXTRACTED" && n == "src.outer"),
        "super::outer() must resolve in the parent module: {edges:?}"
    );
}

#[test]
fn rust_scoped_self_import_binds_module_alias() {
    // `use inner::{self}` must bind the `inner` alias so qualified calls
    // through it resolve; bare module_paths does not carry inline mods.
    let src = "mod inner {\n    pub fn helper() -> i32 {\n        1\n    }\n}\n\nuse inner::{self};\n\npub fn run() -> i32 {\n    inner::helper()\n}\n";
    let edges = rust_call_edges(&[("src/lib.rs", src)]);
    let parsed = parse_source(src.as_bytes(), Lang::Rust).unwrap();
    let fx = extract_file(0, "src/lib.rs", src.as_bytes(), &parsed);
    eprintln!("MODULE={:?}", fx.module);
    eprintln!(
        "SYMS={:?}",
        fx.symbols.iter().map(|s| &s.qualname).collect::<Vec<_>>()
    );
    eprintln!("EDGES={edges:?}");
    assert!(
        edges
            .iter()
            .any(|(c, n)| c == "EXTRACTED" && n.ends_with(".inner.helper")),
        "inner::helper() must resolve through the scoped self alias: {edges:?}"
    );
}

#[test]
fn rust_impl_scoped_type_target_binds_impl_methods() {
    // `impl crate::widget::Widget` parses a scoped_type_identifier impl
    // target; the method must scope under Widget, never UnknownImpl.
    let src = "pub struct Widget;\n\nimpl crate::widget::Widget {\n    pub fn make() -> i32 {\n        1\n    }\n}\n";
    let parsed = parse_source(src.as_bytes(), Lang::Rust).unwrap();
    let fx = extract_file(0, "src/widget.rs", src.as_bytes(), &parsed);
    let qns: Vec<&str> = fx.symbols.iter().map(|s| s.qualname.as_str()).collect();
    assert!(
        qns.iter().any(|q| q.ends_with(".Widget.make")),
        "scoped impl target must name the type: {qns:?}"
    );
    assert!(
        !qns.iter().any(|q| q.contains("UnknownImpl")),
        "scoped impl target must not fall back to UnknownImpl: {qns:?}"
    );
}

#[test]
fn rust_trait_reexport_carries_inherit_edge() {
    // A trait re-exported through the crate root (`pub use base::Base`) must
    // carry the same inherit machinery as a class re-export.
    // 2018 edition: a plain `use base::Base` is an external crate path; the
    // crate-qualified spelling is the internal re-export.
    let lib = "pub mod base {\n    pub trait Base {\n        fn go(&self);\n    }\n}\npub use crate::base::Base;\n";
    let user = "use crate::Base;\n\npub struct Widget;\n\nimpl Base for Widget {\n    fn go(&self) {}\n}\n";
    let p1 = parse_source(lib.as_bytes(), Lang::Rust).unwrap();
    let p2 = parse_source(user.as_bytes(), Lang::Rust).unwrap();
    let fx1 = extract_file(0, "src/lib.rs", lib.as_bytes(), &p1);
    let fx2 = extract_file(1, "src/user.rs", user.as_bytes(), &p2);
    let resolution = resolve(vec![fx1, fx2], Default::default());
    let e = resolution
        .edges
        .iter()
        .map(|e| (e.kind, e.confidence, e.dst_name.as_str()))
        .collect::<Vec<_>>();
    assert!(
        e.iter().any(|(k, c, n)| {
            *k == EdgeKind::Inherits && *c == Confidence::Extracted && n.ends_with(".Base")
        }),
        "trait impl through a re-export must emit the inherits edge: {e:?}"
    );
}

#[test]
fn rust_workspace_crate_root_maps_crate_paths() {
    // A Cargo workspace member: crate:: from crates/auth/src/ must map to
    // the crates.auth.src module tree, not the top-level "crates" segment.
    let lib = "pub struct Session;\n";
    let user = "use crate::session::Session;\n\npub fn connect() -> Session {\n    Session\n}\n";
    let p1 = parse_source(lib.as_bytes(), Lang::Rust).unwrap();
    let p2 = parse_source(user.as_bytes(), Lang::Rust).unwrap();
    let fx1 = extract_file(0, "crates/auth/src/session.rs", lib.as_bytes(), &p1);
    let fx2 = extract_file(1, "crates/auth/src/connect.rs", user.as_bytes(), &p2);
    let resolution = resolve(vec![fx1, fx2], Default::default());
    let e = resolution
        .edges
        .iter()
        .map(|e| (e.kind, e.confidence, e.dst_name.as_str()))
        .collect::<Vec<_>>();
    // `use crate::session::Session` must resolve to
    // crates.auth.src.session.Session — impossible under the old top-level
    // "crates" crate-root cut.
    assert!(
        e.iter().any(|(k, c, n)| {
            *k == EdgeKind::Imports
                && *c == Confidence::Extracted
                && *n == "crates.auth.src.session.Session"
        }),
        "workspace crate:: import must resolve through crates.auth.src: {e:?}"
    );
}

#[test]
fn rust_use_scope_local_shadow_and_const_call() {
    let util = "pub fn helper() -> usize { 1 }\n";
    let app = "use crate::util::helper;\nconst C: usize = helper();\nfn shadowed() {\n    let helper = 42;\n    helper();\n}\n";
    let p1 = parse_source(util.as_bytes(), Lang::Rust).unwrap();
    let p2 = parse_source(app.as_bytes(), Lang::Rust).unwrap();
    let fx1 = extract_file(0, "src/util.rs", util.as_bytes(), &p1);
    let fx2 = extract_file(1, "src/app.rs", app.as_bytes(), &p2);
    let res = resolve(vec![fx1, fx2], Default::default());
    let call_lines: Vec<usize> = res
        .edges
        .iter()
        .filter(|e| {
            e.kind == EdgeKind::Calls
                && e.confidence == Confidence::Extracted
                && e.dst_name == "src.util.helper"
        })
        .map(|e| e.site_line)
        .collect();
    assert_eq!(
        call_lines,
        vec![2],
        "module-scope const call resolves (line 2), local let shadow does not (line 5): {call_lines:?}"
    );
}

#[test]
fn rust_scoped_use_list_and_std_drop() {
    let inner = "pub fn work() {}\n";
    let lib = "mod inner;\nuse std::collections::{HashMap, HashSet};\nuse inner::{work};\npub fn run() { work(); }\n";
    let p1 = parse_source(inner.as_bytes(), Lang::Rust).unwrap();
    let p2 = parse_source(lib.as_bytes(), Lang::Rust).unwrap();
    let fx1 = extract_file(0, "src/inner.rs", inner.as_bytes(), &p1);
    let fx2 = extract_file(1, "src/lib.rs", lib.as_bytes(), &p2);
    let res = resolve(vec![fx1, fx2], Default::default());
    assert!(
        !res.unresolved_calls
            .iter()
            .any(|u| u.name.contains("std") || u.name.contains("HashMap")),
        "std::collections::{{...}} must drop cleanly without fabricated src.std.* unresolved sites: {:?}",
        res.unresolved_calls
    );
    assert!(
        res.edges.iter().any(|e| {
            e.kind == EdgeKind::Calls
                && e.confidence == Confidence::Extracted
                && e.dst_name == "src.inner.work"
        }),
        "local mod inner::{{work}} must resolve: {:?}",
        res.edges
    );
}

#[test]
fn rust_unwrap_chain_try_and_macro_method_calls() {
    let lib = r#"
pub struct Matches;
impl Matches {
    pub fn target_method(&self) -> usize { 1 }
    pub fn generic_method<T>(&self) -> usize { 1 }
}
pub struct Builder;
impl Builder {
    pub fn new() -> Self { Builder }
    pub fn try_build(self) -> Result<Matches, ()> { Ok(Matches) }
}
#[test]
fn test_macros_and_unwrap() {
    let m = Builder::new().try_build().unwrap();
    assert_eq!(m.target_method(), 1);
    assert_eq!(m.generic_method::<String>(), 1);
    let x = vec![1, 2];
    assert_eq!(x.len(), 2);
    assert_eq!(x.unknown_nonexistent(), 2);
}
pub fn try_chain() -> Result<usize, ()> {
    Ok(Builder::new().clone().try_build()?.target_method())
}
"#;
    let parsed = parse_source(lib.as_bytes(), Lang::Rust).unwrap();
    let fx = extract_file(0, "src/lib.rs", lib.as_bytes(), &parsed);
    let res = resolve(vec![fx], Default::default());

    let targets: Vec<&str> = res
        .edges
        .iter()
        .filter(|e| e.kind == EdgeKind::Calls && e.confidence == Confidence::Extracted)
        .map(|e| e.dst_name.as_str())
        .collect();
    assert!(
        targets.contains(&"src.Matches.target_method"),
        "expected unwrap() + macro method to resolve target_method: {targets:?}"
    );
    assert!(
        targets.contains(&"src.Matches.generic_method"),
        "expected turbofish macro method to resolve generic_method: {targets:?}"
    );
    let target_count = targets
        .iter()
        .filter(|&&d| d == "src.Matches.target_method")
        .count();
    assert_eq!(
        target_count, 2,
        "expected both macro call and try `?` chain to resolve target_method: {targets:?}"
    );
    assert!(
        !res.unresolved_calls
            .iter()
            .any(|u| u.name.contains("unknown_nonexistent") || u.name == "len"),
        "macro method fallback must drop unknown/stdlib methods instead of inflating unresolved: {:?}",
        res.unresolved_calls
    );
}
