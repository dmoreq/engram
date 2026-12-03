//! Data aggregation engine for the native dashboard.
//! Queries `.engram/usage.log`, `.engram/index.db`, and `.engram/memory.db` with sub-millisecond latency.

pub(crate) mod memories;
mod reuse;
mod summary;
pub mod types;

pub use memories::collect_memories;
pub use reuse::collect_reuse_candidates;
pub use summary::compute_summary;
pub use types::*;

// Journal ingest lives in the child module; the re-exports below keep every
// existing `data::` path and every child module's `super::` path unchanged.
mod ingest;

pub use ingest::read_usage_entries;
use ingest::{discover_repos, display_name_for, retain_untracked};

use std::path::Path;

/// Read journal entries for one refresh cycle, filtering ephemeral scratch
/// roots in global mode.
pub fn read_entries(log_path: &Path, global: bool) -> Vec<serde_json::Value> {
    let mut entries = read_usage_entries(log_path);
    if global {
        entries.retain(|entry| {
            !entry
                .get("repo")
                .and_then(serde_json::Value::as_str)
                .is_some_and(crate::journal::liveness::repo_is_ephemeral)
        });
    }
    entries
}

/// Collect a complete typed snapshot for all three dashboard tabs.
pub fn collect_snapshot(root: Option<&Path>, log_path: &Path, global: bool) -> DashboardSnapshot {
    let entries = read_entries(log_path, global);
    let summary = compute_summary(&entries);
    let reuse = collect_reuse_candidates(root, &entries).unwrap_or_else(|e| ReuseData {
        summary: ReuseSummary {
            degraded: true,
            errors: vec![DataError {
                source: "-".to_string(),
                stage: "collect".to_string(),
                message: e.to_string(),
            }],
            ..Default::default()
        },
        ..Default::default()
    });
    let memories = collect_memories(root, &entries).unwrap_or_else(|e| MemoriesData {
        notes: Vec::new(),
        degraded: true,
        errors: vec![DataError {
            source: "-".to_string(),
            stage: "collect".to_string(),
            message: e.to_string(),
        }],
    });
    DashboardSnapshot {
        summary,
        reuse,
        memories,
    }
}
