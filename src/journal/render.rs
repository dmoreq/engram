//! Usage-log aggregation and human summary rendering for CLI/MCP `eg usage`.

use std::collections::BTreeMap;
use std::path::Path;

use super::*;
use crate::error::ExitClass;
use crate::repo::UNATTRIBUTED;

#[derive(Default)]
struct RepoAgg {
    display: String,
    calls: usize,
    errors: usize,
    worktree: bool,
}

struct ErrorRecord {
    ts: Option<i64>,
    tool: String,
    repo_name: Option<String>,
    exit_code: i64,
    agent: Option<String>,
}

#[derive(Default)]
struct ToolAgg {
    calls: usize,
    errors: usize,
    exit1: usize,
    exit2: usize,
    empty: usize,
    empty_ok: usize,
    empty_error: usize,
    outcome_data: usize,
    outcome_empty_ok: usize,
    outcome_empty_target: usize,
    outcome_miss: usize,
    outcome_ambiguous: usize,
    outcome_unknown: usize,
    stale: usize,
    ambiguous: usize,
    capped: usize,
    latencies_ms: Vec<f64>,
    saved_tokens: usize,
    reuse_usage: ReuseJournalCounts,
    reuse_truncated: usize,
    reuse_modes: usize,
    reuse_scan_shown: usize,
    reuse_scan_results: usize,
    reuse_stale: usize,
    reuse_unknown: usize,
    judge_runs: usize,
    judge_reviewed: usize,
    judge_rejected: usize,
    judge_failed: usize,
    resolved_candidates: usize,
}

/// Summarize `usage.log` (+ `.1`); `quality` adds the empty split and cap count.
pub fn summary(root: &Path, quality: bool) -> crate::error::Result<Vec<String>> {
    crate::db::reject_unsafe_journal(root)?;
    let entries = read_usage_log(&usage_log_path(root))?;
    let (aggs, _, _) = aggregate(&entries, false);
    let total: usize = aggs.values().map(|a| a.calls).sum();
    let mut out = vec![format!("eg usage: {total} journaled calls")];
    out.push(resolution_line(&aggs));
    out.extend(kpi_section(&aggs, ""));
    out.extend(render_tool_rows(&aggs, quality));
    Ok(out)
}

/// Summarize machine-wide global journal (`~/.engram/usage.log`).
pub fn global_summary(quality: bool) -> crate::error::Result<Vec<String>> {
    let path = crate::db::global_usage_log_path()?;
    let entries = read_usage_log(&path)?;
    let (aggs, repo_aggs, recent_errors) = aggregate(&entries, true);
    let total: usize = aggs.values().map(|a| a.calls).sum();
    let repo_count = repo_aggs.len();
    let mut out = vec![format!(
        "eg global usage: {total} journaled calls across {repo_count} repositories"
    )];
    out.push(resolution_line(&aggs));
    out.extend(kpi_section(&aggs, " across all repos"));
    if repo_count > 0 {
        out.extend(active_repos_section(&repo_aggs));
    }
    out.push("  ├─ Tool Breakdown:".to_string());
    out.extend(render_tool_rows(&aggs, quality));
    out.extend(recent_errors_section(&recent_errors));
    Ok(out)
}

pub(crate) fn reliability_pct(calls: usize, errors: usize) -> f64 {
    if calls > 0 {
        100.0 * (calls.saturating_sub(errors) as f64) / (calls as f64)
    } else {
        100.0
    }
}

fn fold_tool(entry: &UsageEntry, agg: &mut ToolAgg) {
    agg.calls += 1;
    let result_count = entry.result_count.max(0) as usize;
    let shown = entry.shown.unwrap_or(entry.result_count).max(0) as usize;
    match ExitClass::of(entry.exit_code) {
        ExitClass::Ok => {
            agg.saved_tokens += estimated_tokens_saved(&entry.tool, shown, result_count, 1);
        }
        ExitClass::Error => agg.errors += 1,
        ExitClass::Empty => agg.exit1 += 1,
        ExitClass::Ambiguous => agg.exit2 += 1,
    }
    if entry.result_count == 0 {
        agg.empty += 1;
        if entry.exit_code == 0 {
            agg.empty_ok += 1;
        } else {
            agg.empty_error += 1;
        }
    }
    match entry.outcome.as_str() {
        "data" => agg.outcome_data += 1,
        "empty_ok" => agg.outcome_empty_ok += 1,
        "empty_target" => agg.outcome_empty_target += 1,
        "miss" => agg.outcome_miss += 1,
        "ambiguous" => agg.outcome_ambiguous += 1,
        _ => agg.outcome_unknown += 1,
    }
    let capped = if entry.tool == "reuse" {
        entry.reuse.is_some_and(|r| r.capped > 0)
    } else {
        entry.total > shown as i64
    };
    if capped {
        agg.capped += 1;
    }
    if entry.stale {
        agg.stale += 1;
    }
    agg.ambiguous += entry.ambiguous.max(0) as usize;
    if let Some(us) = entry.latency_us.filter(|&us| us >= 0.0) {
        agg.latencies_ms.push(us / 1000.0);
    }
    agg.resolved_candidates += entry.resolved_candidates;
    if entry.tool == "reuse" {
        agg.reuse_modes += 1;
        if entry.truncated {
            agg.reuse_truncated += 1;
        }
        if let Some(r) = entry.reuse {
            agg.reuse_usage.provisional += r.provisional;
            agg.reuse_usage.low += r.low;
            agg.reuse_usage.medium += r.medium;
            agg.reuse_usage.high += r.high;
            agg.reuse_usage.suppressed += r.suppressed;
            agg.reuse_usage.guarded_out += r.guarded_out;
            agg.reuse_usage.below_threshold += r.below_threshold;
            agg.reuse_usage.omitted += r.omitted;
            agg.reuse_usage.capped += r.capped;
        }
        if let Some(j) = entry
            .judge
            .filter(|j| j.reviewed + j.rejected + j.failed > 0)
        {
            agg.judge_runs += 1;
            agg.judge_reviewed += j.reviewed;
            agg.judge_rejected += j.rejected;
            agg.judge_failed += j.failed;
        }
        if entry.exit_code == 0 && entry.mode.as_deref().is_none_or(|mode| mode == "scan") {
            agg.reuse_scan_shown += shown;
            agg.reuse_scan_results += result_count;
            let f_state = entry.freshness.as_ref().and_then(|f| f.state.as_deref());
            if f_state == Some("stale") {
                agg.reuse_stale += 1;
            } else if f_state == Some("unknown") {
                agg.reuse_unknown += entry
                    .freshness
                    .as_ref()
                    .map_or(1, |f| f.unknown_count.max(1));
            }
        }
    }
}

fn aggregate(
    entries: &[UsageEntry],
    global: bool,
) -> (
    BTreeMap<String, ToolAgg>,
    BTreeMap<String, RepoAgg>,
    Vec<ErrorRecord>,
) {
    let mut aggs: BTreeMap<String, ToolAgg> = Default::default();
    let mut repo_aggs: BTreeMap<String, RepoAgg> = Default::default();
    let mut errors: Vec<ErrorRecord> = Vec::new();

    for entry in entries {
        let Some(repo) = entry.repo.as_deref() else {
            continue;
        };
        if global && repo_is_ephemeral(repo) {
            continue;
        }
        fold_tool(entry, aggs.entry(entry.tool.clone()).or_default());
        if !global {
            continue;
        }
        let (repo_key, folded) = crate::repo::canonical_repo_bucket(repo, entry.worktree);
        let display = if folded {
            Path::new(&repo_key)
                .file_name()
                .map_or_else(|| repo_key.clone(), |n| n.to_string_lossy().into_owned())
        } else {
            entry
                .repo_name
                .clone()
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| UNATTRIBUTED.to_string())
        };
        let r_agg = repo_aggs.entry(repo_key).or_default();
        if r_agg.display.is_empty() {
            r_agg.display = display.clone();
        }
        r_agg.calls += 1;
        if ExitClass::of(entry.exit_code) == ExitClass::Error {
            r_agg.errors += 1;
            errors.push(ErrorRecord {
                ts: entry.ts.map(|v| v as i64),
                tool: entry.tool.clone(),
                repo_name: Some(display),
                exit_code: entry.exit_code,
                agent: entry.agent.clone(),
            });
        }
        if entry.worktree && !folded {
            r_agg.worktree = true;
        }
    }
    errors.reverse();
    (aggs, repo_aggs, errors)
}

fn resolution_line(aggs: &BTreeMap<String, ToolAgg>) -> String {
    let (mut engine_errors, mut exit1, mut exit2, mut total) = (0usize, 0usize, 0usize, 0usize);
    for agg in aggs.values() {
        engine_errors += agg.errors;
        exit1 += agg.exit1;
        exit2 += agg.exit2;
        total += agg.calls;
    }
    let returned_data = total.saturating_sub(engine_errors + exit1 + exit2);
    let pct = |part: usize| {
        if total > 0 {
            100.0 * part as f64 / total as f64
        } else {
            0.0
        }
    };
    format!(
        "eg usage: engine health {:.1}% clean ({} crashes/corrupt) · query resolution {:.1}% ({} returned data, {} empty/miss, {} ambiguous)",
        100.0 - pct(engine_errors),
        engine_errors,
        pct(returned_data),
        returned_data,
        exit1,
        exit2,
    )
}

fn kpi_section(aggs: &BTreeMap<String, ToolAgg>, errors_note: &str) -> Vec<String> {
    let (mut total, mut total_errors, mut total_misses, mut total_stale) = (0, 0, 0, 0);
    let (mut saved_tokens, mut reuse_hits, mut resolved_candidates) = (0usize, 0usize, 0usize);
    let mut all_lat = Vec::new();
    for (tool, a) in aggs {
        total += a.calls;
        total_errors += a.errors;
        total_misses += a.exit1 + a.exit2;
        total_stale += a.stale;
        saved_tokens += a.saved_tokens;
        resolved_candidates += a.resolved_candidates;
        if tool == "reuse" {
            reuse_hits += a.reuse_scan_results.max(a.reuse_scan_shown);
        }
        all_lat.extend_from_slice(&a.latencies_ms);
    }
    let (p50, p95, _) = percentiles_ms(&mut all_lat);
    let reliability = reliability_pct(total, total_errors);
    let misses_note = if total_misses > 0 {
        format!(", {total_misses} query misses")
    } else {
        String::new()
    };
    let dollars = (saved_tokens as f64) * PRICE_PER_TOKEN;
    let cache_low = (saved_tokens as f64 * CACHE_READ_LOW).round() as usize;
    let cache_high = (saved_tokens as f64 * CACHE_READ_HIGH).round() as usize;
    let basis = savings_basis(aggs);

    let mut out = vec![
        format!("  ├─ Speed: p50 = {} | p95 = {}", format_ms(p50), format_ms(p95)),
        format!(
            "  ├─ Reliability: {reliability:.1}% ok ({total_errors} errors{errors_note}, {total_stale} stale reads{misses_note})"
        ),
        format!(
            "  ├─ Estimated Token Savings: ~{} raw context tokens avoided (~${dollars:.2})",
            format_number_with_commas(saved_tokens)
        ),
        format!(
            "  ├─ Cache-Weighted Equivalent (0.05x-0.10x): ~{}-{} tokens (~${:.2}-${:.2})",
            format_number_with_commas(cache_low),
            format_number_with_commas(cache_high),
            dollars * CACHE_READ_LOW,
            dollars * CACHE_READ_HIGH,
        ),
    ];
    if !basis.is_empty() {
        out.push(format!("  ├─ Savings basis: {basis}"));
    }
    let resolved_note = if resolved_candidates > 0 {
        format!(", {resolved_candidates} resolved")
    } else {
        String::new()
    };
    out.push(format!(
        "  ├─ Anti-Reinvention: {reuse_hits} duplicate candidates surfaced{resolved_note}"
    ));
    out
}

fn savings_basis(aggs: &BTreeMap<String, ToolAgg>) -> String {
    let mut parts = Vec::new();
    for (label, tools) in [
        (
            "graph",
            &["context", "callers", "callees", "impact", "imports"][..],
        ),
        ("search", &["search"]),
        ("reuse", &["reuse"]),
        ("symbols", &["symbols"]),
        ("memory", &["mem_query", "mem_get"]),
        ("build", &["build"]),
    ] {
        let sum: usize = tools
            .iter()
            .map(|t| aggs.get(*t).map_or(0, |a| a.saved_tokens))
            .sum();
        if sum > 0 {
            parts.push(format!("{label} ~{}", format_number_with_commas(sum)));
        }
    }
    parts.join(" · ")
}

fn render_tool_rows(aggs: &BTreeMap<String, ToolAgg>, quality: bool) -> Vec<String> {
    let mut rows: Vec<(&String, &ToolAgg)> = aggs.iter().collect();
    rows.sort_by(|a, b| b.1.calls.cmp(&a.1.calls).then(a.0.cmp(b.0)));
    rows.into_iter()
        .map(|(tool, agg)| tool_row(tool, agg, quality))
        .collect()
}

fn tool_row(tool: &str, agg: &ToolAgg, quality: bool) -> String {
    let mut lat = agg.latencies_ms.clone();
    let (p50, p95, _) = percentiles_ms(&mut lat);
    let (p50, p95) = (format_ms(p50), format_ms(p95));
    if !quality {
        return format!(
            "  {tool}: {} calls, errors={} empty={} stale={} ambiguous={} p50={p50} p95={p95}",
            agg.calls, agg.errors, agg.empty, agg.stale, agg.ambiguous,
        );
    }
    let mut row = format!(
        "  {tool}: {} calls, errors={} empty_ok={} ({}) empty_error={} empty_target={} miss={} ambiguous={} unknown={} stale={} capped={} p50={p50} p95={p95}",
        agg.calls,
        agg.errors,
        agg.outcome_empty_ok,
        percent(agg.outcome_empty_ok, agg.calls),
        agg.empty_error,
        agg.outcome_empty_target,
        agg.outcome_miss,
        agg.outcome_ambiguous,
        agg.outcome_unknown,
        agg.stale,
        agg.capped,
    );
    if agg.reuse_modes > 0 {
        let r = &agg.reuse_usage;
        row.push_str(&format!(
            " reuse_modes={} truncated={} provisional={} low={} medium={} high={} suppressed={} guarded={} below={} omitted={}",
            agg.reuse_modes, agg.reuse_truncated, r.provisional, r.low, r.medium, r.high,
            r.suppressed, r.guarded_out, r.below_threshold, r.omitted,
        ));
        if agg.reuse_stale > 0 || agg.reuse_unknown > 0 {
            row.push_str(&format!(
                " stale={} unknown={}",
                agg.reuse_stale, agg.reuse_unknown
            ));
        }
    }
    if tool == "reuse" && agg.judge_runs > 0 {
        row.push_str(&format!(
            " judge_reviewed={} judge_rejected={} judge_failed={}",
            agg.judge_reviewed, agg.judge_rejected, agg.judge_failed
        ));
    }
    row
}

fn active_repos_section(repo_aggs: &BTreeMap<String, RepoAgg>) -> Vec<String> {
    let mut out = vec!["  ├─ Active Repositories:".to_string()];
    let mut repos: Vec<(&String, &RepoAgg)> = repo_aggs.iter().collect();
    repos.sort_by(|a, b| b.1.calls.cmp(&a.1.calls).then(a.0.cmp(b.0)));
    for (_, r) in repos {
        let rel = reliability_pct(r.calls, r.errors);
        let wt_tag = if r.worktree { " [worktree]" } else { "" };
        out.push(format!(
            "  │   ├─ {}{wt_tag}: {} calls ({rel:.1}% ok, {} errors)",
            r.display, r.calls, r.errors
        ));
    }
    out
}

fn recent_errors_section(recent_errors: &[ErrorRecord]) -> Vec<String> {
    if recent_errors.is_empty() {
        return vec!["  └─ Recent Errors: None (100% clean)".to_string()];
    }
    let now = crate::db::unix_now();
    let mut out = vec!["  └─ Recent Errors (latest first):".to_string()];
    for err in recent_errors.iter().take(5) {
        let repo_label = err.repo_name.as_deref().unwrap_or(UNATTRIBUTED);
        let agent_label = err.agent.as_deref().unwrap_or("user");
        let age_str = err
            .ts
            .map(|t| format_age_secs(now.saturating_sub(t)))
            .unwrap_or_else(|| "-".to_string());
        out.push(format!(
            "      • [{age_str}] {} in {repo_label} [{agent_label}] -> exit {}",
            err.tool, err.exit_code
        ));
    }
    out
}

fn format_age_secs(diff: i64) -> String {
    if diff < 60 {
        format!("{diff}s ago")
    } else if diff < 3600 {
        format!("{}m ago", diff / 60)
    } else if diff < 86400 {
        format!("{}h ago", diff / 3600)
    } else {
        format!("{}d ago", diff / 86400)
    }
}
