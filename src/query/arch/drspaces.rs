//! DRSpaces Crossing Hotspots (`max_cyclomatic * churn * degree`) with static fallback.

use std::collections::{HashMap, HashSet};

use crate::extract::SymbolKind;
use crate::query::graph_csr::CsrGraph;

use super::CrossingHotspot;

pub(super) fn detect_drspaces(
    csr: &CsrGraph,
    path_scope: Option<&str>,
    limit: usize,
) -> Vec<CrossingHotspot> {
    let mut file_adj: HashMap<usize, HashSet<usize>> = HashMap::new();
    let mut max_cc: HashMap<usize, i64> = HashMap::new();

    for (u_idx, sym) in csr.nodes.iter().enumerate() {
        if sym.is_test || sym.file_idx >= csr.files.len() || !csr.files[sym.file_idx].is_arch_code {
            continue;
        }
        if sym.kind != SymbolKind::Module {
            let entry = max_cc.entry(sym.file_idx).or_insert(1);
            *entry = (*entry).max(sym.cyclomatic);
        }
        for e in csr.out_of(u_idx) {
            let dst = &csr.nodes[e.peer as usize];
            if dst.is_test
                || dst.file_idx >= csr.files.len()
                || !csr.files[dst.file_idx].is_arch_code
            {
                continue;
            }
            if sym.file_idx != dst.file_idx {
                file_adj
                    .entry(sym.file_idx)
                    .or_default()
                    .insert(dst.file_idx);
                file_adj
                    .entry(dst.file_idx)
                    .or_default()
                    .insert(sym.file_idx);
            }
        }
    }

    let in_scope = |fidx: usize| -> bool {
        match path_scope {
            None => true,
            Some(scope) => {
                let p = &csr.files[fidx].path;
                p == scope || p.starts_with(&format!("{scope}/"))
            }
        }
    };

    let has_churn = csr.files.iter().any(|f| f.is_arch_code && f.churn > 0);
    let mut hotspots = Vec::new();
    for (fidx, f) in csr.files.iter().enumerate() {
        if !f.is_arch_code || !in_scope(fidx) {
            continue;
        }
        let deg = file_adj.get(&fidx).map_or(0, HashSet::len);
        let cc = max_cc.get(&fidx).copied().unwrap_or(1);
        let qualify = if has_churn {
            f.churn >= 3 && deg >= 4 && cc >= 4
        } else {
            deg >= 4 && cc >= 3
        };
        if qualify {
            let eff_churn = if has_churn { f.churn } else { 1 };
            let score = cc * eff_churn * (deg as i64);
            hotspots.push(CrossingHotspot {
                file_path: f.path.clone(),
                churn: f.churn,
                degree: deg,
                max_cyclomatic: cc,
                score,
            });
        }
    }
    hotspots.sort_by(|a, b| {
        b.score
            .cmp(&a.score)
            .then_with(|| b.churn.cmp(&a.churn))
            .then_with(|| a.file_path.cmp(&b.file_path))
    });
    hotspots.truncate(limit);
    hotspots
}
