//! Anomaly detection and time-series bucketing for dashboard analytics.

use std::collections::{BTreeMap, HashMap};

use crate::dashboard::data::types::{AnomalyRow, RepoAggRow, TimeBucket, TimeWindow, ToolAggRow};
use crate::error::ExitClass;
use crate::journal::{estimated_tokens_saved, UsageEntry};

pub(super) fn detect_anomalies(
    schema_skew_repos: &HashMap<String, usize>,
    repo_aggs: &BTreeMap<String, RepoAggRow>,
    tool_aggs: &BTreeMap<String, ToolAggRow>,
) -> Vec<AnomalyRow> {
    let mut out = Vec::new();
    for (repo, count) in schema_skew_repos {
        out.push(AnomalyRow {
            severity: "ERR",
            signal: format!("{count}x exit=5 schema skew in {repo}"),
            action: format!("eg build ({repo})"),
        });
    }
    for r in repo_aggs.values() {
        if r.calls < 5 {
            continue;
        }
        let err_pct = 100.0 - r.reliability_pct;
        if err_pct >= 2.0 {
            out.push(AnomalyRow {
                severity: if err_pct >= 5.0 { "ERR" } else { "WARN" },
                signal: format!("{} err {err_pct:.1}% ({}/{})", r.display, r.errors, r.calls),
                action: format!("eg doctor ({})", r.display),
            });
        }
        if r.stale_rate_pct >= 10.0 {
            out.push(AnomalyRow {
                severity: if r.stale_rate_pct >= 20.0 {
                    "ERR"
                } else {
                    "WARN"
                },
                signal: format!("{} stale {:.1}%", r.display, r.stale_rate_pct),
                action: format!("eg build ({})", r.display),
            });
        }
    }
    for (tool, t) in tool_aggs {
        if t.calls < 5 || matches!(tool.as_str(), "build" | "usage" | "doctor" | "stats") {
            continue;
        }
        if t.miss_rate_pct >= 25.0 {
            out.push(AnomalyRow {
                severity: if t.miss_rate_pct >= 40.0 {
                    "ERR"
                } else {
                    "WARN"
                },
                signal: format!("{tool} miss {:.1}%", t.miss_rate_pct),
                action: format!("check scope/names ({tool})"),
            });
        }
        if let Some(p95) = t.p95.filter(|&p| p >= 500.0) {
            out.push(AnomalyRow {
                severity: if p95 >= 1000.0 { "ERR" } else { "WARN" },
                signal: format!("{tool} p95 {p95:.0}ms"),
                action: format!("narrow {tool} scope"),
            });
        }
    }
    out.sort_by(|a, b| {
        let rank = |s: &str| if s == "ERR" { 0 } else { 1 };
        rank(a.severity)
            .cmp(&rank(b.severity))
            .then(a.signal.cmp(&b.signal))
    });
    out.truncate(12);
    out
}

fn utc_day_label(ts_secs: i64) -> String {
    let z = ts_secs.div_euclid(86_400) + 719_468;
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    format!("{m:02}/{d:02}")
}

pub(super) fn build_buckets(
    entries: &[&UsageEntry],
    window: TimeWindow,
    now_secs: f64,
) -> Vec<TimeBucket> {
    let (start, step, count, hourly) = match window {
        TimeWindow::Hours24 => (now_secs - 24.0 * 3600.0, 3600.0, 24usize, true),
        TimeWindow::Days7 => (now_secs - 7.0 * 86_400.0, 86_400.0, 7usize, false),
        TimeWindow::Days30 => (now_secs - 30.0 * 86_400.0, 2.0 * 86_400.0, 15usize, false),
        TimeWindow::All => {
            let mut min_ts = f64::INFINITY;
            let mut max_ts = f64::NEG_INFINITY;
            for e in entries {
                if let Some(ts) = e.ts {
                    min_ts = min_ts.min(ts);
                    max_ts = max_ts.max(ts);
                }
            }
            if !min_ts.is_finite() {
                return Vec::new();
            }
            let span = (max_ts - min_ts).max(86_400.0);
            let n = ((span / 86_400.0).ceil() as usize).clamp(1, 14);
            (min_ts, span / n as f64, n, false)
        }
    };
    let mut buckets: Vec<TimeBucket> = (0..count)
        .map(|i| {
            let t = (start + (i as f64 + 0.5) * step) as i64;
            let label = if hourly {
                format!("{:02}", t.rem_euclid(86_400) / 3600)
            } else {
                utc_day_label(t)
            };
            TimeBucket {
                label,
                calls: 0,
                saved_tokens: 0,
                incomplete: i + 1 == count && window != TimeWindow::All,
            }
        })
        .collect();

    for e in entries {
        let Some(ts) = e.ts else { continue };
        if ts < start {
            continue;
        }
        let idx = (((ts - start) / step).floor() as isize).clamp(0, count as isize - 1) as usize;
        buckets[idx].calls += 1;
        if ExitClass::of(e.exit_code) == ExitClass::Ok {
            let result_count = e.result_count.max(0) as usize;
            let shown = e.shown.unwrap_or(e.result_count).max(0) as usize;
            buckets[idx].saved_tokens += estimated_tokens_saved(&e.tool, shown, result_count, 1);
        }
    }
    buckets
}
