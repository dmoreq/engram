//! Data aggregation engine for the native dashboard.
//! Reads `.engram/usage.log`, `.engram/index.db`, and `.engram/memory.db`.

pub(crate) mod analytics;
mod analytics_agg;
mod analytics_signals;
mod arch;
pub mod engine;
pub(crate) mod memories;
pub mod pillar;
mod reuse;
pub mod story;
mod summary;
pub mod types;

use std::path::Path;
use std::sync::Arc;

pub(crate) use arch::collect_arch;
use ingest::read_usage_entries_cached;
pub use types::*;

mod ingest;

/// Collect a complete typed snapshot for all dashboard screens.
pub fn collect_snapshot(root: Option<&Path>, log_path: &Path, global: bool) -> DashboardSnapshot {
    let raw = read_usage_entries_cached(log_path);
    let entries: Arc<Vec<crate::journal::UsageEntry>> = if global {
        Arc::new(
            raw.iter()
                .filter(|e| {
                    !e.repo
                        .as_deref()
                        .is_some_and(crate::journal::repo_is_ephemeral)
                })
                .cloned()
                .collect(),
        )
    } else {
        raw
    };
    let rollup_path = log_path
        .parent()
        .map(|d| d.join("usage.rollup.jsonl"))
        .unwrap_or_else(|| log_path.with_file_name("usage.rollup.jsonl"));
    let rollups = crate::journal::rollup::read_rollups(&rollup_path);
    DashboardSnapshot {
        summary: summary::compute_summary(&entries),
        reuse: reuse::collect_reuse_candidates(root, &entries),
        memories: memories::collect_memories(root, &entries),
        arch: arch::collect_arch(root),
        engine: engine::collect_engine_health(root),
        rollups,
        entries,
    }
}
