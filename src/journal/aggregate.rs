//! Usage log & rollup aggregation structs for `eg usage`.

use std::collections::BTreeMap;
use std::path::Path;

use super::*;
use crate::error::ExitClass;
use crate::repo::UNATTRIBUTED;

#[derive(Default)]
pub(super) struct RepoAgg {
    pub(super) display: String,
    pub(super) calls: usize,
    pub(super) errors: usize,
    pub(super) worktree: bool,
}

pub(super) struct ErrorRecord {
    pub(super) ts: Option<i64>,
    pub(super) tool: String,
    pub(super) repo_name: Option<String>,
    pub(super) exit_code: i64,
    pub(super) agent: Option<String>,
}

#[derive(Default)]
pub(super) struct ToolAgg {
    pub(super) calls: usize,
    pub(super) errors: usize,
    pub(super) exit1: usize,
    pub(super) exit2: usize,
    pub(super) empty: usize,
    pub(super) empty_ok: usize,
    pub(super) empty_error: usize,
    pub(super) outcome_data: usize,
    pub(super) outcome_empty_ok: usize,
    pub(super) outcome_empty_target: usize,
    pub(super) outcome_miss: usize,
    pub(super) outcome_ambiguous: usize,
    pub(super) outcome_unknown: usize,
    pub(super) stale: usize,
    pub(super) ambiguous: usize,
    pub(super) capped: usize,
    pub(super) latencies_ms: Vec<f64>,
    pub(super) saved_tokens: usize,
    pub(super) net_saved_tokens: usize,
    pub(super) src_bytes: u64,
    pub(super) output_bytes: u64,
    pub(super) reuse_usage: ReuseJournalCounts,
    pub(super) reuse_truncated: usize,
    pub(super) reuse_modes: usize,
    pub(super) reuse_scan_shown: usize,
    pub(super) reuse_scan_results: usize,
    pub(super) reuse_stale: usize,
    pub(super) reuse_unknown: usize,
    pub(super) judge_runs: usize,
    pub(super) judge_reviewed: usize,
    pub(super) judge_rejected: usize,
    pub(super) judge_failed: usize,
    pub(super) resolved_candidates: usize,
}

fn fold_tool(entry: &UsageEntry, agg: &mut ToolAgg) {
    agg.calls += 1;
    let result_count = entry.result_count.max(0) as usize;
    let shown = entry.shown.unwrap_or(entry.result_count).max(0) as usize;
    match ExitClass::of(entry.exit_code) {
        ExitClass::Ok => {
            agg.saved_tokens += estimated_tokens_saved(&entry.tool, shown, result_count, 1);
            let noop = entry.tool == "build" && entry.mode.as_deref() == Some("noop");
            agg.net_saved_tokens +=
                entry
                    .net_saved_tokens
                    .map(|v| v as usize)
                    .unwrap_or_else(|| {
                        net_tokens_saved(
                            &entry.tool,
                            shown,
                            result_count,
                            entry.output_bytes.unwrap_or(0),
                            entry.dup,
                            noop,
                        )
                    });
        }
        ExitClass::Error => agg.errors += 1,
        ExitClass::Empty => agg.exit1 += 1,
        ExitClass::Ambiguous => agg.exit2 += 1,
    }
    agg.src_bytes += entry.src_bytes;
    agg.output_bytes += entry.output_bytes.unwrap_or(0) as u64;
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

pub(super) fn aggregate(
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

pub(super) fn fold_rollups(
    rollups: &[super::rollup::RollupBucket],
    aggs: &mut BTreeMap<String, ToolAgg>,
    mut repo_aggs: Option<&mut BTreeMap<String, RepoAgg>>,
    global: bool,
) {
    for b in rollups {
        if global && repo_is_ephemeral(&b.repo) {
            continue;
        }
        let a = aggs.entry(b.tool.clone()).or_default();
        a.calls += b.calls as usize;
        a.errors += b.err as usize;
        a.exit1 += b.miss as usize;
        a.stale += b.stale as usize;
        a.saved_tokens += b.saved_tok as usize;
        a.net_saved_tokens += b.net_saved_tok as usize;
        a.src_bytes += b.src_bytes;
        a.output_bytes += b.out_bytes;
        a.judge_reviewed += b.judge_rev as usize;
        a.judge_rejected += b.judge_rej as usize;
        a.judge_failed += b.judge_fail as usize;
        if let Some(ref mut repos) = repo_aggs {
            let (repo_key, _) = crate::repo::canonical_repo_bucket(&b.repo, false);
            let r_agg = repos.entry(repo_key.clone()).or_default();
            if r_agg.display.is_empty() {
                r_agg.display = Path::new(&repo_key)
                    .file_name()
                    .map_or_else(|| repo_key.clone(), |n| n.to_string_lossy().into_owned());
            }
            r_agg.calls += b.calls as usize;
            r_agg.errors += b.err as usize;
        }
    }
}
