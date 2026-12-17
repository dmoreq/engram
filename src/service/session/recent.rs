//! Newest-first call rows for a live feed. Same scope filter, outcome classes,
//! and saved-token table as the aggregates, so a row never disagrees with them.

use serde_json::{json, Value};

use crate::dashboard::data::analytics::entry_matches_filter;
use crate::dashboard::data::types::AnalyticsFilter;
use crate::error::ExitClass;
use crate::journal::{estimated_tokens_saved, net_tokens_saved, UsageEntry};

/// Rows kept: enough for a pane feed, small enough for a 5 s poll.
const RECENT_LIMIT: usize = 12;

pub(super) fn recent_calls(
    entries: &[UsageEntry],
    lo: f64,
    filter: &AnalyticsFilter,
) -> Vec<Value> {
    let mut rows: Vec<&UsageEntry> = entries
        .iter()
        .filter(|e| e.ts.is_some_and(|t| t >= lo) && entry_matches_filter(e, filter))
        .collect();
    rows.sort_by(|a, b| b.ts.partial_cmp(&a.ts).unwrap_or(std::cmp::Ordering::Equal));
    rows.into_iter().take(RECENT_LIMIT).map(row).collect()
}

fn row(e: &UsageEntry) -> Value {
    let class = ExitClass::of(e.exit_code);
    let result_count = e.result_count.max(0) as usize;
    let shown = e.shown.unwrap_or(e.result_count).max(0) as usize;
    let saved = if class == ExitClass::Ok {
        estimated_tokens_saved(&e.tool, shown, result_count, 1)
    } else {
        0
    };
    let noop = e.tool == "build" && e.mode.as_deref() == Some("noop");
    let net_saved = e.net_saved_tokens.unwrap_or_else(|| {
        if class == ExitClass::Ok {
            net_tokens_saved(
                &e.tool,
                shown,
                result_count,
                e.output_bytes.unwrap_or(0),
                e.dup,
                noop,
            ) as u64
        } else {
            0
        }
    });
    let outcome = e.outcome_label.as_deref().unwrap_or(match class {
        ExitClass::Ok => "ok",
        ExitClass::Empty => "empty",
        ExitClass::Ambiguous => "ambiguous",
        ExitClass::Error => "error",
    });
    json!({
        "t": e.ts.unwrap_or(0.0) as i64,
        "tool": e.tool,
        "outcome": outcome,
        "latency_ms": e.latency_us.map(|us| (us / 10.0).round() / 100.0),
        "items": shown,
        "saved_tokens": saved,
        "net_saved_tokens": net_saved,
        "output_bytes": e.output_bytes,
        "src_bytes": e.src_bytes,
        "dup": e.dup,
        "autobuild_ms": e.autobuild_us.map(|us| (us as f64 / 100.0).round() / 10.0),
        "mem_keys": e.mem_keys,
        "stale": e.stale,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn call(ts: f64, tool: &str, exit_code: i64) -> UsageEntry {
        UsageEntry {
            tool: tool.into(),
            ts: Some(ts),
            exit_code,
            repo: Some("/r".into()),
            shown: Some(2),
            result_count: 2,
            latency_us: Some(1500.0),
            ..Default::default()
        }
    }

    #[test]
    fn newest_first_capped_and_classified() {
        let mut all: Vec<UsageEntry> = (0..20).map(|i| call(i as f64, "search", 0)).collect();
        all.push(call(99.0, "callers", 1));
        let rows = recent_calls(&all, 0.0, &AnalyticsFilter::default());
        assert_eq!(rows.len(), RECENT_LIMIT);
        assert_eq!(rows[0]["tool"], "callers");
        assert_eq!(rows[0]["outcome"], "empty");
        assert_eq!(rows[0]["saved_tokens"], 0);
        assert_eq!(rows[1]["outcome"], "ok");
        assert_eq!(rows[1]["latency_ms"], 1.5);
    }

    #[test]
    fn window_start_drops_older_calls() {
        let all = vec![call(5.0, "search", 0), call(50.0, "search", 0)];
        assert_eq!(
            recent_calls(&all, 10.0, &AnalyticsFilter::default()).len(),
            1
        );
    }
}
