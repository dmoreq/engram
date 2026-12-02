//! Typed dashboard summary assembly: percentiles, reliability, token savings,
//! session recall, recent graph window, and per-dimension rollups.

use std::collections::{BTreeMap, HashMap};

use serde_json::Value;

use crate::dashboard::data::types::{
    LastReuseScanInfo, RecentQueryRow, RepoAggRow, SummaryData, ToolAggRow, WorktreeAggRow,
};

use super::*;

pub(super) struct EntryView<'a> {
    pub(super) tool: &'a str,
    pub(super) exit_code: i64,
    pub(super) shown: usize,
    pub(super) result_count: usize,
    pub(super) lat_us: Option<f64>,
    pub(super) ts: f64,
    pub(super) repo_name: &'a str,
    pub(super) repo_key: &'a str,
    pub(super) repo_display: String,
    pub(super) repo_main: Option<String>,
    pub(super) is_worktree: bool,
    pub(super) agent_name: &'a str,
    pub(super) session_name: &'a str,
    pub(super) session_tagged: bool,
    pub(super) mode: Option<&'a str>,
    pub(super) truncated: bool,
    pub(super) facts: EntryFacts,
}

impl<'a> EntryView<'a> {
    /// `None` when the entry does not name a live repository.
    pub(super) fn parse(e: &'a Value) -> Option<EntryView<'a>> {
        let tool = e.get("tool").and_then(Value::as_str).unwrap_or("unknown");
        let repo_key = e
            .get("repo")
            .and_then(Value::as_str)
            .filter(|s| crate::journal::liveness::repo_is_live(Some(s)))?;
        let repo_name = e
            .get("repo_name")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty());
        let is_worktree = e.get("worktree").and_then(Value::as_bool).unwrap_or(false);
        let (bucket, folded) = crate::repo::canonical_repo_bucket(repo_key, is_worktree);
        let repo_main = folded.then_some(bucket);
        let repo_display = match &repo_main {
            Some(main) => main_display(main),
            None => repo_name.unwrap_or(UNATTRIBUTED).to_string(),
        };
        Some(EntryView {
            tool,
            exit_code: e.get("exit_code").and_then(Value::as_i64).unwrap_or(0),
            shown: e
                .get("shown")
                .and_then(Value::as_u64)
                .or_else(|| e.get("result_count").and_then(Value::as_u64))
                .unwrap_or(0) as usize,
            result_count: e.get("result_count").and_then(Value::as_u64).unwrap_or(0) as usize,
            lat_us: e.get("latency_us").and_then(Value::as_f64),
            ts: e.get("ts").and_then(Value::as_f64).unwrap_or(0.0),
            repo_name: repo_name.unwrap_or(UNATTRIBUTED),
            repo_key,
            repo_display,
            repo_main,
            is_worktree,
            agent_name: e
                .get("agent")
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
                .unwrap_or("user"),
            session_name: e
                .get("session")
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
                .unwrap_or("default"),
            session_tagged: e
                .get("session")
                .and_then(Value::as_str)
                .is_some_and(|s| !s.is_empty()),
            mode: e.get("mode").and_then(Value::as_str),
            truncated: e.get("truncated").and_then(Value::as_bool).unwrap_or(false),
            facts: {
                let class = classify(tool);
                EntryFacts {
                    is_graph: class.graph,
                    is_reuse: class.reuse,
                    is_search: tool == "search",
                    is_mem: class.memory,
                    is_mem_read: class.mem_read,
                    is_mem_write: class.mem_write,
                }
            },
        })
    }
}

pub(super) fn summary_data(mut state: SummaryState, entries: &[Value]) -> SummaryData {
    let total_calls = state.recorded;
    let (p50, p95, avg) = compute_percentiles(&mut state.latencies_ms);
    let (graph_p50, graph_p95, graph_avg) = compute_percentiles(&mut state.graph_latencies_ms);
    let recent_graph_queries = recent_graph_window(entries);
    let tool_aggs = format_tool_aggs(state.tool_aggs);
    let repo_aggs = format_aggs(state.repo_aggs);
    let agent_aggs = format_aggs(state.agent_aggs);
    let reliability_pct = rel_pct(state.errors, total_calls);
    let graph_reliability_pct = rel_pct(state.graph_errors, state.graph_calls);
    let saved_dollars = state.saved_tokens as f64 * crate::journal::PRICE_PER_TOKEN;
    let graph_saved_dollars = state.graph_saved_tokens as f64 * crate::journal::PRICE_PER_TOKEN;
    let cache_weighted_dollars_low = saved_dollars * crate::journal::CACHE_READ_LOW;
    let cache_weighted_dollars_high = saved_dollars * crate::journal::CACHE_READ_HIGH;
    let session_count = state.sessions.len();
    let memory_session_count = state.memory_sessions.len();
    let session_recall_pct = if session_count > 0 {
        100.0 * memory_session_count as f64 / session_count as f64
    } else {
        0.0
    };

    SummaryData {
        window: "retained_journal".to_string(),
        total_calls,
        error_count: state.errors,
        reliability_pct,
        p50_ms: p50,
        p95_ms: p95,
        avg_ms: avg,
        saved_tokens: state.saved_tokens,
        saved_dollars,
        cache_weighted_dollars_low,
        cache_weighted_dollars_high,
        graph_calls: state.graph_calls,
        graph_errors: state.graph_errors,
        graph_reliability_pct,
        graph_p50_ms: graph_p50,
        graph_p95_ms: graph_p95,
        graph_avg_ms: graph_avg,
        graph_saved_tokens: state.graph_saved_tokens,
        graph_saved_dollars,
        session_count,
        memory_session_count,
        session_recall_pct,
        tool_aggs,
        repo_aggs,
        agent_aggs,
        recent_graph_queries,
    }
}

fn format_tool_aggs(tool_aggs: HashMap<String, ToolAgg>) -> BTreeMap<String, ToolAggRow> {
    tool_aggs
        .into_iter()
        .map(|(k, mut v)| {
            let (p50, p95, _) = compute_percentiles(&mut v.latencies);
            (
                k,
                ToolAggRow {
                    calls: v.calls,
                    errors: v.errors,
                    shown: v.shown,
                    p50,
                    p95,
                    saved_tokens: v.saved_tokens,
                },
            )
        })
        .collect()
}

fn rel_pct(errors: usize, calls: usize) -> f64 {
    if calls > 0 {
        100.0 * (calls - errors) as f64 / calls as f64
    } else {
        100.0
    }
}

fn format_aggs(aggs: HashMap<String, RepoAgg>) -> BTreeMap<String, RepoAggRow> {
    aggs.into_iter()
        .map(|(k, v)| {
            let search_hit_rate_pct = (v.search_calls > 0)
                .then(|| 100.0 * v.search_hit_calls as f64 / v.search_calls as f64);
            let memory_read_hit_rate_pct = (v.memory_reads > 0)
                .then(|| 100.0 * v.memory_read_hits as f64 / v.memory_reads as f64);
            let last_reuse_scan = v.last_reuse_scan.map(|s| LastReuseScanInfo {
                ts: s.ts,
                result_count: s.result_count,
                limit_capped: s.limit_capped,
                prev_result_count: s.prev_result_count,
                prev_ts: s.prev_ts,
            });
            let worktrees = v
                .worktrees
                .into_iter()
                .map(|(name, w)| {
                    (
                        name,
                        WorktreeAggRow {
                            calls: w.calls,
                            errors: w.errors,
                            last_ts: w.last_ts,
                        },
                    )
                })
                .collect();
            (
                k,
                RepoAggRow {
                    display: v.display,
                    calls: v.calls,
                    errors: v.errors,
                    graph_calls: v.graph_calls,
                    graph_errors: v.graph_errors,
                    last_ts: v.last_ts,
                    reliability_pct: rel_pct(v.errors, v.calls),
                    saved_tokens: v.tokens_saved,
                    search_calls: v.search_calls,
                    search_hit_rate_pct,
                    last_reuse_scan,
                    memory_reads: v.memory_reads,
                    memory_read_hit_rate_pct,
                    worktree: v.worktree,
                    worktrees,
                },
            )
        })
        .collect()
}

fn recent_graph_window(entries: &[Value]) -> Vec<RecentQueryRow> {
    entries
        .iter()
        .rev()
        .filter(|e| classify(e.get("tool").and_then(Value::as_str).unwrap_or("")).graph)
        .take(200)
        .map(|e| {
            let tool = e
                .get("tool")
                .and_then(Value::as_str)
                .unwrap_or("unknown")
                .to_string();
            let repo = e
                .get("repo")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            let repo_name = e
                .get("repo_name")
                .and_then(Value::as_str)
                .unwrap_or(UNATTRIBUTED)
                .to_string();
            let is_worktree = e.get("worktree").and_then(Value::as_bool).unwrap_or(false);
            let (repo_main, repo_main_name) = if is_worktree && !repo.is_empty() {
                if let Some(main) = crate::repo::cached_worktree_main_root(Path::new(&repo)) {
                    let name = main.file_name().map(|n| n.to_string_lossy().into_owned());
                    (Some(main.to_string_lossy().into_owned()), name)
                } else {
                    (None, None)
                }
            } else {
                (None, None)
            };
            let shown = e
                .get("shown")
                .and_then(Value::as_u64)
                .or_else(|| e.get("result_count").and_then(Value::as_u64))
                .unwrap_or(0) as usize;
            let latency_ms = e
                .get("latency_us")
                .and_then(Value::as_f64)
                .filter(|&u| u >= 0.0)
                .map(|u| u / 1000.0);
            let exit_code = e.get("exit_code").and_then(Value::as_i64).unwrap_or(0);
            RecentQueryRow {
                tool,
                repo,
                repo_name,
                repo_main,
                repo_main_name,
                shown,
                latency_ms,
                exit_code,
            }
        })
        .collect()
}
