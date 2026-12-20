//! PPR seeding, heterogeneous + containment graph construction, and convex
//! co-change transition solver (`schema v23`).

use std::collections::HashMap;

use rusqlite::Connection;

use crate::extract::{EdgeKind, SymbolKind};
use crate::query::graph_csr::{CsrGraph, CsrNode};

const PPR_ALPHA: f64 = 0.20;
const PPR_ITERS: usize = 15;
const DEFAULT_COCHANGE_BETA: f64 = 0.25;

fn ppr_cochange_beta() -> f64 {
    std::env::var("EG_PPR_COCHANGE_BETA")
        .ok()
        .and_then(|v| v.parse::<f64>().ok())
        .filter(|v| v.is_finite())
        .map(|v| v.clamp(0.0, 1.0))
        .unwrap_or(DEFAULT_COCHANGE_BETA)
}

pub(super) fn add_term_seeds(
    conn: &Connection,
    raw_seed: &str,
    nodes: &[CsrNode],
    id_to_idx: &HashMap<i64, u32>,
    weights: &mut [f64],
) {
    let tokens: Vec<String> = crate::extract::split_ident(raw_seed)
        .split_whitespace()
        .take(12)
        .map(str::to_string)
        .collect();
    let lower_parts: Vec<String> = raw_seed
        .split_whitespace()
        .map(|s| s.to_ascii_lowercase())
        .collect();
    for (idx, n) in nodes.iter().enumerate() {
        if n.kind == SymbolKind::Module {
            continue;
        }
        if lower_parts
            .iter()
            .any(|p| p == &n.name.to_ascii_lowercase() || p == &n.qualname.to_ascii_lowercase())
        {
            weights[idx] += 4.0;
        } else if lower_parts
            .iter()
            .any(|p| p.len() >= 3 && n.file_path.to_ascii_lowercase().contains(p))
        {
            weights[idx] += 0.5;
        }
    }
    if tokens.is_empty() {
        return;
    }
    let expr = tokens
        .iter()
        .map(|t| format!("\"{}\"*", t.replace('"', "")))
        .collect::<Vec<_>>()
        .join(" OR ");
    let Ok(mut stmt) = conn.prepare(
        "SELECT ft.rowid FROM symbols_fts ft
         JOIN symbols s ON s.id = ft.rowid
         WHERE symbols_fts MATCH ?1 AND s.kind != 'module'
         ORDER BY bm25(symbols_fts), s.qualname, s.file_path, s.line_start LIMIT 25",
    ) else {
        return;
    };
    if let Ok(rows) = stmt.query_map([expr], |r| r.get::<_, i64>(0)) {
        for (rank, id) in rows.flatten().enumerate() {
            if let Some(&idx) = id_to_idx.get(&id) {
                weights[idx as usize] += 1.5 / (1.0 + 0.35 * (rank as f64));
            }
        }
    };
}

fn edge_weights(kind: EdgeKind, ambiguous: bool) -> (f64, f64) {
    let (wf, wr) = match kind {
        EdgeKind::Calls => (1.0, 0.7),
        EdgeKind::Inherits => (0.8, 0.8),
        EdgeKind::TypeRef => (0.5, 0.3),
        EdgeKind::Imports => (0.15, 0.10),
    };
    if ambiguous {
        (wf * 0.5, wr * 0.5)
    } else {
        (wf, wr)
    }
}

fn add_containment_edges(csr: &CsrGraph, push_edge: &mut impl FnMut(usize, usize, f64, f64)) {
    let mut containers: HashMap<(usize, &str), usize> = HashMap::new();
    let mut methods: HashMap<(usize, &str), Vec<usize>> = HashMap::new();

    for (idx, n) in csr.nodes.iter().enumerate() {
        if matches!(
            n.kind,
            SymbolKind::Class | SymbolKind::Trait | SymbolKind::Interface
        ) {
            containers.insert((n.file_idx, n.qualname.as_str()), idx);
        } else if n.kind == SymbolKind::Method {
            if let Some((parent, _)) = n.qualname.rsplit_once('.') {
                methods.entry((n.file_idx, parent)).or_default().push(idx);
            }
        }
    }

    for ((fidx, parent), mut list) in methods {
        if list.is_empty() {
            continue;
        }
        let w = 0.45 / (list.len() as f64).sqrt();
        if let Some(&c_idx) = containers.get(&(fidx, parent)) {
            for &m_idx in &list {
                push_edge(c_idx, m_idx, w, w);
            }
        } else if list.len() >= 2 {
            list.sort_by(|&a, &b| {
                csr.nodes[b]
                    .pagerank
                    .total_cmp(&csr.nodes[a].pagerank)
                    .then_with(|| a.cmp(&b))
            });
            let hub = list[0];
            let sw = 0.30 / (list.len() as f64).sqrt();
            for &m_idx in &list[1..] {
                push_edge(hub, m_idx, sw, sw);
            }
        }
    }
}

type WeightedAdj = (Vec<Vec<(usize, f64)>>, Vec<f64>);

fn build_struct_adj(csr: &CsrGraph) -> WeightedAdj {
    let n = csr.nodes.len();
    let mut adj: Vec<Vec<(usize, f64)>> = vec![Vec::new(); n];
    let mut out = vec![0.0f64; n];
    let mut push_edge = |u: usize, v: usize, wf: f64, wr: f64| {
        if u != v && wf > 0.0 {
            adj[u].push((v, wf));
            out[u] += wf;
            if wr > 0.0 {
                adj[v].push((u, wr));
                out[v] += wr;
            }
        }
    };

    for (u, node) in csr.nodes.iter().enumerate() {
        for e in csr.out_of(u) {
            let v = e.peer as usize;
            let (wf, wr) = edge_weights(e.kind, e.ambiguous);
            if e.kind == EdgeKind::Imports && node.kind == SymbolKind::Module {
                let src_reps = csr
                    .files
                    .get(node.file_idx)
                    .map(|f| f.rep_syms.as_slice())
                    .unwrap_or(&[]);
                let dst_node = &csr.nodes[v];
                let dst_reps: &[u32] = if dst_node.kind == SymbolKind::Module {
                    csr.files
                        .get(dst_node.file_idx)
                        .map(|f| f.rep_syms.as_slice())
                        .unwrap_or(&[])
                } else {
                    std::slice::from_ref(&e.peer)
                };
                let denom = (src_reps.len() * dst_reps.len()).max(1) as f64;
                for &su in src_reps {
                    for &dv in dst_reps {
                        let damp = 1.0 / (2.0 + csr.in_of(dv as usize).len() as f64).ln();
                        push_edge(
                            su as usize,
                            dv as usize,
                            (wf / denom) * damp,
                            (wr / denom) * damp,
                        );
                    }
                }
            } else if node.kind != SymbolKind::Module && csr.nodes[v].kind != SymbolKind::Module {
                push_edge(u, v, wf, wr);
            }
        }
    }
    add_containment_edges(csr, &mut push_edge);
    (adj, out)
}

fn build_cochange_adj(csr: &CsrGraph, beta: f64) -> WeightedAdj {
    let n = csr.nodes.len();
    if beta <= 0.0 || csr.co_changes.is_empty() {
        return (Vec::new(), Vec::new());
    }
    let mut adj = vec![Vec::new(); n];
    let mut out = vec![0.0f64; n];
    for cc in &csr.co_changes {
        let src_reps = &csr.files[cc.src_file].rep_syms;
        let dst_reps = &csr.files[cc.dst_file].rep_syms;
        if src_reps.is_empty() || dst_reps.is_empty() {
            continue;
        }
        let w = cc.prob / (src_reps.len() * dst_reps.len()) as f64;
        for &su in src_reps {
            for &dv in dst_reps {
                if su != dv {
                    adj[su as usize].push((dv as usize, w));
                    out[su as usize] += w;
                }
            }
        }
    }
    (adj, out)
}

fn iterate_ppr(
    teleport: &[f64],
    (adj_struct, out_struct): &WeightedAdj,
    (adj_co, out_co): &WeightedAdj,
    beta: f64,
) -> Vec<f64> {
    let n = teleport.len();
    let mut pr = teleport.to_vec();
    let mut next = vec![0.0f64; n];
    for _ in 0..PPR_ITERS {
        let dangling: f64 = (0..n)
            .filter(|&i| out_struct[i] <= 0.0 && (out_co.is_empty() || out_co[i] <= 0.0))
            .map(|i| pr[i])
            .sum();
        let base = PPR_ALPHA + (1.0 - PPR_ALPHA) * dangling;
        for i in 0..n {
            next[i] = base * teleport[i];
        }
        for u in 0..n {
            let os = out_struct[u];
            let oc = if out_co.is_empty() { 0.0 } else { out_co[u] };
            let (ws, wc) = match (os > 0.0, oc > 0.0) {
                (true, true) => (1.0 - beta, beta),
                (true, false) => (1.0, 0.0),
                (false, true) => (0.0, 1.0),
                (false, false) => continue,
            };
            if ws > 0.0 {
                let contrib = (1.0 - PPR_ALPHA) * ws * (pr[u] / os);
                for &(v, w) in &adj_struct[u] {
                    next[v] += contrib * w;
                }
            }
            if wc > 0.0 {
                let contrib = (1.0 - PPR_ALPHA) * wc * (pr[u] / oc);
                for &(v, w) in &adj_co[u] {
                    next[v] += contrib * w;
                }
            }
        }
        std::mem::swap(&mut pr, &mut next);
    }
    pr
}

pub(super) fn run_ppr(csr: &CsrGraph, seed_weights: &[f64]) -> Vec<f64> {
    let n = csr.nodes.len();
    let seed_sum: f64 = seed_weights.iter().sum();
    if seed_sum <= 0.0 || n == 0 {
        return csr
            .nodes
            .iter()
            .map(|s| s.pagerank * if s.is_test { 0.15 } else { 1.0 })
            .collect();
    }
    let teleport: Vec<f64> = seed_weights.iter().map(|w| w / seed_sum).collect();
    let beta = ppr_cochange_beta();
    let struct_adj = build_struct_adj(csr);
    let co_adj = build_cochange_adj(csr, beta);
    let mut pr = iterate_ppr(&teleport, &struct_adj, &co_adj, beta);

    for (i, s) in csr.nodes.iter().enumerate() {
        if s.is_test && seed_weights[i] <= 0.0 {
            pr[i] *= 0.20;
        }
    }
    pr
}
