//! Pure in-memory analytics engine: time-window slicing, period-over-period
//! deltas, pillar ROI attribution, outcome/quality funnel, and anomaly detection.

use std::collections::{HashMap, HashSet};
use std::path::Path;

use crate::dashboard::data::analytics_agg::{
    pct, pillar_rows, rel_pct, repo_agg_rows, tool_agg_rows, AggCounter,
};
use crate::dashboard::data::analytics_signals::{build_buckets, detect_anomalies};
use crate::dashboard::data::types::*;
use crate::error::ExitClass;
use crate::journal::{
    estimated_tokens_saved, percentiles_ms, UsageEntry, CACHE_READ_HIGH, CACHE_READ_LOW,
    PRICE_PER_TOKEN,
};
use crate::repo::UNATTRIBUTED;

fn is_graph_tool(tool: &str) -> bool {
    matches!(
        tool,
        "callers" | "callees" | "context" | "impact" | "symbols" | "imports" | "build"
    )
}

fn pillar_for(tool: &str) -> &'static str {
    match tool {
        "reuse" => "Reuse",
        "search" => "Search",
        "symbols" => "Symbols",
        "build" => "Build",
        "callers" | "callees" | "context" | "impact" | "imports" => "Graph",
        t if t.starts_with("mem_") => "Memory",
        _ => "Other",
    }
}

fn main_display(main: &str) -> String {
    Path::new(main)
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| main.to_string())
}

pub(crate) fn entry_matches_filter(e: &UsageEntry, filter: &AnalyticsFilter) -> bool {
    let Some(repo_key) = e.repo.as_deref() else {
        return false;
    };
    if let Some(ref rf) = filter.repo {
        let (bucket, folded) = crate::repo::canonical_repo_bucket(repo_key, e.worktree);
        let key = if folded { bucket.as_str() } else { repo_key };
        if key != rf && repo_key != rf {
            return false;
        }
    }
    if let Some(ref af) = filter.agent {
        let agent = e
            .agent
            .as_deref()
            .filter(|s| !s.is_empty())
            .unwrap_or("user");
        if agent != af {
            return false;
        }
    }
    match filter.surface {
        SurfaceFilter::All => true,
        SurfaceFilter::Cli => e.surface.as_deref().unwrap_or("cli") == "cli",
        SurfaceFilter::Mcp => e.surface.as_deref() == Some("mcp"),
    }
}

#[derive(Default)]
struct FoldAcc {
    total_calls: usize,
    errors: usize,
    misses: usize,
    stale: usize,
    truncated: usize,
    schema_skew_repos: HashMap<String, usize>,
    saved_tokens: usize,
    latencies_ms: Vec<f64>,
    graph_calls: usize,
    graph_errors: usize,
    sessions: HashSet<String>,
    memory_sessions: HashSet<String>,
    tool_aggs: HashMap<String, AggCounter>,
    repo_aggs: HashMap<String, AggCounter>,
    agent_aggs: HashMap<String, AggCounter>,
    pillar_tokens: HashMap<&'static str, (usize, usize)>,
    funnel: OutcomeFunnel,
    recent_graph_queries: Vec<RecentQueryRow>,
}

/// Per-entry values derived once in `FoldAcc::push` and shared by its helpers.
struct EntryFacts<'a> {
    tool: &'a str,
    repo_key: &'a str,
    repo_name: &'a str,
    repo_main: Option<String>,
    repo_display: String,
    agent_name: &'a str,
    shown: usize,
    lat_ms: Option<f64>,
    class: ExitClass,
    saved: usize,
    is_graph: bool,
}

impl FoldAcc {
    fn push(&mut self, e: &UsageEntry, collect_details: bool) {
        let Some(repo_key) = e.repo.as_deref() else {
            return;
        };
        let tool = e.tool.as_str();
        let repo_name = e
            .repo_name
            .as_deref()
            .filter(|s| !s.is_empty())
            .unwrap_or(UNATTRIBUTED);
        let (bucket, folded) = crate::repo::canonical_repo_bucket(repo_key, e.worktree);
        let repo_main = folded.then_some(bucket);
        let repo_display = match &repo_main {
            Some(main) => main_display(main),
            None => repo_name.to_string(),
        };
        let shown = e.shown.unwrap_or(e.result_count).max(0) as usize;
        let class = ExitClass::of(e.exit_code);
        let saved = if class == ExitClass::Ok {
            estimated_tokens_saved(tool, shown, e.result_count.max(0) as usize, 1)
        } else {
            0
        };
        let facts = EntryFacts {
            tool,
            repo_key,
            repo_name,
            repo_main,
            repo_display,
            agent_name: e
                .agent
                .as_deref()
                .filter(|s| !s.is_empty())
                .unwrap_or("user"),
            shown,
            lat_ms: e.latency_us.map(|us| us / 1000.0),
            class,
            saved,
            is_graph: is_graph_tool(tool),
        };
        self.count_totals(e, &facts);
        self.count_outcome(e, &facts);
        if collect_details {
            self.record_details(e, &facts);
        }
    }

    fn count_totals(&mut self, e: &UsageEntry, f: &EntryFacts<'_>) {
        self.total_calls += 1;
        if e.stale {
            self.stale += 1;
            self.funnel.stale += 1;
        }
        if e.truncated {
            self.truncated += 1;
            self.funnel.truncated += 1;
        }
        if e.surface.as_deref() == Some("mcp") {
            self.funnel.mcp_calls += 1;
        } else {
            self.funnel.cli_calls += 1;
        }
        if f.is_graph {
            self.graph_calls += 1;
        }
        if let Some(sess) = e.session.as_deref().filter(|s| !s.is_empty()) {
            self.sessions.insert(sess.to_string());
            if f.tool.starts_with("mem_") {
                self.memory_sessions.insert(sess.to_string());
            }
        }
    }

    fn count_outcome(&mut self, e: &UsageEntry, f: &EntryFacts<'_>) {
        match e.exit_code {
            0 => self.funnel.ok += 1,
            1 => self.funnel.empty_miss += 1,
            2 => self.funnel.usage_ambig += 1,
            5 => {
                self.funnel.engine_err += 1;
                *self
                    .schema_skew_repos
                    .entry(f.repo_display.clone())
                    .or_insert(0) += 1;
            }
            _ => self.funnel.engine_err += 1,
        }
        match f.class {
            ExitClass::Error => {
                self.errors += 1;
                if f.is_graph {
                    self.graph_errors += 1;
                }
            }
            ExitClass::Empty => self.misses += 1,
            ExitClass::Ambiguous => {}
            ExitClass::Ok => self.saved_tokens += f.saved,
        }
        if let Some(ms) = f.lat_ms {
            self.latencies_ms.push(ms);
        }
    }

    fn record_details(&mut self, e: &UsageEntry, f: &EntryFacts<'_>) {
        let (tool, shown, class, saved) = (f.tool, f.shown, f.class, f.saved);
        self.tool_aggs
            .entry(tool.to_string())
            .or_default()
            .record(tool, shown, class, e.stale, f.lat_ms, saved);

        let bucket_key = f.repo_main.as_deref().unwrap_or(f.repo_key);
        let ra = self.repo_aggs.entry(bucket_key.to_string()).or_default();
        if ra.display.is_empty() {
            ra.display = f.repo_display.clone();
        }
        ra.record(tool, shown, class, e.stale, None, saved);

        let aa = self.agent_aggs.entry(f.agent_name.to_string()).or_default();
        if aa.display.is_empty() {
            aa.display = f.agent_name.to_string();
        }
        aa.record(tool, shown, class, e.stale, None, saved);

        let p_entry = self.pillar_tokens.entry(pillar_for(tool)).or_insert((0, 0));
        p_entry.0 += 1;
        p_entry.1 += saved;

        if f.is_graph {
            self.recent_graph_queries.push(RecentQueryRow {
                tool: tool.to_string(),
                repo: f.repo_key.to_string(),
                repo_name: f.repo_name.to_string(),
                repo_main: f.repo_main.clone(),
                repo_main_name: f.repo_main.as_deref().map(main_display),
                shown,
                latency_ms: f.lat_ms,
                exit_code: e.exit_code,
            });
        }
    }

    fn finish_summary(mut self) -> (SummaryData, OutcomeFunnel, Vec<PillarRow>, Vec<AnomalyRow>) {
        self.recent_graph_queries.reverse();
        self.recent_graph_queries.truncate(100);

        let (p50_ms, p95_ms, avg_ms) = percentiles_ms(&mut self.latencies_ms);
        let saved_dollars = self.saved_tokens as f64 * PRICE_PER_TOKEN;
        let total = self.total_calls;

        let tool_aggs = tool_agg_rows(self.tool_aggs);
        let repo_aggs = repo_agg_rows(self.repo_aggs, total);
        let agent_aggs = repo_agg_rows(self.agent_aggs, total);
        let pillars = pillar_rows(self.pillar_tokens, self.saved_tokens);
        let anomalies = detect_anomalies(&self.schema_skew_repos, &repo_aggs, &tool_aggs);

        let session_count = self.sessions.len();
        let memory_session_count = self.memory_sessions.len();
        let summary = SummaryData {
            total_calls: total,
            error_count: self.errors,
            miss_count: self.misses,
            stale_count: self.stale,
            truncated_count: self.truncated,
            reliability_pct: rel_pct(self.errors, total),
            miss_rate_pct: pct(self.misses, total),
            stale_rate_pct: pct(self.stale, total),
            p50_ms,
            p95_ms,
            avg_ms,
            saved_tokens: self.saved_tokens,
            saved_dollars,
            cache_weighted_dollars_low: saved_dollars * CACHE_READ_LOW,
            cache_weighted_dollars_high: saved_dollars * CACHE_READ_HIGH,
            graph_reliability_pct: rel_pct(self.graph_errors, self.graph_calls),
            session_count,
            memory_session_count,
            session_recall_pct: pct(memory_session_count, session_count),
            tool_aggs,
            repo_aggs,
            agent_aggs,
            recent_graph_queries: self.recent_graph_queries,
        };
        (summary, self.funnel, pillars, anomalies)
    }
}

pub(crate) fn compute_analytics(
    entries: &[UsageEntry],
    filter: &AnalyticsFilter,
    now_secs: f64,
) -> AnalyticsView {
    let mut cur_acc = FoldAcc::default();
    let mut prev_acc = FoldAcc::default();
    let mut cur_refs: Vec<&UsageEntry> = Vec::new();
    let dur = filter.window.duration_secs();

    for e in entries {
        if !entry_matches_filter(e, filter) {
            continue;
        }
        match dur {
            Some(w) => {
                let Some(ts) = e.ts else { continue };
                let cur_start = now_secs - w;
                let prev_start = now_secs - 2.0 * w;
                if ts >= cur_start {
                    cur_acc.push(e, true);
                    cur_refs.push(e);
                } else if ts >= prev_start {
                    prev_acc.push(e, false);
                }
            }
            None => {
                cur_acc.push(e, true);
                cur_refs.push(e);
            }
        }
    }

    let (summary, funnel, pillars, anomalies) = cur_acc.finish_summary();
    let has_prev = dur.is_some();
    let prev_calls = prev_acc.total_calls;
    let (prev_sum, _, _, _) = prev_acc.finish_summary();

    let deltas = PeriodDeltas {
        calls: DeltaMetric {
            current: summary.total_calls as f64,
            previous: has_prev.then_some(prev_calls as f64),
            prev_base: prev_calls,
        },
        reliability_pp: DeltaMetric {
            current: summary.reliability_pct,
            previous: has_prev.then_some(prev_sum.reliability_pct),
            prev_base: prev_calls,
        },
        p95_ms: DeltaMetric {
            current: summary.p95_ms.unwrap_or(0.0),
            previous: if has_prev { prev_sum.p95_ms } else { None },
            prev_base: prev_calls,
        },
        saved_tokens: DeltaMetric {
            current: summary.saved_tokens as f64,
            previous: has_prev.then_some(prev_sum.saved_tokens as f64),
            prev_base: prev_calls,
        },
        stale_pp: DeltaMetric {
            current: summary.stale_rate_pct,
            previous: has_prev.then_some(prev_sum.stale_rate_pct),
            prev_base: prev_calls,
        },
    };

    let buckets = build_buckets(&cur_refs, filter.window, now_secs);
    AnalyticsView {
        summary,
        deltas,
        buckets,
        pillars,
        funnel,
        anomalies,
    }
}
