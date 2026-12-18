//! Robert C. Martin coupling metrics (Ca, Ce, Instability I) on production
//! files/subsystems: Hub-like Dependencies and Unstable Dependencies.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use crate::query::graph_csr::CsrGraph;

use super::{CouplingFinding, CouplingKind};

pub(super) fn detect_coupling(
    csr: &CsrGraph,
    path_scope: Option<&str>,
    limit: usize,
) -> (Vec<CouplingFinding>, Vec<CouplingFinding>) {
    let mut prod_files: BTreeSet<usize> = BTreeSet::new();
    for (fidx, f) in csr.files.iter().enumerate() {
        if f.is_arch_code {
            prod_files.insert(fidx);
        }
    }
    if prod_files.is_empty() {
        return (Vec::new(), Vec::new());
    }

    let mut adj: BTreeMap<usize, BTreeSet<usize>> = BTreeMap::new();
    for (u_idx, sym) in csr.nodes.iter().enumerate() {
        if sym.is_test || !prod_files.contains(&sym.file_idx) {
            continue;
        }
        for e in csr.out_of(u_idx) {
            let dst = &csr.nodes[e.peer as usize];
            if dst.is_test || !prod_files.contains(&dst.file_idx) || dst.file_idx == sym.file_idx {
                continue;
            }
            adj.entry(sym.file_idx).or_default().insert(dst.file_idx);
        }
    }

    let mut ca: HashMap<usize, usize> = HashMap::new();
    let mut ce: HashMap<usize, usize> = HashMap::new();
    for (&u, outs) in &adj {
        ce.insert(u, outs.len());
        for &v in outs {
            *ca.entry(v).or_insert(0) += 1;
        }
    }

    let mut degs: Vec<usize> = prod_files
        .iter()
        .map(|&f| ca.get(&f).copied().unwrap_or(0) + ce.get(&f).copied().unwrap_or(0))
        .collect();
    degs.sort_unstable();
    let p90_idx = ((degs.len() as f64) * 0.90).floor() as usize;
    let hub_threshold = degs
        .get(p90_idx.min(degs.len().saturating_sub(1)))
        .copied()
        .unwrap_or(8)
        .max(8);

    let inst = |f: usize| -> f64 {
        let a = ca.get(&f).copied().unwrap_or(0) as f64;
        let e = ce.get(&f).copied().unwrap_or(0) as f64;
        if a + e == 0.0 {
            0.5
        } else {
            e / (a + e)
        }
    };

    let in_scope = |fidx: usize| -> bool {
        match path_scope {
            None => true,
            Some(scope) => {
                let p = &csr.files[fidx].path;
                p == scope || p.starts_with(&format!("{scope}/"))
            }
        }
    };

    let mut hubs = Vec::new();
    let mut unstable = Vec::new();
    let mut seen_unstable: HashSet<(usize, usize)> = HashSet::new();

    for &f in &prod_files {
        let a = ca.get(&f).copied().unwrap_or(0);
        let e = ce.get(&f).copied().unwrap_or(0);
        let deg = a + e;
        let i_u = inst(f);

        if in_scope(f) && deg >= hub_threshold && a >= 3 && e >= 3 {
            hubs.push(CouplingFinding {
                kind: CouplingKind::Hub,
                src: csr.files[f].path.clone(),
                dst: None,
                ca: a,
                ce: e,
                instability: i_u,
                dst_instability: None,
            });
        }

        if a >= 5 && i_u <= 0.35 {
            if let Some(outs) = adj.get(&f) {
                for &v in outs {
                    let i_v = inst(v);
                    if i_v >= 0.65
                        && (i_v - i_u) >= 0.30
                        && (in_scope(f) || in_scope(v))
                        && seen_unstable.insert((f, v))
                    {
                        unstable.push(CouplingFinding {
                            kind: CouplingKind::UnstableDep,
                            src: csr.files[f].path.clone(),
                            dst: Some(csr.files[v].path.clone()),
                            ca: a,
                            ce: e,
                            instability: i_u,
                            dst_instability: Some(i_v),
                        });
                    }
                }
            }
        }
    }

    hubs.sort_by(|a, b| {
        (b.ca + b.ce)
            .cmp(&(a.ca + a.ce))
            .then_with(|| a.src.cmp(&b.src))
    });
    hubs.truncate(limit);

    unstable.sort_by(|a, b| {
        let da = a.dst_instability.unwrap_or(0.0) - a.instability;
        let db = b.dst_instability.unwrap_or(0.0) - b.instability;
        db.total_cmp(&da)
            .then_with(|| a.src.cmp(&b.src))
            .then_with(|| a.dst.cmp(&b.dst))
    });
    unstable.truncate(limit);

    (hubs, unstable)
}
