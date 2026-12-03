//! Usage-log summary aggregation: reliability, latency percentiles, and
//! token-savings accounting folded per tool and repository.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::Path;

use serde_json::Value;

use crate::dashboard::data::types::{RecentQueryRow, RepoAggRow, SummaryData, ToolAggRow};
use crate::error::ExitClass;
use crate::repo::UNATTRIBUTED;

pub fn compute_summary(entries: &[Value]) -> SummaryData {
    if entries.is_empty() {
        return SummaryData::default();
    }
    let mut state = SummaryState::with_capacity(entries.len());
    for e in entries {
        state.record_entry(e);
    }
    summary_data(state, entries)
}

fn is_graph_tool(tool: &str) -> bool {
    matches!(
        tool,
        "callers" | "callees" | "context" | "impact" | "symbols" | "imports" | "build"
    )
}

fn is_mem_read(tool: &str) -> bool {
    matches!(tool, "mem_query" | "mem_get" | "mem_export")
}

struct EntryView<'a> {
    tool: &'a str,
    exit_code: i64,
    shown: usize,
    result_count: usize,
    lat_us: Option<f64>,
    repo_name: &'a str,
    repo_key: &'a str,
    repo_display: String,
    repo_main: Option<String>,
    agent_name: &'a str,
    session_name: &'a str,
    session_tagged: bool,
    is_graph: bool,
    is_search: bool,
    is_mem: bool,
    is_mem_read: bool,
}

impl<'a> EntryView<'a> {
    fn parse(e: &'a Value) -> Option<Self> {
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
        Some(Self {
            tool,
            exit_code: e.get("exit_code").and_then(Value::as_i64).unwrap_or(0),
            shown: e
                .get("shown")
                .and_then(Value::as_u64)
                .or_else(|| e.get("result_count").and_then(Value::as_u64))
                .unwrap_or(0) as usize,
            result_count: e.get("result_count").and_then(Value::as_u64).unwrap_or(0) as usize,
            lat_us: e.get("latency_us").and_then(Value::as_f64),
            repo_name: repo_name.unwrap_or(UNATTRIBUTED),
            repo_key,
            repo_display,
            repo_main,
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
            is_graph: is_graph_tool(tool),
            is_search: tool == "search",
            is_mem: tool.starts_with("mem_"),
            is_mem_read: is_mem_read(tool),
        })
    }
}

#[derive(Default)]
struct SummaryState {
    recorded: usize,
    errors: usize,
    saved_tokens: usize,
    latencies_ms: Vec<f64>,
    graph_calls: usize,
    graph_errors: usize,
    sessions: HashSet<String>,
    memory_sessions: HashSet<String>,
    tool_aggs: HashMap<String, ToolAgg>,
    repo_aggs: HashMap<String, RepoAgg>,
    agent_aggs: HashMap<String, RepoAgg>,
}

impl SummaryState {
    fn with_capacity(capacity: usize) -> Self {
        Self {
            latencies_ms: Vec::with_capacity(capacity),
            ..Default::default()
        }
    }

    fn record_entry(&mut self, e: &Value) {
        let Some(v) = EntryView::parse(e) else {
            return;
        };
        self.recorded += 1;
        if v.is_graph {
            self.graph_calls += 1;
        }
        if v.session_tagged {
            self.sessions.insert(v.session_name.to_string());
            if v.is_mem {
                self.memory_sessions.insert(v.session_name.to_string());
            }
        }
        let repo_key = v.repo_main.as_deref().unwrap_or(v.repo_key);
        let is_err = ExitClass::of(v.exit_code) == ExitClass::Error;
        let is_ok = ExitClass::of(v.exit_code) == ExitClass::Ok;
        let saved = if is_ok {
            crate::journal::estimated_tokens_saved(v.tool, v.shown, v.result_count, 1)
        } else {
            0
        };
        if is_err {
            self.errors += 1;
            if v.is_graph {
                self.graph_errors += 1;
            }
        } else if is_ok {
            self.saved_tokens += saved;
        }
        let lat_ms = v.lat_us.map(|us| us / 1000.0);
        if let Some(ms) = lat_ms {
            self.latencies_ms.push(ms);
        }

        let ta = self.tool_aggs.entry(v.tool.to_string()).or_default();
        ta.calls += 1;
        if is_err {
            ta.errors += 1;
        } else if is_ok {
            ta.saved_tokens += saved;
        }
        if let Some(ms) = lat_ms {
            ta.latencies_ms.push(ms);
        }

        let ra = self.repo_aggs.entry(repo_key.to_string()).or_default();
        if ra.display.is_empty() {
            ra.display = v.repo_display.clone();
        }
        ra.record(&v, is_err, is_ok, saved);

        let aa = self.agent_aggs.entry(v.agent_name.to_string()).or_default();
        if aa.display.is_empty() {
            aa.display = v.agent_name.to_string();
        }
        aa.record(&v, is_err, is_ok, saved);
    }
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
    fn record(&mut self, v: &EntryView<'_>, is_err: bool, is_ok: bool, saved: usize) {
        self.calls += 1;
        if is_err {
            self.errors += 1;
        } else if is_ok {
            self.saved_tokens += saved;
        }
        if v.is_search {
            self.search_calls += 1;
            if v.shown > 0 {
                self.search_hits += 1;
            }
        }
        if v.is_mem_read {
            self.memory_reads += 1;
            if v.shown > 0 {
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

fn summary_data(mut state: SummaryState, entries: &[Value]) -> SummaryData {
    let total_calls = state.recorded;
    let (p50_ms, p95_ms, avg_ms) = crate::journal::percentiles_ms(&mut state.latencies_ms);
    let saved_dollars = state.saved_tokens as f64 * crate::journal::PRICE_PER_TOKEN;
    let session_count = state.sessions.len();
    let memory_session_count = state.memory_sessions.len();

    let tool_aggs = state
        .tool_aggs
        .into_iter()
        .map(|(k, mut a)| {
            let (p50, p95, _) = crate::journal::percentiles_ms(&mut a.latencies_ms);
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
                        search_calls: r.search_calls,
                        search_hit_rate_pct: hit_rate(r.search_hits, r.search_calls),
                        memory_reads: r.memory_reads,
                        memory_read_hit_rate_pct: hit_rate(r.memory_read_hits, r.memory_reads),
                    },
                )
            })
            .collect()
    };

    SummaryData {
        total_calls,
        error_count: state.errors,
        reliability_pct: rel_pct(state.errors, total_calls),
        p50_ms,
        p95_ms,
        avg_ms,
        saved_tokens: state.saved_tokens,
        saved_dollars,
        cache_weighted_dollars_low: saved_dollars * crate::journal::CACHE_READ_LOW,
        cache_weighted_dollars_high: saved_dollars * crate::journal::CACHE_READ_HIGH,
        graph_calls: state.graph_calls,
        graph_errors: state.graph_errors,
        graph_reliability_pct: rel_pct(state.graph_errors, state.graph_calls),
        session_count,
        memory_session_count,
        session_recall_pct: if session_count > 0 {
            100.0 * memory_session_count as f64 / session_count as f64
        } else {
            0.0
        },
        tool_aggs,
        repo_aggs: format_aggs(state.repo_aggs),
        agent_aggs: format_aggs(state.agent_aggs),
        recent_graph_queries: recent_graph_window(entries),
    }
}

fn recent_graph_window(entries: &[Value]) -> Vec<RecentQueryRow> {
    let mut rows = Vec::new();
    for e in entries.iter().rev() {
        let Some(v) = EntryView::parse(e) else {
            continue;
        };
        if !v.is_graph {
            continue;
        }
        let repo_main_name = v.repo_main.as_deref().map(main_display);
        rows.push(RecentQueryRow {
            tool: v.tool.to_string(),
            repo: v.repo_key.to_string(),
            repo_name: v.repo_name.to_string(),
            repo_main: v.repo_main,
            repo_main_name,
            shown: v.shown,
            latency_ms: v.lat_us.map(|us| us / 1000.0),
            exit_code: v.exit_code,
        });
        if rows.len() >= 100 {
            break;
        }
    }
    rows
}

#[cfg(test)]
mod summary_tests {
    use super::*;
    use crate::db::test_support::{remove_tree, temp_root};
    use serde_json::json;

    #[test]
    fn reuse_saved_tokens_and_shown_null_fallback_parity() {
        let dir = temp_root("summary-reuse-parity");
        let repo = dir.to_string_lossy();
        let entries = vec![
            json!({"tool":"reuse","repo":repo,"result_count":3,"shown":3,"exit_code":0}),
            json!({"tool":"reuse","repo":repo,"result_count":2,"shown":2,"exit_code":0}),
            json!({"tool":"reuse","repo":repo,"result_count":0,"shown":0,"exit_code":1}),
            json!({"tool":"callers","repo":repo,"result_count":4,"shown":null,"exit_code":0}),
        ];
        let sum = compute_summary(&entries);
        let expected_reuse = crate::journal::estimated_tokens_saved("reuse", 3, 3, 1)
            + crate::journal::estimated_tokens_saved("reuse", 2, 2, 1);
        let expected_callers = crate::journal::estimated_tokens_saved("callers", 4, 4, 1);
        assert_eq!(sum.tool_aggs["reuse"].saved_tokens, expected_reuse);
        assert_eq!(sum.tool_aggs["callers"].saved_tokens, expected_callers);
        assert_eq!(sum.saved_tokens, expected_reuse + expected_callers);
        remove_tree(&dir);
    }
}
