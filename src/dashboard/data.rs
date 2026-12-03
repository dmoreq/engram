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

#[cfg(test)]
mod cache_tests {
    use super::*;
    use crate::db::test_support::{append_file, remove_tree, temp_root, write_file};
    use serde_json::json;
    use std::collections::HashMap;

    #[test]
    fn journal_parse_is_cached_until_the_stamp_changes() {
        let dir = temp_root("dashboard-entries-cache");
        let log = dir.join("usage.log");
        let repo = dir.to_string_lossy().into_owned();
        write_file(
            &log,
            format!("{{\"tool\":\"build\",\"repo\":\"{repo}\",\"repo_name\":\"r\"}}\n").as_bytes(),
        )
        .unwrap();
        assert_eq!(read_usage_entries(&log).len(), 1);
        // Second read hits the cache; an append changes the stamp and re-parses.
        assert_eq!(read_usage_entries(&log).len(), 1);
        append_file(
            &log,
            format!("{{\"tool\":\"build\",\"repo\":\"{repo}\",\"repo_name\":\"r\"}}\n").as_bytes(),
        )
        .unwrap();
        assert_eq!(read_usage_entries(&log).len(), 2);
        remove_tree(&dir);
    }

    #[test]
    fn retain_untracked_reports_security_errors() {
        let dir = temp_root("dashboard-retain-tracked");
        let repo = dir.join("repo");
        crate::db::test_support::make_dir_all(repo.join(".engram")).unwrap();
        write_file(repo.join(".engram/index.db"), b"x").unwrap();
        let init = crate::db::test_support::stripped_git()
            .arg("-C")
            .arg(&repo)
            .args(["init", "-q"])
            .status();
        if !matches!(init, Ok(status) if status.success()) {
            remove_tree(&dir);
            return;
        }
        let added = crate::db::test_support::stripped_git()
            .arg("-C")
            .arg(&repo)
            .args(["add", "-f", ".engram/index.db"])
            .status()
            .unwrap();
        assert!(added.success());
        let mut repos = HashMap::new();
        repos.insert("repo".to_string(), repo);
        let (errors, blocked) = retain_untracked(&mut repos, &HashMap::new());
        assert!(repos.is_empty());
        assert_eq!(blocked, 1);
        assert_eq!(errors[0].stage, "security");
        remove_tree(&dir);
    }

    #[test]
    fn tracked_repo_reuse_payload_is_degraded() {
        let dir = temp_root("dashboard-reuse-degraded");
        let repo = dir.join("repo");
        crate::db::test_support::make_dir_all(repo.join(".engram")).unwrap();
        write_file(repo.join(".engram/index.db"), b"x").unwrap();
        let init = crate::db::test_support::stripped_git()
            .arg("-C")
            .arg(&repo)
            .args(["init", "-q"])
            .status();
        if !matches!(init, Ok(status) if status.success()) {
            remove_tree(&dir);
            return;
        }
        let added = crate::db::test_support::stripped_git()
            .arg("-C")
            .arg(&repo)
            .args(["add", "-f", ".engram/index.db"])
            .status()
            .unwrap();
        assert!(added.success());
        let entries = vec![json!({
            "repo": repo.to_string_lossy(),
            "repo_name": "repo",
            "tool": "reuse",
        })];
        let reuse = collect_reuse_candidates(Some(&repo), &entries).unwrap();
        assert!(reuse.summary.degraded);
        assert_eq!(reuse.summary.errors[0].stage, "security");
        remove_tree(&dir);
    }

    #[test]
    fn rotated_generation_reads_oldest_first() {
        // The reader folds usage.log.1 (older) before usage.log, so a feed
        // built from the entries stays newest-first across a rotation.
        let dir = temp_root("dashboard-entries-rotated");
        let repo = dir.to_string_lossy().into_owned();
        write_file(
            dir.join("usage.log.1"),
            format!("{{\"ts\":1700000001.0,\"tool\":\"build\",\"repo\":\"{repo}\",\"repo_name\":\"r\"}}\n{{\"ts\":1700000002.0,\"tool\":\"build\",\"repo\":\"{repo}\",\"repo_name\":\"r\"}}\n").as_bytes(),
        )
        .unwrap();
        write_file(
            dir.join("usage.log"),
            format!(
                "{{\"ts\":1700000003.0,\"tool\":\"build\",\"repo\":\"{repo}\",\"repo_name\":\"r\"}}\n"
            )
            .as_bytes(),
        )
        .unwrap();
        let entries = read_usage_entries(&dir.join("usage.log"));
        assert_eq!(entries.len(), 3, "{entries:?}");
        assert_eq!(entries[0]["ts"], 1700000001.0);
        assert_eq!(entries[2]["ts"], 1700000003.0);
        remove_tree(&dir);
    }

    #[test]
    fn oversized_line_without_newline_is_skipped_without_unbounded_alloc() {
        let dir = temp_root("dashboard-oversized-line");
        let repo = dir.to_string_lossy().into_owned();
        let mut payload = vec![b'x'; ingest::MAX_LINE_BYTES + 128];
        payload.push(b'\n');
        payload.extend_from_slice(
            format!("{{\"ts\":1700000004.0,\"tool\":\"build\",\"repo\":\"{repo}\",\"repo_name\":\"r\"}}\n").as_bytes(),
        );
        let log = dir.join("usage.log");
        write_file(&log, &payload).unwrap();
        let entries = read_usage_entries(&log);
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0]["ts"], 1700000004.0);
        remove_tree(&dir);
    }
}
