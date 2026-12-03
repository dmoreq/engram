//! Summary aggregation wrapper delegating to the unified analytics engine.

use crate::dashboard::data::analytics::compute_analytics;
use crate::dashboard::data::types::{AnalyticsFilter, SummaryData, TimeWindow};
use crate::journal::UsageEntry;

pub(super) fn compute_summary(entries: &[UsageEntry]) -> SummaryData {
    if entries.is_empty() {
        return SummaryData::default();
    }
    let filter = AnalyticsFilter {
        window: TimeWindow::All,
        ..Default::default()
    };
    compute_analytics(entries, &filter, 0.0).summary
}

#[cfg(test)]
mod summary_tests {
    use super::*;
    use crate::dashboard::data::types::SurfaceFilter;
    use crate::db::test_support::{remove_tree, temp_root};
    use crate::journal::estimated_tokens_saved;

    #[test]
    fn reuse_saved_tokens_and_shown_null_fallback_parity() {
        let dir = temp_root("summary-reuse-parity");
        let repo = dir.to_string_lossy().into_owned();
        let entry =
            |tool: &str, result_count: i64, shown: Option<i64>, exit_code: i64| UsageEntry {
                tool: tool.into(),
                repo: Some(repo.clone()),
                result_count,
                shown,
                exit_code,
                ..Default::default()
            };
        let entries = vec![
            entry("reuse", 3, Some(3), 0),
            entry("reuse", 2, Some(2), 0),
            entry("reuse", 0, Some(0), 1),
            entry("callers", 4, None, 0),
        ];
        let sum = compute_summary(&entries);
        let expected_reuse =
            estimated_tokens_saved("reuse", 3, 3, 1) + estimated_tokens_saved("reuse", 2, 2, 1);
        let expected_callers = estimated_tokens_saved("callers", 4, 4, 1);
        assert_eq!(sum.tool_aggs["reuse"].saved_tokens, expected_reuse);
        assert_eq!(sum.tool_aggs["callers"].saved_tokens, expected_callers);
        assert_eq!(sum.saved_tokens, expected_reuse + expected_callers);
        remove_tree(&dir);
    }

    #[test]
    fn analytics_cross_filter_and_window_consistency() {
        let now = 1_700_000_000.0;
        let mk =
            |ts: f64, tool: &str, repo: &str, agent: &str, surface: &str, exit: i64| UsageEntry {
                ts: Some(ts),
                tool: tool.into(),
                repo: Some(repo.into()),
                agent: Some(agent.into()),
                surface: Some(surface.into()),
                exit_code: exit,
                result_count: 1,
                shown: Some(1),
                stale: exit == 0 && tool == "search",
                ..Default::default()
            };
        let entries = vec![
            mk(now - 3600.0, "callers", "/r/a", "codex", "cli", 0),
            mk(now - 3600.0, "search", "/r/a", "codex", "mcp", 0),
            mk(now - 2.0 * 86_400.0, "reuse", "/r/b", "user", "cli", 5),
            mk(now - 10.0 * 86_400.0, "callers", "/r/a", "codex", "cli", 0),
        ];
        let f = AnalyticsFilter {
            window: TimeWindow::Days7,
            repo: Some("/r/a".into()),
            agent: None,
            surface: SurfaceFilter::All,
        };
        let view = compute_analytics(&entries, &f, now);
        assert_eq!(view.summary.total_calls, 2);
        let tool_sum: usize = view.summary.tool_aggs.values().map(|t| t.calls).sum();
        let repo_sum: usize = view.summary.repo_aggs.values().map(|r| r.calls).sum();
        assert_eq!(tool_sum, view.summary.total_calls);
        assert_eq!(repo_sum, view.summary.total_calls);
        assert_eq!(view.deltas.calls.prev_base, 1);

        let all_view = compute_analytics(
            &entries,
            &AnalyticsFilter {
                window: TimeWindow::Days7,
                ..Default::default()
            },
            now,
        );
        assert!(all_view.anomalies.iter().any(|a| a.severity == "ERR"));
    }
}
