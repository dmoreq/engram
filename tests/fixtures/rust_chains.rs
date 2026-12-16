//! Rust method-chain, cross-file impl, and factory return-type fixtures.

use engram::extract::{extract_file, resolve};
use engram::parse::{parse_source, Lang};

use super::common::rust_call_edges;

#[test]
fn rust_builder_method_chain_self_and_mut_self_resolves() {
    let src = "\
pub struct Command;
impl Command {
    pub fn new() -> Self { Command }
    pub fn arg(&mut self, _a: &str) -> &mut Self { self }
    pub fn flag(self, _f: &str) -> Self { self }
    pub fn run(&self) -> i32 { 1 }
    pub fn exec(&mut self) -> i32 {
        self.arg(\"a\").run()
    }
    pub fn spawn() -> i32 {
        Self::new().flag(\"f\").run()
    }
}
pub fn main() -> i32 {
    Command::new().flag(\"x\").run()
}
";
    let edges = rust_call_edges(&[("src/cmd.rs", src)]);
    for expected in [
        "src.cmd.Command.new",
        "src.cmd.Command.flag",
        "src.cmd.Command.arg",
        "src.cmd.Command.run",
    ] {
        assert!(
            edges.iter().any(|(c, n)| c == "EXTRACTED" && n == expected),
            "chained builder call must resolve to {expected}: {edges:?}"
        );
    }
}

#[test]
fn rust_cross_file_impl_binds_methods_and_self_calls() {
    let model = "\
pub struct Widget;
impl Widget {
    pub fn new() -> Self { Widget }
    pub fn core_op(&self) -> i32 { 1 }
}
";
    let ext_use = "\
use crate::model::Widget;
impl Widget {
    pub fn ext_op(&self) -> i32 {
        self.core_op()
    }
}
";
    let ext_scoped = "\
impl crate::model::Widget {
    pub fn scoped_op(&self) -> Self { Widget }
}
";
    let caller = "\
use crate::model::Widget;
pub fn go() -> i32 {
    let w = Widget::new();
    w.ext_op() + w.scoped_op().core_op()
}
";
    let edges = rust_call_edges(&[
        ("src/model.rs", model),
        ("src/ext_use.rs", ext_use),
        ("src/ext_scoped.rs", ext_scoped),
        ("src/caller.rs", caller),
    ]);
    for expected in [
        "src.model.Widget.core_op",
        "src.ext_use.Widget.ext_op",
        "src.ext_scoped.Widget.scoped_op",
    ] {
        assert!(
            edges.iter().any(|(c, n)| c == "EXTRACTED" && n == expected),
            "cross-file impl call must resolve to {expected}: {edges:?}"
        );
    }
}

#[test]
fn rust_factory_return_type_and_wrapper_unwrapping_resolves() {
    let factory = "\
pub struct Config;
impl Config {
    pub fn validate(&self) -> bool { true }
}
pub fn make_opt() -> Option<Config> { Some(Config) }
pub fn make_res() -> Result<Box<Config>, &'static str> { Ok(Box::new(Config)) }
pub fn make_arc() -> std::sync::Arc<&'static Config> { todo!() }
";
    let caller = "\
use crate::factory::{make_opt, make_res};
pub fn run() -> bool {
    let a = make_opt();
    let b = crate::factory::make_res();
    let c = crate::factory::make_arc();
    a.validate() && b.validate() && c.validate() && make_res().validate()
}
";
    let edges = rust_call_edges(&[("src/factory.rs", factory), ("src/caller.rs", caller)]);
    let validate_count = edges
        .iter()
        .filter(|(c, n)| c == "EXTRACTED" && n == "src.factory.Config.validate")
        .count();
    assert_eq!(
        validate_count, 4,
        "all 4 factory/wrapped return-type calls must resolve to Config.validate: {edges:?}"
    );
}

#[test]
fn rust_ubiquitous_methods_stay_excluded_on_unknown_receiver() {
    let src = "\
pub struct Item;
impl Item {
    pub fn clone(&self) -> Self { Item }
    pub fn unwrap(self) -> Self { self }
}
pub fn go(x: Unknown) {
    let _ = x.clone();
    let _ = x.unwrap();
}
";
    let edges = rust_call_edges(&[("src/lib.rs", src)]);
    assert!(
        !edges
            .iter()
            .any(|(_, n)| n.ends_with(".clone") || n.ends_with(".unwrap")),
        "ubiquitous methods must not resolve on unknown receiver: {edges:?}"
    );
}

#[test]
fn rust_generic_trait_and_ambiguous_receivers_do_not_invent_edges() {
    let src = "\
pub trait Runner {
    fn execute(&self);
}
pub struct Alpha;
pub struct Beta;
impl Runner for Alpha {
    fn execute(&self) {}
}
impl Runner for Beta {
    fn execute(&self) {}
}
pub fn make_generic<T: Runner>() -> Option<T> { None }
pub fn run_generic<T: Runner>(x: T) {
    x.execute();
    let y = make_generic::<Alpha>();
    y.execute();
}
pub fn run_unknown(u: Unknown) {
    u.execute();
}
";
    let edges = rust_call_edges(&[("src/lib.rs", src)]);
    assert!(
        !edges.iter().any(|(c, n)| c == "EXTRACTED"
            && (n.contains("Alpha.execute") || n.contains("Beta.execute"))),
        "generic/ambiguous receivers must not invent edges to concrete impls: {edges:?}"
    );
    assert!(
        !edges.iter().any(|(c, _)| c == "AMBIGUOUS"),
        "ambiguous unknown receiver must stay unresolved, not AMBIGUOUS: {edges:?}"
    );
}

#[test]
fn rust_local_variable_shadows_factory_function() {
    let src = "\
pub struct Target;
impl Target {
    pub fn ping(&self) -> i32 { 1 }
}
pub fn make_target() -> Target { Target }
pub fn go(other: Unknown) -> i32 {
    let make_target = other;
    make_target.ping()
}
";
    let edges = rust_call_edges(&[("src/lib.rs", src)]);
    assert!(
        !edges
            .iter()
            .any(|(c, n)| c == "EXTRACTED" && n == "src.Target.ping"),
        "local variable shadowing factory name must not resolve to Target.ping: {edges:?}"
    );
}

#[test]
fn js_ts_chained_calls_do_not_inflate_unresolved_calls() {
    let ts_src = "\
function getUser() { return { getName: () => 'a' }; }
export function run(arr: number[]) {
    const names = arr.map(x => x).filter(Boolean);
    return [names, getUser().getName()];
}
";
    let parsed = parse_source(ts_src.as_bytes(), Lang::TypeScript).unwrap();
    let fx = extract_file(0, "src/app.ts", ts_src.as_bytes(), &parsed);
    let res = resolve(vec![fx], Default::default());
    assert!(
        !res.unresolved_calls
            .iter()
            .any(|u| u.name.contains("filter") || u.name.contains("getName")),
        "JS/TS chained call_expression receivers must not inflate unresolved_calls: {:?}",
        res.unresolved_calls
    );
}
