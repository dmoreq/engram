//! Structural Network Slimming candidates (strictly orthogonal to `eg reuse`):
//! pass-through wrappers, repo-wide single-impl traits/interfaces, feature envy,
//! and test-only production helpers (with `unresolved_calls` + callback vetoes).

use std::collections::{HashMap, HashSet};

use crate::error::Result;
use crate::extract::fingerprint::{
    AST_FLAG_CALLBACK_REF, AST_FLAG_PUBLIC_VIS, AST_FLAG_ROOT_PUBLIC_EXPORT,
};
use crate::extract::{EdgeKind, SymbolKind};
use crate::query::graph_csr::CsrGraph;

use super::{SlimFinding, SlimKind};

type FilePeersMap = HashMap<usize, HashSet<usize>>;

fn precompute_file_peers(csr: &CsrGraph) -> (FilePeersMap, FilePeersMap) {
    let mut file_in_peers: FilePeersMap = HashMap::new();
    let mut file_out_peers: FilePeersMap = HashMap::new();
    for (u_idx, sym) in csr.nodes.iter().enumerate() {
        if sym.is_test || sym.file_idx >= csr.files.len() || !csr.files[sym.file_idx].is_arch_code {
            continue;
        }
        for e in csr.out_of(u_idx) {
            let dst = &csr.nodes[e.peer as usize];
            if e.kind == EdgeKind::Calls
                && dst.file_idx != sym.file_idx
                && dst.file_idx < csr.files.len()
                && !dst.is_test
                && csr.files[dst.file_idx].is_arch_code
            {
                file_out_peers
                    .entry(sym.file_idx)
                    .or_default()
                    .insert(dst.file_idx);
                file_in_peers
                    .entry(dst.file_idx)
                    .or_default()
                    .insert(sym.file_idx);
            }
        }
    }
    (file_in_peers, file_out_peers)
}

fn fill_call_peers(edges: &[crate::query::graph_csr::CsrEdge], buf: &mut Vec<u32>) {
    buf.clear();
    buf.extend(
        edges
            .iter()
            .filter(|e| e.kind == EdgeKind::Calls)
            .map(|e| e.peer),
    );
    buf.sort_unstable();
    buf.dedup();
}

fn detect_single_impl(
    csr: &CsrGraph,
    idx: usize,
    sym: &crate::query::graph_csr::CsrNode,
    loc: i64,
) -> Option<SlimFinding> {
    let is_export = (sym.ast_flags & AST_FLAG_ROOT_PUBLIC_EXPORT) != 0;
    let is_public_vis = (sym.ast_flags & AST_FLAG_PUBLIC_VIS) != 0;
    if is_export || is_public_vis {
        return None;
    }
    let impls: HashSet<u32> = csr
        .in_of(idx)
        .iter()
        .filter(|e| e.kind == EdgeKind::Inherits)
        .map(|e| e.peer)
        .collect();
    (impls.len() == 1).then(|| SlimFinding {
        kind: SlimKind::SingleImpl,
        file_path: sym.file_path.clone(),
        line: sym.line_start,
        qualname: sym.qualname.clone(),
        detail: format!("implementors={}", impls.len()),
        cut_loc: loc,
    })
}

fn detect_pass_through(
    csr: &CsrGraph,
    sym: &crate::query::graph_csr::CsrNode,
    loc: i64,
    callers: &[u32],
    callees: &[u32],
    unres: &HashSet<String>,
) -> Option<SlimFinding> {
    let is_export = (sym.ast_flags & AST_FLAG_ROOT_PUBLIC_EXPORT) != 0;
    let is_callback = (sym.ast_flags & AST_FLAG_CALLBACK_REF) != 0;
    if is_export
        || is_callback
        || sym.kind != SymbolKind::Function
        || loc > 12
        || callers.len() != 1
        || callees.len() != 1
        || unres.contains(&sym.name)
    {
        return None;
    }
    let target_idx = callees[0] as usize;
    Some(SlimFinding {
        kind: SlimKind::PassThrough,
        file_path: sym.file_path.clone(),
        line: sym.line_start,
        qualname: sym.qualname.clone(),
        detail: format!("-> {}", csr.nodes[target_idx].qualname),
        cut_loc: loc,
    })
}

fn detect_test_only(
    csr: &CsrGraph,
    sym: &crate::query::graph_csr::CsrNode,
    loc: i64,
    is_library_repo: bool,
    callers: &[u32],
    unres: &HashSet<String>,
) -> Option<SlimFinding> {
    let is_export = (sym.ast_flags & AST_FLAG_ROOT_PUBLIC_EXPORT) != 0;
    let is_public_vis = (sym.ast_flags & AST_FLAG_PUBLIC_VIS) != 0;
    let is_callback = (sym.ast_flags & AST_FLAG_CALLBACK_REF) != 0;
    if is_export
        || (is_library_repo && is_public_vis)
        || is_callback
        || sym.kind != SymbolKind::Function
        || sym.name == "main"
        || callers.is_empty()
        || unres.contains(&sym.name)
    {
        return None;
    }
    let all_test = callers.iter().all(|&c| {
        let cn = &csr.nodes[c as usize];
        cn.is_test || (cn.file_idx < csr.files.len() && csr.files[cn.file_idx].is_test)
    });
    all_test.then(|| SlimFinding {
        kind: SlimKind::TestOnly,
        file_path: sym.file_path.clone(),
        line: sym.line_start,
        qualname: sym.qualname.clone(),
        detail: format!("{} test caller(s) only", callers.len()),
        cut_loc: loc,
    })
}

fn detect_feature_envy(
    csr: &CsrGraph,
    sym: &crate::query::graph_csr::CsrNode,
    loc: i64,
    callers: &[u32],
    callees: &[u32],
    file_in_peers: &FilePeersMap,
    file_out_peers: &FilePeersMap,
) -> Option<SlimFinding> {
    if !file_out_peers.contains_key(&sym.file_idx) {
        return None;
    }
    let mut int_links = 0usize;
    let mut ext_counts: HashMap<usize, usize> = HashMap::new();
    let mut method_entities: HashMap<(usize, &str), usize> = HashMap::new();
    for &peer in callers.iter().chain(callees.iter()) {
        let on = &csr.nodes[peer as usize];
        if on.is_test || on.file_idx >= csr.files.len() || !csr.files[on.file_idx].is_arch_code {
            continue;
        }
        if on.file_idx == sym.file_idx {
            int_links += 1;
        } else {
            *ext_counts.entry(on.file_idx).or_insert(0) += 1;
            if on.kind == SymbolKind::Method {
                if let Some((ent, _)) = on.qualname.rsplit_once('.') {
                    *method_entities.entry((on.file_idx, ent)).or_insert(0) += 1;
                }
            }
        }
    }
    let (&top_f, &top_c) = ext_counts.iter().max_by(|a, b| {
        a.1.cmp(b.1)
            .then_with(|| csr.files[*b.0].path.cmp(&csr.files[*a.0].path))
    })?;
    let total_ext: usize = ext_counts.values().sum();
    let top_ca = file_in_peers.get(&top_f).map_or(0, HashSet::len);
    let top_ce = file_out_peers.get(&top_f).map_or(0, HashSet::len);
    let has_entity_affinity = method_entities
        .iter()
        .any(|((f, _), &cnt)| *f == top_f && cnt >= 3);
    let is_satellite = int_links == 0
        && total_ext > 0
        && (top_c as f64) / (total_ext as f64) >= 0.75
        && csr.files[sym.file_idx].sym_count <= 3
        && !is_parent_facade(&sym.file_path, &csr.files[top_f].path);
    let suppressed = !has_entity_affinity
        && !is_satellite
        && is_parent_facade_or_stable_hub(&sym.file_path, &csr.files[top_f].path, top_ca, top_ce);
    if suppressed
        || top_c < 3
        || top_c <= int_links
        || (top_c as f64) / ((int_links + total_ext) as f64) < 0.60
    {
        return None;
    }
    Some(SlimFinding {
        kind: SlimKind::FeatureEnvy,
        file_path: sym.file_path.clone(),
        line: sym.line_start,
        qualname: sym.qualname.clone(),
        detail: format!(
            "ext={top_c} vs int={int_links} -> {}",
            csr.files[top_f].path
        ),
        cut_loc: loc,
    })
}

pub(super) fn detect_slim(
    csr: &CsrGraph,
    path_scope: Option<&str>,
    limit: usize,
) -> Result<(Vec<SlimFinding>, i64)> {
    let unres = &csr.unresolved_call_names;
    let is_library_repo = csr.files.iter().any(|f| {
        f.is_arch_code
            && (f.path == "lib.rs"
                || f.path == "src/lib.rs"
                || f.path.ends_with("/lib.rs")
                || f.path.ends_with("/__init__.py")
                || f.path.ends_with("/index.ts"))
    });
    let (file_in_peers, file_out_peers) = precompute_file_peers(csr);

    let mut findings = Vec::new();
    let mut callers = Vec::new();
    let mut callees = Vec::new();
    for (idx, sym) in csr.nodes.iter().enumerate() {
        if sym.is_test || sym.file_idx >= csr.files.len() || !csr.files[sym.file_idx].is_arch_code {
            continue;
        }
        if let Some(scope) = path_scope {
            if sym.file_path != scope && !sym.file_path.starts_with(&format!("{scope}/")) {
                continue;
            }
        }
        let loc = (sym.line_end - sym.line_start + 1).max(1);
        if matches!(sym.kind, SymbolKind::Trait | SymbolKind::Interface) {
            if let Some(f) = detect_single_impl(csr, idx, sym, loc) {
                findings.push(f);
            }
            continue;
        }
        if !matches!(sym.kind, SymbolKind::Function | SymbolKind::Method) {
            continue;
        }
        fill_call_peers(csr.in_of(idx), &mut callers);
        fill_call_peers(csr.out_of(idx), &mut callees);
        if let Some(f) = detect_pass_through(csr, sym, loc, &callers, &callees, unres)
            .or_else(|| detect_test_only(csr, sym, loc, is_library_repo, &callers, unres))
            .or_else(|| {
                detect_feature_envy(
                    csr,
                    sym,
                    loc,
                    &callers,
                    &callees,
                    &file_in_peers,
                    &file_out_peers,
                )
            })
        {
            findings.push(f);
        }
    }

    let total_cut_loc: i64 = findings.iter().map(|f| f.cut_loc).sum();
    findings.sort_by(|a, b| {
        b.cut_loc
            .cmp(&a.cut_loc)
            .then_with(|| a.kind.rank().cmp(&b.kind.rank()))
            .then_with(|| a.file_path.cmp(&b.file_path))
            .then_with(|| a.line.cmp(&b.line))
            .then_with(|| a.qualname.cmp(&b.qualname))
    });
    findings.truncate(limit);
    Ok((findings, total_cut_loc))
}

fn is_parent_facade(sym_file: &str, top_file: &str) -> bool {
    let sym_dir = sym_file.rsplit_once('/').map_or("", |(d, _)| d);
    let top_stem = [
        "/mod.rs",
        "/index.ts",
        "/index.tsx",
        "/index.js",
        "/__init__.py",
    ]
    .iter()
    .find_map(|sfx| top_file.strip_suffix(sfx))
    .unwrap_or_else(|| top_file.rsplit_once('.').map_or(top_file, |(base, _)| base));
    !top_stem.is_empty() && (sym_dir == top_stem || sym_dir.starts_with(&format!("{top_stem}/")))
}

fn is_parent_facade_or_stable_hub(sym_file: &str, top_file: &str, ca: usize, ce: usize) -> bool {
    if ca >= 8 && (ce as f64) / ((ca + ce) as f64) <= 0.25 {
        return true;
    }
    let sym_dir = sym_file.rsplit_once('/').map_or("", |(d, _)| d);
    let top_dir = top_file.rsplit_once('/').map_or("", |(d, _)| d);
    if !sym_dir.is_empty() && sym_dir == top_dir && ca >= 3 {
        return true;
    }
    is_parent_facade(sym_file, top_file)
}
