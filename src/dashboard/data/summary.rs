//! Usage-log summary aggregation: reliability, latency percentiles, and
//! token-savings accounting folded per tool and repository in one pass.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::Path;

use crate::dashboard::data::types::{RecentQueryRow, RepoAggRow, SummaryData, ToolAggRow};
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

#[derive(Default)]
struct ToolAgg {
    calls: usize,
    errors: usize,
    latencies_ms: Vec<f64>,
    saved_tokens: usize,
}

#[derive(Default)]
struct RepoAgg {
    display: String,
    calls: usize,
    errors: usize,
    saved_tokens: usize,
    search_calls: usize,
    search_hits: usize,
    memory_reads: usize,
    memory_read_hits: usize,
}

impl RepoAgg {
    fn record(&mut self, tool: &str, shown: usize, is_err: bool, is_ok: bool, saved: usize) {
        self.calls += 1;
        if is_err {
            self.errors += 1;
        } else if is_ok {
            self.saved_tokens += saved;
        }
        if tool == "search" {
            self.search_calls += 1;
            if shown > 0 {
                self.search_hits += 1;
            }
        }
        if matches!(tool, "mem_query" | "mem_get" | "mem_export") {
            self.memory_reads += 1;
            if shown > 0 {
                self.memory_read_hits += 1;
            }
        }
    }
}

fn rel_pct(errors: usize, calls: usize) -> f64 {
    if calls > 0 {
        100.0 * (calls.saturating_sub(errors)) as f64 / calls as f64
    } else {
        100.0
    }
}

fn hit_rate(hits: usize, calls: usize) -> Option<f64> {
    (calls > 0).then(|| 100.0 * hits as f64 / calls as f64)
}

fn main_display(main: &str) -> String {
    Path::new(main)
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| main.to_string())
}

pub(super) fn compute_summary(entries: &[UsageEntry]) -> SummaryData {
    if entries.is_empty() {
        return SummaryData::default();
    }

    let mut recorded = 0usize;
    let mut errors = 0usize;
    let mut saved_tokens = 0usize;
    let mut latencies_ms = Vec::with_capacity(entries.len());
    let mut graph_calls = 0usize;
    let mut graph_errors = 0usize;
    let mut sessions = HashSet::new();
    let mut memory_sessions = HashSet::new();
    let mut tool_aggs: HashMap<String, ToolAgg> = HashMap::new();
    let mut repo_aggs: HashMap<String, RepoAgg> = HashMap::new();
    let mut agent_aggs: HashMap<String, RepoAgg> = HashMap::new();
    let mut recent_graph_queries = Vec::new();

    for e in entries {
        let Some(repo_key) = e.repo.as_deref() else {
            continue;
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
        let result_count = e.result_count.max(0) as usize;
        let shown = e.shown.unwrap_or(e.result_count).max(0) as usize;
        let lat_ms = e.latency_us.map(|us| us / 1000.0);
        let agent_name = e
            .agent
            .as_deref()
            .filter(|s| !s.is_empty())
            .unwrap_or("user");
        let is_graph = is_graph_tool(tool);

        recorded += 1;
        if is_graph {
            graph_calls += 1;
        }
        if let Some(sess) = e.session.as_deref().filter(|s| !s.is_empty()) {
            sessions.insert(sess.to_string());
            if tool.starts_with("mem_") {
                memory_sessions.insert(sess.to_string());
            }
        }
        let class = ExitClass::of(e.exit_code);
        let is_err = class == ExitClass::Error;
        let is_ok = class == ExitClass::Ok;
        let saved = if is_ok {
            estimated_tokens_saved(tool, shown, result_count, 1)
        } else {
            0
        };
        if is_err {
            errors += 1;
            if is_graph {
                graph_errors += 1;
            }
        } else if is_ok {
            saved_tokens += saved;
        }
        if let Some(ms) = lat_ms {
            latencies_ms.push(ms);
        }

        let ta = tool_aggs.entry(tool.to_string()).or_default();
        ta.calls += 1;
        if is_err {
            ta.errors += 1;
        } else if is_ok {
            ta.saved_tokens += saved;
        }
        if let Some(ms) = lat_ms {
            ta.latencies_ms.push(ms);
        }

        let bucket_key = repo_main.as_deref().unwrap_or(repo_key);
        let ra = repo_aggs.entry(bucket_key.to_string()).or_default();
        if ra.display.is_empty() {
            ra.display = repo_display;
        }
        ra.record(tool, shown, is_err, is_ok, saved);

        let aa = agent_aggs.entry(agent_name.to_string()).or_default();
        if aa.display.is_empty() {
            aa.display = agent_name.to_string();
        }
        aa.record(tool, shown, is_err, is_ok, saved);

        if is_graph {
            let repo_main_name = repo_main.as_deref().map(main_display);
            recent_graph_queries.push(RecentQueryRow {
                tool: tool.to_string(),
                repo: repo_key.to_string(),
                repo_name: repo_name.to_string(),
                repo_main,
                repo_main_name,
                shown,
                latency_ms: lat_ms,
                exit_code: e.exit_code,
            });
        }
    }

    recent_graph_queries.reverse();
    recent_graph_queries.truncate(100);

    let (p50_ms, p95_ms, avg_ms) = percentiles_ms(&mut latencies_ms);
    let saved_dollars = saved_tokens as f64 * PRICE_PER_TOKEN;
    let session_count = sessions.len();
    let memory_session_count = memory_sessions.len();

    let tool_aggs = tool_aggs
        .into_iter()
        .map(|(k, mut a)| {
            let (p50, p95, _) = percentiles_ms(&mut a.latencies_ms);
            (
                k,
                ToolAggRow {
                    calls: a.calls,
                    errors: a.errors,
                    p50,
                    p95,
                    saved_tokens: a.saved_tokens,
                },
            )
        })
        .collect();

    let format_aggs = |map: HashMap<String, RepoAgg>| -> BTreeMap<String, RepoAggRow> {
        map.into_iter()
            .map(|(k, r)| {
                (
                    k,
                    RepoAggRow {
                        display: r.display,
                        calls: r.calls,
                        errors: r.errors,
                        reliability_pct: rel_pct(r.errors, r.calls),
                        saved_tokens: r.saved_tokens,
                        search_hit_rate_pct: hit_rate(r.search_hits, r.search_calls),
                        memory_read_hit_rate_pct: hit_rate(r.memory_read_hits, r.memory_reads),
                    },
                )
            })
            .collect()
    };

    SummaryData {
        total_calls: recorded,
        error_count: errors,
        reliability_pct: rel_pct(errors, recorded),
        p50_ms,
        p95_ms,
        avg_ms,
        saved_tokens,
        saved_dollars,
        cache_weighted_dollars_low: saved_dollars * CACHE_READ_LOW,
        cache_weighted_dollars_high: saved_dollars * CACHE_READ_HIGH,
        graph_reliability_pct: rel_pct(graph_errors, graph_calls),
        session_count,
        memory_session_count,
        session_recall_pct: if session_count > 0 {
            100.0 * memory_session_count as f64 / session_count as f64
        } else {
            0.0
        },
        tool_aggs,
        repo_aggs: format_aggs(repo_aggs),
        agent_aggs: format_aggs(agent_aggs),
        recent_graph_queries,
    }
}

#[cfg(test)]
mod summary_tests {
    use super::*;
    use crate::db::test_support::{remove_tree, temp_root};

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
}
