//! Persistent judge coprocess adapter for `eg reuse --judge` under `eg mcp`.
//! Delegates to the unified `judge_proc::serve_lines` slot so `reuse`, `embed`,
//! and `judge_hint` share one `eg-judge serve` child process.

use super::child::TIMEOUT;
use super::Setup;
use crate::memory::judge_proc;

/// One request line per pair, one verdict line per pair. Returns `None`
/// when coprocess mode is off or the session cannot answer (the caller falls
/// back to the one-shot batch).
pub(super) fn judge_batch(setup: &Setup, pairs: &[(String, String)]) -> Option<Vec<String>> {
    let lines: Vec<String> = pairs
        .iter()
        .filter_map(|(left, right)| {
            serde_json::to_string(&serde_json::json!({"text_a": left, "text_b": right})).ok()
        })
        .collect();
    if lines.len() != pairs.len() {
        return None;
    }
    let refs: Vec<&str> = lines.iter().map(String::as_str).collect();
    judge_proc::serve_lines(
        &setup.binary,
        &setup.model,
        setup.recipe.as_deref(),
        setup.home.as_deref(),
        &refs,
        TIMEOUT,
    )
}
