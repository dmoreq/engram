use super::*;
use serde_json::json;

pub(super) fn stub_candidate(detector: &str) -> ReuseCandidateRow {
    ReuseCandidateRow {
        repo: "r".to_string(),
        repo_path: "/r".to_string(),
        detector: detector.to_string(),
        symbol: "a".to_string(),
        canonical: "b".to_string(),
        canonical_callers: 1,
        overlap_pct: Some(100),
        confidence: "high".to_string(),
        loc_saving: 1,
        reuse_count: 0,
    }
}

#[test]
fn reuse_scan_cache_hits_until_the_index_changes() {
    let dir = crate::db::test_support::temp_root("reuse-scan-cache");
    let repo = dir.join("repo");
    crate::db::test_support::make_dir_all(repo.join(".engram")).unwrap();
    crate::db::test_support::write_file(repo.join(".engram").join("index.db"), b"").unwrap();
    let mut repos: HashMap<String, PathBuf> = HashMap::new();
    repos.insert("repo".to_string(), repo.clone());
    let labels = HashMap::new();

    let (_, first_hit, _) = cached_scan(&repos, &labels);
    let (_, second_hit, _) = cached_scan(&repos, &labels);
    assert!(!first_hit, "first scan must compute");
    assert!(second_hit, "second scan with an unchanged index must hit");

    std::thread::sleep(std::time::Duration::from_millis(5));
    crate::db::test_support::write_file(repo.join(".engram").join("index.db"), b"x").unwrap();
    let (_, third_hit, _) = cached_scan(&repos, &labels);
    assert!(!third_hit, "changed index must recompute");
    crate::db::test_support::remove_tree(&dir);
}

#[test]
fn summary_and_detector_counts() {
    let empty = summarize_reuse_metrics(&[], 0, 0);
    assert_eq!(empty.total_candidates, 0);
    assert_eq!(empty.avg_callers, 0.0);

    let candidates = vec![
        stub_candidate("D1"),
        stub_candidate("D2"),
        stub_candidate("D4"),
        stub_candidate("D4"),
    ];
    let summary = summarize_reuse_metrics(&candidates, 4, 0);
    assert_eq!(summary.detector_counts["D1"], 1);
    assert_eq!(summary.detector_counts["D2"], 1);
    assert_eq!(summary.detector_counts["D4"], 2);
}

#[test]
fn prewrite_feed_keeps_only_search_and_reuse_newest_first() {
    let entries = vec![
        json!({ "tool": "search", "ts": 100.0, "repo": "/r", "repo_name": "r", "shown": 3, "latency_us": 100, "args": { "terms": "alpha" } }),
        json!({ "tool": "mem_query", "ts": 150.0, "repo": "/r", "repo_name": "r", "shown": 9, "latency_us": 50, "args": { "terms": "x" } }),
        json!({ "tool": "reuse", "ts": 200.0, "repo": "/r", "repo_name": "r", "result_count": 2, "latency_us": 200, "args": {} }),
    ];
    let (feed, count) = collect_prewrite_searches(&entries);
    assert_eq!(count, 2);
    assert_eq!(feed.len(), 2, "{feed:?}");
    assert_eq!(feed[0].tool, "reuse");
    assert_eq!(feed[0].shown, 2);
    assert_eq!(feed[1].tool, "search");
    assert_eq!(feed[1].shown, 3);
}
