//! Spec-mandated fixture corpus (R1 fix): star import, getattr dispatch,
//! variable reassignment, `import x as y`, factory-nested constructor
//! (negative), and module-qualified constructor. Each asserts the exact
//! resolution outcome on a minimal fixture.

mod common;
mod doc_summary;
mod impact_diff;
mod javascript;
mod misc;
mod python;
mod python_edge;
mod python_src_layout;
mod resolver_accuracy;
mod rust;
mod rust_chains;
mod typescript;
mod web;
