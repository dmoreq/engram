//! Data aggregation engine for the native dashboard.
//! Reads `.engram/usage.log`, `.engram/index.db`, and `.engram/memory.db`.

pub(crate) mod analytics;
mod analytics_agg;
mod analytics_signals;
mod arch;
pub(crate) mod memories;
mod reuse;
mod summary;
pub mod types;

use std::path::Path;
use std::sync::Arc;

use ingest::read_usage_entries_cached;
pub use types::*;

mod ingest;

/// Collect a complete typed snapshot for all dashboard tabs.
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
    DashboardSnapshot {
        summary: summary::compute_summary(&entries),
        reuse: reuse::collect_reuse_candidates(root, &entries),
        memories: memories::collect_memories(root, &entries),
        arch: arch::collect_arch(root),
        entries,
    }
}
