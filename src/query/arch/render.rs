//! Compact plain-text renderer for `eg arch` with byte-budget line capping.

use crate::query::{cap_lines_by_bytes, sanitize};

use super::{ArchDiffReport, ArchFocus, ArchReport, CYCLE_FOCUS_PREVIEW, CYCLE_PREVIEW};

pub(super) fn render_report(
    report: &ArchReport,
    focus: ArchFocus,
    scoped: bool,
    max_bytes: usize,
) -> (Vec<String>, usize, bool) {
    let mut lines = Vec::new();
    let header = format!(
        "eg: arch — {} prod files, {} cycles, {} hotspots, {} hubs/{} unstable, {} slim ({} cut_loc)",
        report.prod_files,
        report.cycles.len(),
        report.hotspots.len(),
        report.hubs.len(),
        report.unstable.len(),
        report.slim.len(),
        report.potential_cut_loc,
    );

    if matches!(focus, ArchFocus::All | ArchFocus::Cycles) && !report.cycles.is_empty() {
        let member_cap = if matches!(focus, ArchFocus::Cycles) && scoped {
            CYCLE_FOCUS_PREVIEW
        } else {
            CYCLE_PREVIEW
        };
        lines.push(format!("cycles ({}):", report.cycles.len()));
        for c in &report.cycles {
            let preview: Vec<String> = c
                .members
                .iter()
                .take(member_cap)
                .map(|s| sanitize(s))
                .collect();
            let suffix = if c.members.len() > member_cap {
                if matches!(focus, ArchFocus::Cycles) && !scoped {
                    format!(
                        ", ... (+{} more; pass --path <dir>)",
                        c.members.len() - member_cap
                    )
                } else {
                    ", ...".to_string()
                }
            } else {
                String::new()
            };
            lines.push(format!(
                "  SCC(size={}, cross_edges={}): [{}{}]",
                c.members.len(),
                c.total_cross_edges,
                preview.join(", "),
                suffix
            ));
            for f in &c.fas_edges {
                lines.push(format!(
                    "    break: {} -> {} (edges={}, blast={})",
                    sanitize(&f.src),
                    sanitize(&f.dst),
                    f.edge_count,
                    f.blast_radius
                ));
                for s in &f.sites {
                    lines.push(format!(
                        "      {}:{} {} -> {} [{}]",
                        sanitize(&s.file_path),
                        s.line,
                        sanitize(&s.src_qualname),
                        sanitize(&s.dst_qualname),
                        s.kind
                    ));
                }
            }
        }
    }

    if matches!(focus, ArchFocus::All | ArchFocus::Drspaces) && !report.hotspots.is_empty() {
        lines.push(format!("crossing hotspots ({}):", report.hotspots.len()));
        for h in &report.hotspots {
            lines.push(format!(
                "  {} [score={}, churn={}, deg={}, max_cc={}]",
                sanitize(&h.file_path),
                h.score,
                h.churn,
                h.degree,
                h.max_cyclomatic
            ));
        }
    }

    if matches!(focus, ArchFocus::All | ArchFocus::Coupling) {
        if !report.hubs.is_empty() {
            lines.push(format!("hub dependencies ({}):", report.hubs.len()));
            for h in &report.hubs {
                lines.push(format!(
                    "  {} [deg={}, Ca={}, Ce={}, I={:.2}]",
                    sanitize(&h.src),
                    h.ca + h.ce,
                    h.ca,
                    h.ce,
                    h.instability
                ));
            }
        }
        if !report.unstable.is_empty() {
            lines.push(format!(
                "unstable dependencies ({}):",
                report.unstable.len()
            ));
            for u in &report.unstable {
                lines.push(format!(
                    "  {} (I={:.2}, Ca={}) -> {} (I={:.2})",
                    sanitize(&u.src),
                    u.instability,
                    u.ca,
                    sanitize(u.dst.as_deref().unwrap_or("")),
                    u.dst_instability.unwrap_or(0.0)
                ));
            }
        }
    }

    if matches!(focus, ArchFocus::All | ArchFocus::Slim) && !report.large_files.is_empty() {
        let cap = if matches!(focus, ArchFocus::All) {
            3
        } else {
            report.large_files.len()
        };
        lines.push(format!("largest files ({}):", report.large_files.len()));
        for lf in report.large_files.iter().take(cap) {
            lines.push(format!(
                "  {} [{}L, {} syms, max_cc={}]",
                sanitize(&lf.file_path),
                lf.loc,
                lf.symbol_count,
                lf.max_cyclomatic
            ));
        }
    }

    if matches!(focus, ArchFocus::All | ArchFocus::Slim) && !report.slim.is_empty() {
        lines.push(format!(
            "slimming candidates ({}, potential_cut_loc={}):",
            report.slim.len(),
            report.potential_cut_loc
        ));
        for s in &report.slim {
            lines.push(format!(
                "  {}:{} [{}] {} ({}) [cut_loc={}]",
                sanitize(&s.file_path),
                s.line,
                s.kind.as_str(),
                sanitize(&s.qualname),
                sanitize(&s.detail),
                s.cut_loc
            ));
        }
    }

    let total_items = report.cycles.len()
        + report.hotspots.len()
        + report.hubs.len()
        + report.unstable.len()
        + report.large_files.len()
        + report.slim.len();
    let header_slice = [header];
    let (capped_lines, _, truncated) =
        cap_lines_by_bytes(&header_slice, &lines, max_bytes, |kept, _| {
            format!("[budget capped at {max_bytes} bytes; {kept} lines shown]")
        });
    (capped_lines, total_items, truncated)
}

pub(super) fn render_diff_report(
    diff: &ArchDiffReport,
    max_bytes: usize,
) -> (Vec<String>, usize, bool) {
    let header = format!(
        "eg: arch --diff — {} touched file(s), {} cycle(s), {} unstable dep(s), {} missing co-change(s), {} slimming candidate(s)",
        diff.touched_files.len(),
        diff.touched_cycles.len(),
        diff.touched_unstable.len(),
        diff.missing_cochanges.len(),
        diff.touched_slim.len()
    );
    let mut lines = Vec::new();
    if !diff.touched_cycles.is_empty() {
        lines.push(format!("touched cycles ({}):", diff.touched_cycles.len()));
        for c in &diff.touched_cycles {
            lines.push(format!(
                "  SCC(size={}): [{}]",
                c.members.len(),
                c.members.join(", ")
            ));
            for f in &c.fas_edges {
                lines.push(format!(
                    "    break: {} -> {} (edges={})",
                    sanitize(&f.src),
                    sanitize(&f.dst),
                    f.edge_count
                ));
            }
        }
    }
    if !diff.touched_unstable.is_empty() {
        lines.push(format!(
            "touched unstable deps ({}):",
            diff.touched_unstable.len()
        ));
        for u in &diff.touched_unstable {
            lines.push(format!(
                "  {} (I={:.2}) -> {} (I={:.2})",
                sanitize(&u.src),
                u.instability,
                sanitize(u.dst.as_deref().unwrap_or("")),
                u.dst_instability.unwrap_or(0.0)
            ));
        }
    }
    if !diff.missing_cochanges.is_empty() {
        lines.push(format!(
            "missing co-change partners ({}):",
            diff.missing_cochanges.len()
        ));
        for m in &diff.missing_cochanges {
            lines.push(format!(
                "  {} modified -> check {} (P={:.2}, n={})",
                sanitize(&m.src_path),
                sanitize(&m.dst_path),
                m.prob,
                m.co_count
            ));
        }
    }
    if !diff.touched_slim.is_empty() {
        lines.push(format!(
            "touched slimming candidates ({}):",
            diff.touched_slim.len()
        ));
        for s in &diff.touched_slim {
            lines.push(format!(
                "  {}:{} [{}] {} ({}) [cut_loc={}]",
                sanitize(&s.file_path),
                s.line,
                s.kind.as_str(),
                sanitize(&s.qualname),
                sanitize(&s.detail),
                s.cut_loc
            ));
        }
    }
    let total = diff.touched_cycles.len()
        + diff.touched_unstable.len()
        + diff.missing_cochanges.len()
        + diff.touched_slim.len();
    let header_slice = [header];
    let (capped_lines, _, truncated) =
        cap_lines_by_bytes(&header_slice, &lines, max_bytes, |kept, _| {
            format!("[budget capped at {max_bytes} bytes; {kept} lines shown]")
        });
    (capped_lines, total, truncated)
}
