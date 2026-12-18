//! Read-only architectural health snapshot from `.engram/index.db` for Tab 5.

use std::path::Path;

use super::types::{ArchFindingRow, ArchSnapshot};

pub fn collect_arch(root: Option<&Path>) -> Option<ArchSnapshot> {
    let root = crate::walk::discover_root(root).ok()?;
    let conn = crate::db::open_for_query(&root).ok()?;
    let ctx = crate::query::QueryCtx {
        conn: &conn,
        root: &root,
    };
    let report = crate::query::analyze_arch(&ctx, &crate::query::ArchOpts::default()).ok()?;
    let mut rows = Vec::new();

    for c in &report.cycles {
        let fas_preview = c
            .fas_edges
            .first()
            .map(|f| format!("break {} -> {} ({} edges)", f.src, f.dst, f.edge_count))
            .unwrap_or_else(|| "no FAS edge".to_string());
        let site_detail = c
            .fas_edges
            .iter()
            .flat_map(|f| {
                f.sites.iter().map(move |s| {
                    format!(
                        "{}:{} {} -> {} [{}]",
                        s.file_path, s.line, s.src_qualname, s.dst_qualname, s.kind
                    )
                })
            })
            .collect::<Vec<_>>()
            .join("\n");
        rows.push(ArchFindingRow {
            category: "Cycle".to_string(),
            target: c.members.join(", "),
            metric: format!("size={} cross={}", c.members.len(), c.total_cross_edges),
            summary: fas_preview,
            detail: site_detail,
        });
    }

    for h in &report.hotspots {
        rows.push(ArchFindingRow {
            category: "Hotspot".to_string(),
            target: h.file_path.clone(),
            metric: format!("score={}", h.score),
            summary: format!(
                "churn={} deg={} max_cc={}",
                h.churn, h.degree, h.max_cyclomatic
            ),
            detail: format!(
                "Crossing hotspot {}: churn={}, degree={}, max_cyclomatic={}, score={}.",
                h.file_path, h.churn, h.degree, h.max_cyclomatic, h.score
            ),
        });
    }

    for u in &report.unstable {
        let dst = u.dst.as_deref().unwrap_or("");
        rows.push(ArchFindingRow {
            category: "Unstable".to_string(),
            target: format!("{} -> {dst}", u.src),
            metric: format!(
                "I={:.2}->{:.2}",
                u.instability,
                u.dst_instability.unwrap_or(0.0)
            ),
            summary: format!("Ca={} stable->unstable", u.ca),
            detail: format!(
                "Stable module {} (Ca={}, I={:.2}) depends on unstable {} (I={:.2}).",
                u.src,
                u.ca,
                u.instability,
                dst,
                u.dst_instability.unwrap_or(0.0)
            ),
        });
    }

    for lf in &report.large_files {
        rows.push(ArchFindingRow {
            category: "GodFile".to_string(),
            target: lf.file_path.clone(),
            metric: format!("{}L", lf.loc),
            summary: format!("{} syms max_cc={}", lf.symbol_count, lf.max_cyclomatic),
            detail: format!(
                "Large production file {}: {} lines, {} symbols, max_cyclomatic={}.",
                lf.file_path, lf.loc, lf.symbol_count, lf.max_cyclomatic
            ),
        });
    }

    for s in &report.slim {
        rows.push(ArchFindingRow {
            category: format!("Slim/{}", s.kind.as_str()),
            target: format!("{}:{} {}", s.file_path, s.line, s.qualname),
            metric: format!("cut={}L", s.cut_loc),
            summary: s.detail.clone(),
            detail: format!(
                "{} at {}:{} ({}) — estimated cut_loc={}.",
                s.qualname, s.file_path, s.line, s.detail, s.cut_loc
            ),
        });
    }

    Some(ArchSnapshot {
        prod_files: report.prod_files,
        cycle_count: report.cycles.len(),
        hotspot_count: report.hotspots.len(),
        hub_count: report.hubs.len(),
        unstable_count: report.unstable.len(),
        slim_count: report.slim.len(),
        potential_cut_loc: report.potential_cut_loc,
        rows,
    })
}
