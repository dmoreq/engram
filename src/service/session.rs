//! `eg session`: session-scoped telemetry export for host sidebars.
//!
//! Reuses the dashboard analytics engine so every number matches `eg usage`
//! and `eg dashboard`; this module only slices the journal and renders.

mod render;
use render::{previous_json, text_summary};

use std::path::Path;

use serde_json::{json, Value};

use crate::dashboard::data::analytics::compute_analytics;
use crate::dashboard::data::types::{AnalyticsFilter, AnalyticsView, TimeWindow, ToolAggRow};
use crate::error::{EgError, Result};
use crate::journal::UsageEntry;

use super::ArmOut;

mod engine;
mod recent;
use recent::recent_calls;

/// Stable schema tag. Fields are only ever added within one version.
const SCHEMA: &str = "engram.session/2";
/// Timeline resolution: enough bars for a narrow pane, few enough to read.
const TIMELINE_BUCKETS: usize = 24;

pub(super) struct SessionParams<'a> {
    pub json: bool,
    pub since: Option<i64>,
    pub session: Option<&'a str>,
    pub agent: Option<&'a str>,
    pub compare: bool,
    pub window: Option<&'a str>,
    pub engine_only: bool,
    pub engine_deep: bool,
}

pub(super) fn run_session(root_arg: Option<&Path>, p: &SessionParams) -> Result<ArmOut> {
    let root =
        crate::walk::discover_root(root_arg).map_err(|e| EgError::NoResults(e.to_string()))?;
    crate::db::reject_unsafe_journal(&root)?;
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs()) as f64;
    if p.engine_deep {
        let deep = engine::engine_deep_snapshot(&root);
        let doc = json!({
            "schema": SCHEMA,
            "engram_version": env!("CARGO_PKG_VERSION"),
            "generated_at": now as u64,
            "arch": deep["arch"],
            "reuse": deep["reuse"],
        });
        let stdout = if p.json {
            format!("{doc}\n")
        } else {
            "eg session: engine deep snapshot\n".to_string()
        };
        return Ok(ArmOut::plain(stdout, String::new()));
    }
    let (engine, index) = engine::engine_snapshot_with_health(&root);
    if p.engine_only {
        let doc = json!({
            "schema": SCHEMA,
            "engram_version": env!("CARGO_PKG_VERSION"),
            "generated_at": now as u64,
            "engine": engine,
        });
        let stdout = if p.json {
            format!("{doc}\n")
        } else {
            "eg session: engine snapshot\n".to_string()
        };
        return Ok(ArmOut::plain(stdout, String::new()));
    }
    // A missing journal is an empty session, not an error: a sidebar must
    // render a valid zero state before the first engram call.
    let entries =
        crate::journal::read_usage_log(&crate::journal::usage_log_path(&root)).unwrap_or_default();
    let agent = p.agent.and_then(crate::journal::canonical_agent);
    let filter = AnalyticsFilter {
        window: TimeWindow::All,
        repo: Some(root.to_string_lossy().into_owned()),
        agent: agent.clone(),
        ..Default::default()
    };
    let base = scope_entries(&entries, None, p.session);
    let lo = window_lo(p.since, p.window, now);
    let view = analyze(&base, lo, f64::MAX, &filter);
    let start = timeline_start(&base, lo, now);
    let timeline = timeline(&base, start, now, &filter);
    // A previous window of equal length exists only for an explicit start.
    let previous = p
        .since
        .filter(|_| p.compare)
        .map(|s| analyze(&base, s as f64 - (now - s as f64), s as f64, &filter));
    let doc = render_json(&Render {
        diagnostics: diagnostics(&base, &entries_global(), &root, lo, now, agent.as_deref()),
        index,
        engine,
        measured: measured_summary(&base, lo, &filter),
        totals: window_totals(&base, lo, &filter),
        view: &view,
        previous: previous.as_ref(),
        timeline,
        recent: recent_calls(&base, lo, &filter),
        root: &root,
        now,
        p,
        agent: agent.as_deref(),
    });
    let stdout = if p.json {
        format!("{doc}\n")
    } else {
        text_summary(&doc)
    };
    Ok(ArmOut::plain(stdout, String::new()))
}

fn window_lo(since: Option<i64>, window: Option<&str>, now: f64) -> f64 {
    if let Some(s) = since {
        return s as f64;
    }
    match window {
        Some("1h") => (now - 3600.0).max(0.0),
        Some("24h") => (now - 86_400.0).max(0.0),
        Some("7d") => (now - 7.0 * 86_400.0).max(0.0),
        Some("30d") => (now - 30.0 * 86_400.0).max(0.0),
        _ => 0.0,
    }
}

fn analyze(entries: &[UsageEntry], lo: f64, hi: f64, filter: &AnalyticsFilter) -> AnalyticsView {
    let slice: Vec<UsageEntry> = entries
        .iter()
        .filter(|e| e.ts.is_some_and(|t| t >= lo && t < hi))
        .cloned()
        .collect();
    compute_analytics(&slice, filter, 0.0)
}

/// First timestamp shown on the timeline: the requested start, else the
/// earliest journaled call, else now (an empty axis).
fn timeline_start(entries: &[UsageEntry], lo: f64, now: f64) -> f64 {
    if lo > 0.0 {
        return lo;
    }
    entries
        .iter()
        .filter_map(|e| e.ts)
        .fold(now, f64::min)
        .min(now)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum SessionPillar {
    Graph,
    Reuse,
    Memory,
}

fn session_pillar(tool: &str) -> Option<SessionPillar> {
    match tool {
        "arch" | "callers" | "callees" | "context" | "impact" | "imports" | "symbols" => {
            Some(SessionPillar::Graph)
        }
        "search" | "reuse" => Some(SessionPillar::Reuse),
        t if t.starts_with("mem_") => Some(SessionPillar::Memory),
        _ => None,
    }
}

fn timeline(entries: &[UsageEntry], start: f64, now: f64, filter: &AnalyticsFilter) -> Vec<Value> {
    let step = ((now - start) / TIMELINE_BUCKETS as f64).max(1.0);
    let mut calls = [0usize; TIMELINE_BUCKETS];
    let mut errors = [0usize; TIMELINE_BUCKETS];
    let mut saved = [0usize; TIMELINE_BUCKETS];
    let mut graph = [0usize; TIMELINE_BUCKETS];
    let mut reuse = [0usize; TIMELINE_BUCKETS];
    let mut memory = [0usize; TIMELINE_BUCKETS];
    for e in entries {
        let Some(ts) = e.ts else { continue };
        if ts < start || !crate::dashboard::data::analytics::entry_matches_filter(e, filter) {
            continue;
        }
        let idx = (((ts - start) / step).floor() as isize).clamp(0, (TIMELINE_BUCKETS - 1) as isize)
            as usize;
        calls[idx] += 1;
        match session_pillar(&e.tool) {
            Some(SessionPillar::Graph) => graph[idx] += 1,
            Some(SessionPillar::Reuse) => reuse[idx] += 1,
            Some(SessionPillar::Memory) => memory[idx] += 1,
            None => {}
        }
        let cls = crate::error::ExitClass::of(e.exit_code);
        let noop_build = e.tool == "build" && e.mode.as_deref() == Some("noop");
        if cls == crate::error::ExitClass::Error {
            errors[idx] += 1;
        } else if cls == crate::error::ExitClass::Ok && !e.dup && !noop_build {
            let result_count = e.result_count.max(0) as usize;
            let shown = e.shown.unwrap_or(e.result_count).max(0) as usize;
            saved[idx] += crate::journal::estimated_tokens_saved(&e.tool, shown, result_count, 1);
        }
    }
    (0..TIMELINE_BUCKETS)
        .map(|i| {
            let lo = (start + step * i as f64).min(now);
            json!({
                "t": lo as i64,
                "calls": calls[i],
                "errors": errors[i],
                "saved_tokens": saved[i],
                "graph": graph[i],
                "reuse": reuse[i],
                "memory": memory[i],
            })
        })
        .collect()
}

fn scope_entries(
    entries: &[UsageEntry],
    since: Option<i64>,
    session: Option<&str>,
) -> Vec<UsageEntry> {
    entries
        .iter()
        .filter(|e| since.is_none_or(|s| e.ts.is_some_and(|ts| ts >= s as f64)))
        .filter(|e| session.is_none_or(|s| e.session.as_deref() == Some(s)))
        .cloned()
        .map(|mut e| {
            // Journal lines written under an older alias table keep their
            // original spelling; compare on the canonical slug.
            e.agent = e.agent.as_deref().and_then(crate::journal::canonical_agent);
            e
        })
        .collect()
}

/// The machine-wide journal, empty when absent: it only feeds diagnostics.
fn entries_global() -> Vec<UsageEntry> {
    crate::db::global_usage_log_path()
        .ok()
        .and_then(|path| crate::journal::read_usage_log(&path).ok())
        .unwrap_or_default()
}

/// Why a pane might look empty or wrong:
/// - `elsewhere`: calls by the same agent since the window start that were
///   journaled under another repository (a shared MCP server routed them
///   there);
/// - `outdated_servers`: calls in this scope written by an older `eg`
///   (a long-lived MCP server that predates an upgrade).
fn diagnostics(
    local: &[UsageEntry],
    global: &[UsageEntry],
    root: &Path,
    lo: f64,
    now: f64,
    agent: Option<&str>,
) -> Value {
    let here = root.to_string_lossy();
    let in_window = |e: &&UsageEntry| e.ts.is_some_and(|t| t >= lo);
    let agent_ok = |e: &&UsageEntry| {
        agent.is_none_or(|a| {
            let theirs = e.agent.as_deref().and_then(crate::journal::canonical_agent);
            theirs.as_deref().unwrap_or("user") == a
        })
    };
    let mut per_repo: std::collections::BTreeMap<String, usize> = Default::default();
    for e in global.iter().filter(in_window).filter(agent_ok) {
        let Some(repo) = e.repo.as_deref() else {
            continue;
        };
        let (bucket, _) = crate::repo::canonical_repo_bucket(repo, e.worktree);
        if bucket == here || repo == here || crate::journal::repo_is_ephemeral(repo) {
            continue;
        }
        let name = e.repo_name.clone().unwrap_or_else(|| {
            Path::new(&bucket)
                .file_name()
                .map_or(bucket.clone(), |n| n.to_string_lossy().into_owned())
        });
        *per_repo.entry(name).or_default() += 1;
    }
    let calls: usize = per_repo.values().sum();
    let mut repos: Vec<(String, usize)> = per_repo.into_iter().collect();
    repos.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    let top: Vec<Value> = repos
        .iter()
        .take(3)
        .map(|(name, n)| json!({"name": name, "calls": n}))
        .collect();
    let version = env!("CARGO_PKG_VERSION");
    // Only long-lived MCP servers go stale across upgrades; when --since is
    // omitted, bound the check to the last 24h so pre-upgrade history does not
    // look like an active outdated server.
    let mcp_lo = if lo > 0.0 {
        lo
    } else {
        (now - 86_400.0).max(0.0)
    };
    let outdated = local
        .iter()
        .filter(|e| e.ts.is_some_and(|t| t >= mcp_lo))
        .filter(agent_ok)
        .filter(|e| e.surface.as_deref() == Some("mcp"))
        .filter(|e| e.repo.as_deref() == Some(&*here))
        .filter(|e| e.engram_version.as_deref().is_some_and(|v| v != version))
        .count();
    json!({"elsewhere": {"calls": calls, "repos": top}, "outdated_servers": outdated})
}

fn tool_row(name: &str, a: &ToolAggRow) -> Value {
    json!({
        "tool": name,
        "calls": a.calls,
        "errors": a.errors,
        "misses": a.misses,
        "stale": a.stale,
        "miss_rate_pct": a.miss_rate_pct,
        "p50_ms": a.p50,
        "p95_ms": a.p95,
        "saved_tokens": a.saved_tokens,
        "items": a.items,
    })
}

fn is_diagnostic_tool(tool: &str) -> bool {
    matches!(
        tool,
        "session" | "usage" | "stats" | "doctor" | "dashboard" | "other" | "build"
    )
}

fn measured_group(entries: &[&UsageEntry], pred: impl Fn(&str) -> bool) -> Value {
    let mut calls = 0usize;
    let mut sum_bytes = 0usize;
    let mut sized = 0usize;
    for e in entries {
        if !pred(&e.tool) {
            continue;
        }
        calls += 1;
        if let Some(b) = e.output_bytes {
            sum_bytes += b;
            sized += 1;
        }
    }
    let avg_bytes = (sized > 0).then(|| sum_bytes / sized);
    json!({"calls": calls, "sized_calls": sized, "avg_bytes": avg_bytes})
}

/// Measured output sizes and p50 latency for non-diagnostic `eg` calls.
fn measured_summary(entries: &[UsageEntry], lo: f64, filter: &AnalyticsFilter) -> Value {
    let rows: Vec<&UsageEntry> = entries
        .iter()
        .filter(|e| {
            e.ts.is_some_and(|t| t >= lo)
                && crate::dashboard::data::analytics::entry_matches_filter(e, filter)
                && !is_diagnostic_tool(&e.tool)
        })
        .collect();
    let calls = rows.len();
    let mut sum_bytes = 0usize;
    let mut sized_calls = 0usize;
    let mut lats: Vec<f64> = Vec::new();
    for e in &rows {
        if let Some(b) = e.output_bytes {
            sum_bytes += b;
            sized_calls += 1;
        }
        if let Some(us) = e.latency_us {
            lats.push(us / 1000.0);
        }
    }
    let avg_bytes = (sized_calls > 0).then(|| sum_bytes / sized_calls);
    let (p50_ms, _, _) = crate::journal::percentiles_ms(&mut lats);
    json!({
        "calls": calls, "sized_calls": sized_calls, "avg_bytes": avg_bytes, "p50_ms": p50_ms,
        "graph": measured_group(&rows, |t| session_pillar(t) == Some(SessionPillar::Graph)),
        "search": measured_group(&rows, |t| session_pillar(t) == Some(SessionPillar::Reuse)),
        "memory": measured_group(&rows, |t| session_pillar(t) == Some(SessionPillar::Memory)),
    })
}

struct WindowTotals {
    net_saved_tokens: u64,
    src_bytes: u64,
    out_bytes: u64,
}

fn window_totals(entries: &[UsageEntry], lo: f64, filter: &AnalyticsFilter) -> WindowTotals {
    let mut t = WindowTotals {
        net_saved_tokens: 0,
        src_bytes: 0,
        out_bytes: 0,
    };
    for e in entries {
        if !e.ts.is_some_and(|ts| ts >= lo)
            || !crate::dashboard::data::analytics::entry_matches_filter(e, filter)
            || is_diagnostic_tool(&e.tool)
        {
            continue;
        }
        if crate::error::ExitClass::of(e.exit_code) == crate::error::ExitClass::Ok {
            let net = e.net_saved_tokens.unwrap_or_else(|| {
                let s = e.shown.unwrap_or(e.result_count).max(0) as usize;
                let c = e.result_count.max(0) as usize;
                let noop = e.tool == "build" && e.mode.as_deref() == Some("noop");
                crate::journal::net_tokens_saved(
                    &e.tool,
                    s,
                    c,
                    e.output_bytes.unwrap_or(0),
                    e.dup,
                    noop,
                ) as u64
            });
            t.net_saved_tokens = t.net_saved_tokens.saturating_add(net);
        }
        t.src_bytes = t.src_bytes.saturating_add(e.src_bytes);
        t.out_bytes = t
            .out_bytes
            .saturating_add(e.output_bytes.unwrap_or(0) as u64);
    }
    t
}

struct Render<'a> {
    diagnostics: Value,
    index: Option<Value>,
    engine: Value,
    measured: Value,
    totals: WindowTotals,
    view: &'a AnalyticsView,
    previous: Option<&'a AnalyticsView>,
    timeline: Vec<Value>,
    recent: Vec<Value>,
    root: &'a Path,
    now: f64,
    p: &'a SessionParams<'a>,
    agent: Option<&'a str>,
}

fn render_json(r: &Render) -> Value {
    let view = r.view;
    let s = &view.summary;
    let tools: Vec<Value> = s.tool_aggs.iter().map(|(n, a)| tool_row(n, a)).collect();
    let pillars: Vec<Value> = view
        .pillars
        .iter()
        .map(|p| json!({"pillar": p.pillar, "calls": p.calls, "saved_tokens": p.saved_tokens, "share_pct": p.share_pct}))
        .collect();
    let f = &view.funnel;
    json!({
        "schema": SCHEMA,
        "engram_version": env!("CARGO_PKG_VERSION"),
        "generated_at": r.now as u64,
        "scope": {"repo": r.root.to_string_lossy(), "agent": r.agent, "session": r.p.session, "since": r.p.since, "window": r.p.window.unwrap_or("session")},
        "calls": s.total_calls,
        "errors": s.error_count,
        "misses": s.miss_count,
        "stale": s.stale_count,
        "reliability_pct": s.reliability_pct,
        "miss_rate_pct": s.miss_rate_pct,
        "stale_rate_pct": s.stale_rate_pct,
        "p50_ms": s.p50_ms,
        "p95_ms": s.p95_ms,
        "saved_tokens": s.saved_tokens,
        "net_saved_tokens": r.totals.net_saved_tokens,
        "src_bytes": r.totals.src_bytes,
        "out_bytes": r.totals.out_bytes,
        "saved_dollars": {"low": s.cache_weighted_dollars_low, "high": s.cache_weighted_dollars_high},
        "previous": previous_json(r.previous),
        "timeline": r.timeline,
        "recent": r.recent,
        "funnel": {"ok": f.ok, "empty_miss": f.empty_miss, "ambiguous": f.usage_ambig, "errors": f.engine_err, "stale": f.stale, "truncated": f.truncated},
        "elsewhere": r.diagnostics["elsewhere"],
        "outdated_servers": r.diagnostics["outdated_servers"],
        "index": r.index,
        "engine": r.engine,
        "measured": r.measured,
        "tools": tools,
        "pillars": pillars,
    })
}

#[cfg(test)]
mod tests;
