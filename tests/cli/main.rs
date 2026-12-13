//! Integration tests: CUJs 1-8, G4 staleness, and the read-only tree
//! snapshot invariant, exercised against a throwaway fixture repo.

mod autobuild;
mod common;
mod context_body;
mod cuj;
mod dashboard;
mod doc_summary;
mod force_parse;
mod global_usage;
mod impact;
mod impact_cochange;
mod impact_diff;
mod impact_symbol;
mod incremental;
mod invalidation;
mod judge_batch;
mod memory_basics;
mod memory_doctor;
mod memory_enhancements;
mod memory_exchange;
mod memory_global;
mod memory_parity;
mod memory_session;
mod p8_impact;
mod packaging;
mod reuse;
mod reuse_allowlist;
mod reuse_phase1;
mod reuse_phase1_guards;
mod robustness;
mod security_guards;
mod stats;
mod symbols;
mod unresolved_internal;
mod usage_outcome;
mod web_stack;
