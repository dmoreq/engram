//! Diff-aware architectural guardrail (`eg arch --diff [--staged | --base <ref>]`).

use std::collections::{BTreeSet, HashSet};

use crate::error::{EgError, Result};
use crate::query::graph_csr::CsrGraph;
use crate::query::impact::diff_parse::{parse_diff_hunks, run_git_diff};
use crate::query::QueryCtx;

use super::{ArchDiffReport, ArchOpts};

pub(super) fn analyze_diff(
    ctx: &QueryCtx<'_>,
    csr: &CsrGraph,
    opts: &ArchOpts,
    full: &super::ArchReport,
) -> Result<ArchDiffReport> {
    let diff_text = run_git_diff(ctx.root, opts.staged, opts.base.as_deref())?;
    let hunks = parse_diff_hunks(&diff_text);
    if hunks.is_empty() {
        return Err(EgError::NoResults("no git diff changes found".to_string()));
    }
    let touched_files: BTreeSet<String> = hunks.into_iter().map(|h| h.rel_path).collect();
    let touched_subsystems: HashSet<String> = touched_files
        .iter()
        .filter_map(|p| {
            csr.path_to_file
                .get(p)
                .map(|&i| csr.files[i].subsystem.clone())
        })
        .collect();

    let touched_cycles = full
        .cycles
        .iter()
        .filter(|c| {
            c.members
                .iter()
                .any(|m| touched_subsystems.contains(m) || touched_files.contains(m))
        })
        .take(opts.limit)
        .cloned()
        .collect();

    let touched_unstable = full
        .unstable
        .iter()
        .filter(|u| {
            touched_files.contains(&u.src)
                || u.dst.as_ref().is_some_and(|d| touched_files.contains(d))
        })
        .take(opts.limit)
        .cloned()
        .collect();

    let mut missing_cochanges = Vec::new();
    let mut seen_missing = HashSet::new();
    for cc in &csr.co_changes {
        let src_p = &csr.files[cc.src_file].path;
        let dst_p = &csr.files[cc.dst_file].path;
        if csr.files[cc.src_file].is_test || csr.files[cc.dst_file].is_test {
            continue;
        }
        if touched_files.contains(src_p)
            && !touched_files.contains(dst_p)
            && seen_missing.insert((src_p.clone(), dst_p.clone()))
        {
            missing_cochanges.push(super::ModularityViolation {
                src_path: src_p.clone(),
                dst_path: dst_p.clone(),
                co_count: cc.co_count,
                prob: cc.prob,
            });
        }
    }
    missing_cochanges.sort_by(|a, b| {
        b.prob
            .total_cmp(&a.prob)
            .then_with(|| b.co_count.cmp(&a.co_count))
            .then_with(|| a.src_path.cmp(&b.src_path))
            .then_with(|| a.dst_path.cmp(&b.dst_path))
    });
    missing_cochanges.truncate(opts.limit);

    let touched_slim = full
        .slim
        .iter()
        .filter(|s| touched_files.contains(&s.file_path))
        .take(opts.limit)
        .cloned()
        .collect();

    Ok(ArchDiffReport {
        touched_files: touched_files.into_iter().collect(),
        touched_cycles,
        touched_unstable,
        missing_cochanges,
        touched_slim,
    })
}
