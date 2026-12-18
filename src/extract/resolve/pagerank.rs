//! In-memory static PageRank at the end of Phase B resolution.
//! Deterministic over `symbols` / `edges` indices.

use super::*;

const DAMPING: f64 = 0.85;
const ITERS: usize = 15;

fn edge_weight(e: &NewEdge, symbols: &[NewSymbol]) -> f64 {
    let Some(dst) = e.dst_idx else {
        return 0.0;
    };
    if e.src_idx == dst || e.src_idx >= symbols.len() || dst >= symbols.len() {
        return 0.0;
    }
    let src_mod = symbols[e.src_idx].kind == SymbolKind::Module;
    let dst_mod = symbols[dst].kind == SymbolKind::Module;
    let base = match e.kind {
        EdgeKind::Calls if !src_mod && !dst_mod => 1.0,
        EdgeKind::Inherits if !src_mod && !dst_mod => 0.8,
        EdgeKind::TypeRef if !src_mod && !dst_mod => 0.5,
        EdgeKind::Imports => 0.3,
        _ => return 0.0,
    };
    if e.confidence == Confidence::Ambiguous {
        base * 0.5
    } else {
        base
    }
}

/// Compute static PageRank scores over resolved edges (`d = 0.85`, 15
/// iterations). Stored normalized by `N` (`mean = 1.0`) in `symbols.pagerank`.
pub(super) fn compute_symbol_pagerank(symbols: &mut [NewSymbol], edges: &[NewEdge]) {
    let n = symbols.len();
    if n == 0 {
        return;
    }
    let mut file_reps: HashMap<usize, Vec<usize>> = HashMap::new();
    for (idx, s) in symbols.iter().enumerate() {
        if s.kind != SymbolKind::Module {
            let entry = file_reps.entry(s.file_idx).or_default();
            if entry.len() < 3 {
                entry.push(idx);
            }
        }
    }

    let mut adj: Vec<Vec<(usize, f64)>> = vec![Vec::new(); n];
    let mut out_sum = vec![0.0f64; n];
    for e in edges {
        let w = edge_weight(e, symbols);
        if w <= 0.0 {
            continue;
        }
        let dst = e.dst_idx.unwrap();
        if e.kind == EdgeKind::Imports && symbols[e.src_idx].kind == SymbolKind::Module {
            let src_reps = file_reps.get(&symbols[e.src_idx].file_idx);
            let dst_targets: Vec<usize> = if symbols[dst].kind == SymbolKind::Module {
                file_reps
                    .get(&symbols[dst].file_idx)
                    .cloned()
                    .unwrap_or_else(|| vec![dst])
            } else {
                vec![dst]
            };
            if let Some(srcs) = src_reps {
                let share = w / (srcs.len() * dst_targets.len()).max(1) as f64;
                for &s_idx in srcs {
                    for &d_idx in &dst_targets {
                        if s_idx != d_idx {
                            adj[s_idx].push((d_idx, share));
                            out_sum[s_idx] += share;
                        }
                    }
                }
                continue;
            }
        }
        adj[e.src_idx].push((dst, w));
        out_sum[e.src_idx] += w;
    }

    let nf = n as f64;
    let mut pr = vec![1.0 / nf; n];
    let mut next = vec![0.0f64; n];
    let base_teleport = (1.0 - DAMPING) / nf;

    for _ in 0..ITERS {
        let mut dangling = 0.0f64;
        for (i, &os) in out_sum.iter().enumerate() {
            if os <= 0.0 {
                dangling += pr[i];
            }
        }
        let fill = base_teleport + DAMPING * (dangling / nf);
        next.fill(fill);

        for (src, targets) in adj.iter().enumerate() {
            let os = out_sum[src];
            if os <= 0.0 {
                continue;
            }
            let contrib = DAMPING * (pr[src] / os);
            for &(dst, w) in targets {
                next[dst] += contrib * w;
            }
        }
        std::mem::swap(&mut pr, &mut next);
    }

    for (sym, score) in symbols.iter_mut().zip(pr.iter()) {
        sym.pagerank = score * nf;
    }
}
