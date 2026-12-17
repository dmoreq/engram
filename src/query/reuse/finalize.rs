//! Finalize a reuse report: confidence filter, sort/limit, 30 KiB cap,
//! rendering, and journal counters. Analysis owns the pool and freshness;
//! this module owns everything the user sees.

use super::*;

/// Lightweight read-only reuse summary scoped to `paths` for `impact --diff`.
/// Returns formatted hint lines without touching the usage journal.
pub(crate) fn reuse_hints_for_paths(
    ctx: &QueryCtx<'_>,
    paths: &[String],
    limit: usize,
) -> Vec<String> {
    if paths.is_empty() || limit == 0 {
        return Vec::new();
    }
    let Ok(opts) = ReuseOpts::from_run_args(ReuseRunArgs {
        paths: paths.to_vec(),
        all: false,
        limit,
        min_confidence: ReuseConfidence::Low,
        explain: false,
        show_suppressed: false,
        deep: false,
    }) else {
        return Vec::new();
    };
    let Ok(scope) = target::resolve_scope(ctx, &opts.paths) else {
        return Vec::new();
    };
    let mut session = None;
    let Ok(report) = analyze_corpus_with(ctx, &opts, &scope, &mut session) else {
        return Vec::new();
    };
    report
        .pool
        .into_iter()
        .take(limit)
        .map(|c| {
            format!(
                "{}:{}-{} {}",
                sanitize(&c.file),
                c.line,
                c.line_end,
                c.hint_line()
            )
        })
        .collect()
}

pub(super) fn finalize(
    ctx: &QueryCtx<'_>,
    mut report: ReuseReport,
    opts: &ReuseOpts,
) -> Result<crate::query::LineQuery> {
    let freshness_headers = report.freshness.headers();
    crate::journal::set_freshness(crate::journal::ReuseFreshness {
        state: if report.freshness.stale {
            "stale"
        } else {
            "fresh"
        },
        changed_files: report.freshness.changed_files,
        checked_files: report.freshness.checked_files,
        unknown_count: 0,
        unknown_reason: None,
    });
    super::sort_candidates(&mut report.pool);
    let below_threshold = report.counts.below_threshold;
    let limit_omitted = report.pool.len().saturating_sub(opts.limit);
    report.pool.truncate(opts.limit);

    let (emitted, capped) = if report.pool.is_empty() {
        (Vec::new(), 0)
    } else {
        let blocks: Vec<(&ReuseCandidate, String)> = report
            .pool
            .iter()
            .map(|c| (c, c.format_text(opts.explain)))
            .collect();
        cap_blocks(blocks)
    };
    let shown = emitted.len();
    let omitted = if shown == 0 {
        0
    } else {
        limit_omitted + capped
    };
    let count_level = |level: ReuseConfidence| {
        emitted
            .iter()
            .filter(|(c, _)| c.confidence == level)
            .count()
    };
    report.counts = ReuseCounts {
        shown_provisional: count_level(ReuseConfidence::Provisional),
        shown_low: count_level(ReuseConfidence::Low),
        shown_medium: count_level(ReuseConfidence::Medium),
        shown_high: count_level(ReuseConfidence::High),
        suppressed: report.counts.suppressed,
        guarded_out: report.counts.guarded_out,
        below_threshold,
        omitted,
        capped,
        shown,
        total: report.counts.total,
        truncated: omitted > 0 || report.counts.truncated,
    };
    record_journal(&report, &emitted);

    let mut out = build_output_lines(&report, opts, &freshness_headers, &emitted);
    append_reuse_decisions(ctx, &emitted, &mut out);
    if opts.paths.is_empty() && omitted > 0 {
        report.stderr.push_str(
            "eg: tip: scope scans to edited files ('eg reuse <file>') for focused verdicts\n",
        );
    }
    if !opts.deep && emitted.iter().any(|(c, _)| judge::is_judgeable(c)) && judge::is_available() {
        report
            .stderr
            .push_str("eg: tip: rerun with --deep to arbitrate gray-band candidates locally\n");
    }
    let mut query = crate::query::LineQuery::new(out, report.stderr, shown);
    query.truncated = report.counts.truncated;
    Ok(query)
}

fn cap_blocks(blocks: Vec<(&ReuseCandidate, String)>) -> (Vec<(&ReuseCandidate, String)>, usize) {
    const OUTPUT_CAP: usize = 30 * 1024;
    let total_blocks = blocks.len();
    let mut emitted = Vec::new();
    let mut bytes = 0usize;
    let mut capped = 0usize;
    for (index, (candidate, block)) in blocks.into_iter().enumerate() {
        let cost = block.len() + 1;
        if bytes + cost > OUTPUT_CAP {
            capped = total_blocks - index;
            break;
        }
        bytes += cost;
        emitted.push((candidate, block));
    }
    (emitted, capped)
}

fn record_journal(report: &ReuseReport, emitted: &[(&ReuseCandidate, String)]) {
    crate::journal::set_mode("scan");
    crate::journal::set_reuse_counts(crate::journal::ReuseJournalCounts {
        provisional: report.counts.shown_provisional,
        low: report.counts.shown_low,
        medium: report.counts.shown_medium,
        high: report.counts.shown_high,
        suppressed: report.counts.suppressed,
        guarded_out: report.counts.guarded_out,
        below_threshold: report.counts.below_threshold,
        omitted: report.counts.omitted,
        capped: report.counts.capped,
        truncated: report.counts.truncated,
    });
    if !emitted.is_empty() {
        let surfaced: Vec<String> = emitted
            .iter()
            .take(25)
            .map(|(c, _)| format!("{}->{}", sanitize(&c.symbol), sanitize(&c.canonical)))
            .collect();
        crate::journal::set_candidate_ids(&surfaced.join("\n"));
    }
    crate::journal::record_result(
        crate::journal::OutcomeCounts::of(report.counts.shown, report.counts.total),
        report.freshness.stale,
        0,
    );
}

fn format_summary_line(counts: &ReuseCounts, path_matches: Option<usize>) -> String {
    let mut summary = format!(
        "eg: reuse: {} provisional, {} low, {} medium, {} high, {} guarded out, {} below threshold",
        counts.shown_provisional,
        counts.shown_low,
        counts.shown_medium,
        counts.shown_high,
        counts.guarded_out,
        counts.below_threshold
    );
    if counts.omitted > 0 {
        summary.push_str(&format!("; {} omitted", counts.omitted));
    }
    if counts.capped > 0 {
        summary.push_str(&format!("; {} capped", counts.capped));
    }
    if counts.suppressed > 0 {
        summary.push_str(&format!("; {} suppressed", counts.suppressed));
    }
    if counts.omitted > 0 {
        summary.push_str(&format!("; showing {} of {}", counts.shown, counts.total));
    }
    if let Some(matches) = path_matches {
        summary.push_str(&format!("; path_matches={matches}"));
    }
    summary
}

fn build_output_lines(
    report: &ReuseReport,
    opts: &ReuseOpts,
    freshness_headers: &[String],
    emitted: &[(&ReuseCandidate, String)],
) -> Vec<String> {
    if emitted.is_empty() {
        // --limit 0 is the count-only convention: report the real total even
        // though nothing is displayed.
        let header = if opts.limit == 0 && report.counts.total > 0 {
            format!(
                "eg: reuse — {} duplication candidate(s) found (count-only: --limit 0)",
                report.counts.total
            )
        } else {
            "eg: reuse — 0 duplication candidate(s) found".to_string()
        };
        let mut lines = vec![header];
        lines.extend(freshness_headers.iter().cloned());
        if report.counts.below_threshold > 0
            || report.counts.guarded_out > 0
            || report.counts.suppressed > 0
        {
            lines.push(format_summary_line(&report.counts, None));
        }
        if !opts.paths.is_empty() {
            lines.push(format!("eg: reuse: path_matches={}", report.path_matches));
        }
        return lines;
    }

    let path_matches = (!opts.paths.is_empty()).then_some(report.path_matches);
    let mut out = vec![
        format!(
            "eg: reuse — {} duplication candidate(s) found",
            report.counts.shown
        ),
        format_summary_line(&report.counts, path_matches),
    ];
    out.extend(freshness_headers.iter().cloned());
    for (_, block) in emitted {
        out.extend(block.lines().map(str::to_string));
    }
    if report.counts.capped > 0 {
        out.push("eg: output capped at 30 KiB; narrow the path or raise the limit".to_string());
    }
    out
}

fn append_reuse_decisions(
    ctx: &QueryCtx<'_>,
    emitted: &[(&ReuseCandidate, String)],
    out: &mut Vec<String>,
) {
    if emitted.is_empty() {
        return;
    }
    let Ok(mem_conn) = crate::db::open_memory(
        crate::db::StoreLocation::Local(ctx.root),
        crate::db::StoreMode::Query,
    ) else {
        return;
    };
    let mut files = Vec::new();
    let mut syms = Vec::new();
    let mut seen_f = HashSet::new();
    let mut seen_s = HashSet::new();
    for (c, _) in emitted {
        for f in [&c.file, &c.canonical_file] {
            if !f.is_empty() && seen_f.insert(f.clone()) {
                files.push(f.clone());
            }
        }
        for s in [&c.symbol, &c.canonical] {
            if !s.is_empty() && seen_s.insert(s.clone()) {
                syms.push(s.clone());
            }
            if let Some((_, short)) = s.rsplit_once('.') {
                if !short.is_empty() && seen_s.insert(short.to_string()) {
                    syms.push(short.to_string());
                }
            }
        }
    }
    let Ok(cands) = crate::db::memory_decisions_for_targets(&mem_conn, &files, &syms, 2) else {
        return;
    };
    if cands.is_empty() {
        return;
    }
    let canon_root = std::fs::canonicalize(ctx.root).ok();
    let mut kept = Vec::new();
    for (row, recs, _) in cands {
        let broken = recs.iter().any(|rec| {
            crate::db::resolve_ref_v6(
                Some(ctx.conn),
                Some(ctx.root),
                canon_root.as_deref(),
                rec,
                false,
            ) == crate::db::RefStatus::Broken
        });
        if !broken {
            kept.push(row);
            if kept.len() >= 2 {
                break;
            }
        }
    }
    if kept.is_empty() {
        return;
    }
    let keys: Vec<String> = kept.iter().map(|r| r.key.clone()).collect();
    crate::journal::set_mem_keys(keys, "reuse_decision");
    out.push(format!("decisions ({}):", kept.len()));
    for row in kept {
        let body_line = row
            .body
            .lines()
            .map(str::trim)
            .find(|l| !l.is_empty())
            .unwrap_or("");
        let snippet: String = if body_line.chars().count() > 100 {
            let mut s: String = body_line.chars().take(97).collect();
            s.push_str("...");
            s
        } else {
            body_line.to_string()
        };
        out.push(format!(
            "  [{}:{}] {} (eg mem get {})",
            row.kind, row.key, snippet, row.key
        ));
    }
}
