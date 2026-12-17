//! Usage-log aggregation and human summary rendering for CLI/MCP `eg usage`.

use std::collections::BTreeMap;
use std::path::Path;

use super::aggregate::{aggregate, fold_rollups, ErrorRecord, RepoAgg, ToolAgg};
use super::*;
use crate::repo::UNATTRIBUTED;

/// Summarize `usage.log` (+ `.1`); `quality` adds the empty split and cap count.
pub fn summary(root: &Path, quality: bool) -> crate::error::Result<Vec<String>> {
    crate::db::reject_unsafe_journal(root)?;
    let entries = read_usage_log(&usage_log_path(root)).unwrap_or_default();
    let rollups = super::rollup::read_rollups(&usage_rollup_path(root));
    if entries.is_empty() && rollups.is_empty() {
        return Err(crate::error::EgError::NoResults(
            "no journal entries — usage.log is empty or absent".to_string(),
        ));
    }
    let (mut aggs, _, _) = aggregate(&entries, false);
    fold_rollups(&rollups, &mut aggs, None, false);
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
    let entries = read_usage_log(&path).unwrap_or_default();
    let rollup_path = path
        .parent()
        .map(|d| d.join("usage.rollup.jsonl"))
        .unwrap_or_default();
    let rollups = super::rollup::read_rollups(&rollup_path);
    if entries.is_empty() && rollups.is_empty() {
        return Err(crate::error::EgError::NoResults(
            "no journal entries — usage.log is empty or absent".to_string(),
        ));
    }
    let (mut aggs, mut repo_aggs, recent_errors) = aggregate(&entries, true);
    fold_rollups(&rollups, &mut aggs, Some(&mut repo_aggs), true);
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
    let (mut saved_tokens, mut net_saved_tokens, mut reuse_hits, mut resolved_candidates) =
        (0usize, 0usize, 0usize, 0usize);
    let (mut src_bytes, mut out_bytes) = (0u64, 0u64);
    let mut all_lat = Vec::new();
    for (tool, a) in aggs {
        total += a.calls;
        total_errors += a.errors;
        total_misses += a.exit1 + a.exit2;
        total_stale += a.stale;
        saved_tokens += a.saved_tokens;
        net_saved_tokens += a.net_saved_tokens;
        src_bytes += a.src_bytes;
        out_bytes += a.output_bytes;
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
    let ratio_note = if src_bytes > 0 && out_bytes > 0 {
        format!(
            " | compression {:.1}x ({src_bytes} B -> {out_bytes} B)",
            src_bytes as f64 / out_bytes as f64
        )
    } else {
        String::new()
    };

    let mut out = vec![
        format!("  ├─ Speed: p50 = {} | p95 = {}", format_ms(p50), format_ms(p95)),
        format!(
            "  ├─ Reliability: {reliability:.1}% ok ({total_errors} errors{errors_note}, {total_stale} stale reads{misses_note})"
        ),
        format!(
            "  ├─ Estimated Token Savings: ~{} raw context tokens avoided (net ~{}, ~${dollars:.2}){ratio_note}",
            format_number_with_commas(saved_tokens),
            format_number_with_commas(net_saved_tokens),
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
