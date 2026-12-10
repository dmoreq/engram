//! Vanilla JavaScript fixtures: browser/ECMAScript builtin receivers, Node
//! stdlib imports, ES2022 class fields, factory/JSDoc receiver typing, ES
//! import attributes, and Playwright path classification.

use engram::extract::{extract_file, resolve, Confidence, EdgeKind};
use engram::parse::{parse_source, Lang};

fn extract(idx: usize, rel: &str, src: &str) -> engram::extract::FileExtraction {
    let parsed = parse_source(src.as_bytes(), Lang::JavaScript).expect("parse");
    extract_file(idx, rel, src.as_bytes(), &parsed)
}

fn has_calls(res: &engram::extract::Resolution, from: &str, to: &str) -> bool {
    res.edges.iter().any(|e| {
        e.kind == EdgeKind::Calls
            && e.confidence == Confidence::Extracted
            && e.dst_name == to
            && e.src_idx < res.symbols.len()
            && res.symbols[e.src_idx].qualname == from
    })
}

#[test]
fn browser_and_ecma_receiver_builtins_are_dropped() {
    let src = "\
export function boot(canvas) {
  const n = Math.floor(Math.imul(2, 3))
  const el = document.getElementById('root')
  window.requestAnimationFrame(() => {})
  localStorage.getItem('k')
  JSON.stringify({ n })
  const ctx = new AudioContext()
  const buf = new Uint32Array(4)
  console.log(el, ctx, buf)
}
";
    let fx = extract(0, "src/boot.js", src);
    let res = resolve(vec![fx], Default::default());
    assert!(
        res.stats.builtin_dropped >= 8,
        "builtins must be dropped, not unresolved: {:?}",
        res.unresolved_calls
    );
    assert!(
        res.unresolved_calls.is_empty(),
        "no browser/ECMA builtin may leak into unresolved_calls: {:?}",
        res.unresolved_calls
    );
}

#[test]
fn user_class_shadowing_a_builtin_name_still_resolves() {
    let src = "\
class Math {
  static floor(x) { return x }
}
export function use() {
  return Math.floor(1)
}
";
    let fx = extract(0, "src/shadow.js", src);
    let res = resolve(vec![fx], Default::default());
    assert!(
        has_calls(&res, "src.shadow.use", "src.shadow.Math.floor"),
        "user Math must win over the builtin drop: {:?}",
        res.edges
    );
}

#[test]
fn node_stdlib_and_relative_json_imports_do_not_go_unresolved() {
    let src = "\
import fs from 'fs'
import path from 'node:path'
import cfg from './ga.json' with { type: 'json' }
export function load() {
  return path.join(fs.readFileSync('x'), cfg.name)
}
";
    let parsed = parse_source(src.as_bytes(), Lang::JavaScript).expect("parse");
    assert_eq!(
        parsed.error_nodes, 0,
        "import attributes must parse cleanly"
    );
    let fx = extract_file(0, "src/load.js", src.as_bytes(), &parsed);
    let res = resolve(vec![fx], Default::default());
    assert!(
        res.unresolved_calls.is_empty(),
        "stdlib and JSON imports are not gaps: {:?}",
        res.unresolved_calls
    );
}

#[test]
fn es2022_class_fields_register_methods_and_receiver_types() {
    let src = "\
class Engine {
  step() {}
}
export class Game {
  engine = new Engine()
  onKeyDown = (e) => { this.handle(e) }
  handle(e) {}
  tick() { this.engine.step() }
}
";
    let fx = extract(0, "src/game.js", src);
    let names: Vec<&str> = fx.symbols.iter().map(|s| s.qualname.as_str()).collect();
    assert!(names.contains(&"src.game.Game.onKeyDown"), "{names:?}");
    let res = resolve(vec![fx], Default::default());
    assert!(
        has_calls(&res, "src.game.Game.onKeyDown", "src.game.Game.handle"),
        "arrow class field is a method: {:?}",
        res.edges
    );
    assert!(
        has_calls(&res, "src.game.Game.tick", "src.game.Engine.step"),
        "field initializer types this.engine: {:?}",
        res.edges
    );
}

#[test]
fn factory_and_jsdoc_typing_resolve_receivers() {
    let src = "\
class Engine {
  step() {}
}
class Sim {
  tick() {}
}
/** @returns {Engine} */
function createEngine() { return new Engine() }
/** @param {Sim} sim */
function runSim(sim) { sim.tick() }
/** @param {Sim | null} maybe */
function runMaybe(maybe) { maybe.tick() }
const e = createEngine()
e.step()
";
    let fx = extract(0, "src/factory.js", src);
    let res = resolve(vec![fx], Default::default());
    assert!(
        has_calls(&res, "src.factory.runSim", "src.factory.Sim.tick"),
        "JSDoc @param types the parameter: {:?}",
        res.edges
    );
    assert!(
        has_calls(&res, "src.factory.runMaybe", "src.factory.Sim.tick"),
        "nullable JSDoc union keeps the single class: {:?}",
        res.edges
    );
    assert!(
        res.edges.iter().any(|e| {
            e.kind == EdgeKind::Calls
                && e.confidence == Confidence::Extracted
                && e.dst_name == "src.factory.Engine.step"
        }),
        "factory return type types the local receiver: {:?}",
        res.edges
    );
}

#[test]
fn jsdoc_union_and_generics_stay_unresolved() {
    let src = "\
class A { tick() {} }
class B { tick() {} }
/** @param {A | B} x */
function ambiguous(x) { x.tick() }
/** @param {Record<string, A>} y */
function generic(y) { y.tick() }
function missing() { unknownFn() }
";
    let fx = extract(0, "src/neg.js", src);
    let res = resolve(vec![fx], Default::default());
    let names: Vec<&str> = res
        .unresolved_calls
        .iter()
        .map(|u| u.name.as_str())
        .collect();
    assert!(names.contains(&"x.tick"), "{names:?}");
    assert!(names.contains(&"y.tick"), "{names:?}");
    assert!(names.contains(&"unknownFn"), "{names:?}");
}

#[test]
fn const_jsdoc_annotations_attach_to_the_declaration() {
    let src = "\
class Engine {
  step() {}
}
/** @returns {Engine} */
const makeEngine = () => new Engine()
const made = makeEngine()
made.step()
/** @type {Engine} */
const legacy = pick()
legacy.step()
";
    let fx = extract(0, "src/jsdoc_const.js", src);
    let res = resolve(vec![fx], Default::default());
    assert!(
        res.edges.iter().any(|e| {
            e.kind == EdgeKind::Calls
                && e.confidence == Confidence::Extracted
                && e.dst_name == "src.jsdoc_const.Engine.step"
        }),
        "JSDoc on const/arrow must type receivers: {:?}",
        res.edges
    );
}

#[test]
fn dom_receiver_chain_is_dropped_not_unresolved() {
    let src = "\
export function boot() {
  const el = document.getElementById('x')
  el.classList.add('is-on')
  el.addEventListener('click', () => {})
  return el
}
";
    let fx = extract(0, "src/dom_chain.js", src);
    let res = resolve(vec![fx], Default::default());
    assert!(
        res.stats.builtin_dropped >= 3,
        "DOM receiver chains drop: {:?}",
        res.unresolved_calls
    );
    assert!(
        res.unresolved_calls.is_empty(),
        "no DOM receiver may be an unresolved gap: {:?}",
        res.unresolved_calls
    );
}

#[test]
fn playwright_paths_are_test_files() {
    for rel in [
        "e2e/smoke.js",
        "playwright/helpers.js",
        "tests/game.spec.js",
    ] {
        let fx = extract(0, rel, "export const x = 1\n");
        assert!(fx.is_test_file, "{rel} must classify as a test file");
    }
    let fx = extract(0, "src/app.js", "export const x = 1\n");
    assert!(!fx.is_test_file, "src/app.js is production code");
}
