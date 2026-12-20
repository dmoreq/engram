//! Thread-local pending journal record and v2 JSON serialization shape.

use std::cell::RefCell;

use serde::Serialize;

use super::{JudgeJournalCounts, ReuseFreshness, ReuseJournalCounts};

pub(super) struct Pending {
    pub(super) surface: &'static str,
    pub(super) tool: String,
    pub(super) args: serde_json::Map<String, serde_json::Value>,
    pub(super) outcome: Option<&'static str>,
    pub(super) result_count: usize,
    pub(super) shown: usize,
    pub(super) total: usize,
    pub(super) ambiguous: usize,
    pub(super) stale: bool,
    pub(super) session: String,
    pub(super) arm: String,
    pub(super) agent: String,
    pub(super) judged: bool,
    pub(super) judge: Option<JudgeJournalCounts>,
    pub(super) mode: &'static str,
    pub(super) truncated: bool,
    pub(super) reuse_counts: Option<ReuseJournalCounts>,
    pub(super) freshness: Option<ReuseFreshness>,
    pub(super) output_bytes: Option<usize>,
    pub(super) resolved_candidates: usize,
    pub(super) outcome_label: Option<&'static str>,
    pub(super) dup: bool,
    pub(super) src_bytes: u64,
    pub(super) autobuild_us: Option<u64>,
    pub(super) autobuild_why: Option<&'static str>,
    pub(super) mem_keys: Vec<String>,
    pub(super) mem_channel: Option<&'static str>,
    pub(super) resolved_pairs: Vec<(String, String)>,
}

#[derive(Serialize)]
pub(super) struct PendingRecord<'a> {
    pub(super) v: u8,
    pub(super) ts: i64,
    pub(super) ts_ms: u64,
    pub(super) seq: u64,
    pub(super) surface: &'static str,
    pub(super) tool: &'a str,
    pub(super) args: &'a serde_json::Map<String, serde_json::Value>,
    pub(super) mode: &'static str,
    pub(super) truncated: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub(super) dup: bool,
    #[serde(skip_serializing_if = "is_zero_u64")]
    pub(super) src_bytes: u64,
    pub(super) net_saved_tokens: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) autobuild_us: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) autobuild_why: Option<&'static str>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub(super) mem_keys: &'a Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) mem_channel: Option<&'static str>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub(super) resolved_pairs: &'a Vec<(String, String)>,
    pub(super) reuse: Option<ReuseJournalCounts>,
    pub(super) freshness: Option<ReuseFreshness>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) output_bytes: Option<usize>,
    pub(super) outcome: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) outcome_label: Option<&'static str>,
    pub(super) result_count: usize,
    pub(super) shown: usize,
    pub(super) total: usize,
    pub(super) ambiguous: usize,
    pub(super) exit_code: i32,
    pub(super) latency_us: u64,
    pub(super) stale: bool,
    pub(super) engram_version: &'static str,
    pub(super) session: &'a str,
    pub(super) arm: &'a str,
    pub(super) agent: &'a str,
    pub(super) repo: &'a str,
    pub(super) repo_name: Option<&'a str>,
    pub(super) worktree: bool,
    pub(super) judged: bool,
    pub(super) judge: Option<JudgeJournalCounts>,
    #[serde(skip_serializing_if = "is_zero_usize")]
    pub(super) resolved_candidates: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) index_snapshot: Option<&'a str>,
}

fn is_zero_usize(v: &usize) -> bool {
    *v == 0
}

fn is_zero_u64(v: &u64) -> bool {
    *v == 0
}

pub(super) static DISABLED: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

thread_local! {
    pub(super) static PENDING: RefCell<Option<Pending>> = const { RefCell::new(None) };
}

pub(super) fn derive_outcome(exit_code: i32, result_count: usize) -> &'static str {
    match exit_code {
        0 if result_count > 0 => "data",
        0 => "empty_ok",
        1 => "miss",
        2 => "ambiguous",
        _ => "unknown",
    }
}
