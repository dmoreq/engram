//! Contracted Tarjan SCC + Greedy Minimal Feedback Arc Set (FAS) with
//! explanation-augmented source sites and blast radius.

use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet, VecDeque};

use crate::extract::SymbolKind;
use crate::query::graph_csr::CsrGraph;

use super::{ArchLevel, CycleFinding, FasBreakEdge, FasSite};

#[derive(Debug, Clone)]
struct UnitEdge {
    src_qn: String,
    dst_qn: String,
    file_path: String,
    site_line: i64,
    kind: &'static str,
}

fn node_unit(csr: &CsrGraph, file_idx: usize, level: ArchLevel) -> Option<String> {
    let f = csr.files.get(file_idx)?;
    if !f.is_arch_code {
        return None;
    }
    Some(match level {
        ArchLevel::Package => f.subsystem.clone(),
        ArchLevel::File => f.path.clone(),
    })
}

pub(super) fn detect_cycles(
    csr: &CsrGraph,
    level: ArchLevel,
    path_scope: Option<&str>,
    limit: usize,
) -> Vec<CycleFinding> {
    let mut unit_set: BTreeSet<String> = BTreeSet::new();
    for (fidx, f) in csr.files.iter().enumerate() {
        if f.is_arch_code {
            if let Some(u) = node_unit(csr, fidx, level) {
                unit_set.insert(u);
            }
        }
    }
    let units: Vec<String> = unit_set.into_iter().collect();
    let unit_to_idx: HashMap<&str, usize> = units
        .iter()
        .enumerate()
        .map(|(i, s)| (s.as_str(), i))
        .collect();
    let n = units.len();
    if n < 2 {
        return Vec::new();
    }

    let mut adj: Vec<BTreeMap<usize, Vec<UnitEdge>>> = vec![BTreeMap::new(); n];
    for (u_idx, sym) in csr.nodes.iter().enumerate() {
        if sym.is_test || sym.file_idx >= csr.files.len() {
            continue;
        }
        let Some(src_unit) = node_unit(csr, sym.file_idx, level) else {
            continue;
        };
        let Some(&su) = unit_to_idx.get(src_unit.as_str()) else {
            continue;
        };
        for e in csr.out_of(u_idx) {
            let dst_sym = &csr.nodes[e.peer as usize];
            if dst_sym.is_test || dst_sym.file_idx >= csr.files.len() {
                continue;
            }
            let Some(dst_unit) = node_unit(csr, dst_sym.file_idx, level) else {
                continue;
            };
            if dst_unit == src_unit {
                continue;
            }
            let Some(&du) = unit_to_idx.get(dst_unit.as_str()) else {
                continue;
            };
            let line = if e.site_line > 0 {
                e.site_line
            } else {
                sym.line_start
            };
            adj[su].entry(du).or_default().push(UnitEdge {
                src_qn: sym.qualname.clone(),
                dst_qn: dst_sym.qualname.clone(),
                file_path: sym.file_path.clone(),
                site_line: line,
                kind: e.kind.as_str(),
            });
        }
    }

    let sccs = tarjan_scc(n, &adj);
    let mut findings = Vec::new();
    for mut comp in sccs {
        if comp.len() < 2 {
            continue;
        }
        if let Some(scope) = path_scope {
            if !comp.iter().any(|&i| matches_scope(&units[i], scope)) {
                continue;
            }
            if level == ArchLevel::File && comp.len() > super::CYCLE_PREVIEW {
                prioritize_scoped_pairs(&mut comp, scope, &units, &adj);
            }
        }
        let members: Vec<String> = comp.iter().map(|&i| units[i].clone()).collect();
        let (fas_edges, total_cross_edges) = compute_fas_breaks(&comp, &units, &adj);
        findings.push(CycleFinding {
            members,
            total_cross_edges,
            fas_edges,
        });
    }

    findings.sort_by(|a, b| {
        b.members
            .len()
            .cmp(&a.members.len())
            .then_with(|| a.members.iter().min().cmp(&b.members.iter().min()))
    });
    findings.truncate(limit);
    findings
}

fn matches_scope(unit: &str, scope: &str) -> bool {
    let unit = std::path::Path::new(unit);
    unit.starts_with(scope) || std::path::Path::new(scope).starts_with(unit)
}

// Large SCCs can span many directories. Lead with a direct two-way dependency
// inside the requested scope, breaking ties by the two paths (sorted unit IDs).
fn prioritize_scoped_pairs(
    comp: &mut [usize],
    scope: &str,
    units: &[String],
    adj: &[BTreeMap<usize, Vec<UnitEdge>>],
) {
    let scoped = |u: usize| matches_scope(&units[u], scope);
    comp.sort_by_cached_key(|&u| {
        let in_scope = scoped(u);
        let strongest = adj[u]
            .iter()
            .filter_map(|(&v, forward)| {
                // A reverse edge guarantees that v belongs to this SCC.
                let reverse = adj[v].get(&u)?;
                let peer_in_scope = scoped(v);
                (in_scope || peer_in_scope).then_some((
                    peer_in_scope,
                    forward.len() + reverse.len(),
                    Reverse((u.min(v), u.max(v))),
                ))
            })
            .max();
        (!in_scope, Reverse(strongest), u)
    });
}

fn tarjan_scc(n: usize, adj: &[BTreeMap<usize, Vec<UnitEdge>>]) -> Vec<Vec<usize>> {
    struct State {
        idx: usize,
        indices: Vec<Option<usize>>,
        low: Vec<usize>,
        on_stack: Vec<bool>,
        stack: Vec<usize>,
        sccs: Vec<Vec<usize>>,
    }
    fn dfs(v: usize, adj: &[BTreeMap<usize, Vec<UnitEdge>>], st: &mut State) {
        st.indices[v] = Some(st.idx);
        st.low[v] = st.idx;
        st.idx += 1;
        st.stack.push(v);
        st.on_stack[v] = true;

        for &w in adj[v].keys() {
            if st.indices[w].is_none() {
                dfs(w, adj, st);
                st.low[v] = st.low[v].min(st.low[w]);
            } else if st.on_stack[w] {
                st.low[v] = st.low[v].min(st.indices[w].unwrap());
            }
        }

        if st.low[v] == st.indices[v].unwrap() {
            let mut comp = Vec::new();
            while let Some(w) = st.stack.pop() {
                st.on_stack[w] = false;
                comp.push(w);
                if w == v {
                    break;
                }
            }
            if comp.len() > 1 {
                comp.sort_unstable();
                st.sccs.push(comp);
            }
        }
    }

    let mut st = State {
        idx: 0,
        indices: vec![None; n],
        low: vec![0; n],
        on_stack: vec![false; n],
        stack: Vec::new(),
        sccs: Vec::new(),
    };
    for v in 0..n {
        if st.indices[v].is_none() {
            dfs(v, adj, &mut st);
        }
    }
    st.sccs
}

fn compute_fas_breaks(
    comp: &[usize],
    units: &[String],
    adj: &[BTreeMap<usize, Vec<UnitEdge>>],
) -> (Vec<FasBreakEdge>, usize) {
    let comp_set: HashSet<usize> = comp.iter().copied().collect();
    let mut sub_adj: HashMap<usize, BTreeSet<usize>> = HashMap::new();
    let mut candidate_edges: Vec<(usize, usize, usize)> = Vec::new();
    let mut total_cross_edges = 0usize;

    for &u in comp {
        let mut outs = BTreeSet::new();
        for (&v, list) in &adj[u] {
            if comp_set.contains(&v) {
                outs.insert(v);
                total_cross_edges += list.len();
                candidate_edges.push((list.len(), u, v));
            }
        }
        sub_adj.insert(u, outs);
    }

    candidate_edges.sort_by(|a, b| {
        a.0.cmp(&b.0)
            .then_with(|| units[a.1].cmp(&units[b.1]))
            .then_with(|| units[a.2].cmp(&units[b.2]))
    });

    let mut fas = Vec::new();
    for (weight, u, v) in candidate_edges {
        if !can_reach(&sub_adj, v, u) {
            continue;
        }
        if let Some(set) = sub_adj.get_mut(&u) {
            set.remove(&v);
        }
        let mut sites: Vec<FasSite> = adj[u]
            .get(&v)
            .map(|list| {
                let mut sorted = list.clone();
                sorted.sort_by(|a, b| {
                    a.file_path
                        .cmp(&b.file_path)
                        .then_with(|| a.site_line.cmp(&b.site_line))
                        .then_with(|| a.src_qn.cmp(&b.src_qn))
                        .then_with(|| a.dst_qn.cmp(&b.dst_qn))
                });
                sorted
                    .into_iter()
                    .take(3)
                    .map(|e| FasSite {
                        file_path: e.file_path,
                        line: e.site_line,
                        src_qualname: e.src_qn,
                        dst_qualname: e.dst_qn,
                        kind: e.kind,
                    })
                    .collect()
            })
            .unwrap_or_default();
        sites.dedup_by(|a, b| {
            a.file_path == b.file_path
                && a.line == b.line
                && a.src_qualname == b.src_qualname
                && a.dst_qualname == b.dst_qualname
        });
        let blast_radius = adj
            .iter()
            .filter(|m| m.contains_key(&u) || m.contains_key(&v))
            .count();
        fas.push(FasBreakEdge {
            src: units[u].clone(),
            dst: units[v].clone(),
            edge_count: weight,
            blast_radius,
            sites,
        });
        if fas.len() >= 3 {
            break;
        }
    }
    (fas, total_cross_edges)
}

fn can_reach(adj: &HashMap<usize, BTreeSet<usize>>, start: usize, goal: usize) -> bool {
    let mut visited = HashSet::new();
    let mut q = VecDeque::new();
    visited.insert(start);
    q.push_back(start);
    while let Some(cur) = q.pop_front() {
        if cur == goal {
            return true;
        }
        if let Some(nexts) = adj.get(&cur) {
            for &nxt in nexts {
                if visited.insert(nxt) {
                    q.push_back(nxt);
                }
            }
        }
    }
    false
}

pub(super) fn count_prod_nodes(csr: &CsrGraph) -> usize {
    csr.nodes
        .iter()
        .filter(|n| !n.is_test && n.kind != SymbolKind::Module)
        .count()
}
