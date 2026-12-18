//! Task-seeded Personalized PageRank (PPR) architectural map (`eg symbols --ranked`).
//! Unseeded mode uses precomputed `symbols.pagerank` (`O(N)`); `--diff` and `--seed`
//! run 15 iterations of Personalized PageRank over resolved graph + `co_changes`
//! and pack the highest-ranked definitions under a strict `--max-tokens` budget.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use super::*;
use crate::extract::SymbolKind;
use crate::query::graph_csr::{CsrGraph, CsrNode};
use crate::query::impact::diff_parse::{parse_diff_hunks, run_git_diff};

mod graph;

pub const DEFAULT_MAP_TOKENS: usize = 1200;
pub const MIN_MAP_TOKENS: usize = 128;
pub const MAX_MAP_TOKENS: usize = 8192;

#[derive(Debug, Clone, Default)]
pub struct PprMapOpts {
    pub diff: bool,
    pub seed: Option<String>,
    pub max_tokens: usize,
}

fn add_diff_seeds(ctx: &QueryCtx<'_>, nodes: &[CsrNode], weights: &mut [f64]) -> Result<bool> {
    let diff_text = run_git_diff(ctx.root, false, None)?;
    let hunks = parse_diff_hunks(&diff_text);
    if hunks.is_empty() {
        return Ok(false);
    }
    let mut by_file: HashMap<&str, &crate::query::impact::diff_parse::DiffFileHunks> =
        HashMap::with_capacity(hunks.len());
    for h in &hunks {
        by_file.insert(h.rel_path.as_str(), h);
    }
    let mut seeded = false;
    for (idx, n) in nodes.iter().enumerate() {
        if n.kind == SymbolKind::Module {
            continue;
        }
        let Some(fh) = by_file.get(n.file_path.as_str()) else {
            continue;
        };
        let in_hunk = fh
            .new_ranges
            .iter()
            .chain(fh.old_ranges.iter())
            .any(|r| n.line_start <= r.end && n.line_end >= r.start);
        if in_hunk {
            weights[idx] += 3.0;
            seeded = true;
        } else if !n.is_test {
            weights[idx] += 1.0;
            seeded = true;
        }
    }
    Ok(seeded)
}

fn format_ranked_line(n: &CsrNode, sig_raw: &str, callers: i64) -> String {
    let lines = (n.line_end - n.line_start + 1).max(1);
    let sig = if sig_raw.is_empty() {
        String::new()
    } else {
        format!(" {}", sanitize(sig_raw))
    };
    format!(
        "{}:{} {} {}{} [{lines}L] [callers={callers}]",
        sanitize(&n.file_path),
        n.line_start,
        sanitize(n.kind.as_str()),
        sanitize(&n.qualname),
        sig,
    )
}

fn scope_matches(file_path: &str, scope_dir: &str, exact_file: bool) -> bool {
    if scope_dir.is_empty() {
        return true;
    }
    if exact_file {
        file_path == scope_dir
    } else {
        file_path == scope_dir || file_path.starts_with(&format!("{scope_dir}/"))
    }
}

pub fn ranked_symbols_map(
    ctx: &QueryCtx<'_>,
    file_or_dir: &str,
    limit: usize,
    opts: PprMapOpts,
) -> Result<LineQuery> {
    let limit = clamp_limit(limit)?;
    let rel = normalize_repo_path(ctx.root, file_or_dir);
    let scope = if rel == "." { String::new() } else { rel };
    let csr = CsrGraph::load_cached(ctx.root, ctx.conn)?;
    let exact_file = csr.path_to_file.contains_key(&scope);
    let dir_prefix = if scope.is_empty() {
        String::new()
    } else {
        format!("{scope}/")
    };
    let has_dir = scope.is_empty()
        || csr
            .files
            .iter()
            .any(|f| f.path.starts_with(dir_prefix.as_str()));
    if !exact_file && !has_dir {
        return Err(EgError::not_indexed(file_or_dir));
    }

    let nodes = &csr.nodes;
    let scoped_idxs: Vec<usize> = nodes
        .iter()
        .enumerate()
        .filter(|(_, n)| {
            n.kind != SymbolKind::Module && scope_matches(&n.file_path, &scope, exact_file)
        })
        .map(|(i, _)| i)
        .collect();
    if scoped_idxs.is_empty() {
        let disp = if scope.is_empty() { "." } else { &scope };
        return Err(EgError::NoResults(format!(
            "0 symbols in '{disp}' (indexed)"
        )));
    }

    let seed_str = opts.seed.as_deref().map(str::trim).unwrap_or("");
    let scores = if !opts.diff && seed_str.is_empty() {
        nodes
            .iter()
            .map(|n| n.pagerank * if n.is_test { 0.15 } else { 1.0 })
            .collect()
    } else {
        let mut weights = vec![0.0f64; nodes.len()];
        let diff_hit = if opts.diff {
            add_diff_seeds(ctx, nodes, &mut weights)?
        } else {
            false
        };
        if opts.diff && !diff_hit && seed_str.is_empty() {
            return Err(EgError::NoResults("no git diff changes found".to_string()));
        }
        if !seed_str.is_empty() {
            graph::add_term_seeds(ctx.conn, seed_str, nodes, &csr.id_to_idx, &mut weights);
        }
        graph::run_ppr(&csr, &weights)
    };

    let mut ranked = scoped_idxs;
    ranked.sort_by(|&a, &b| {
        scores[b]
            .partial_cmp(&scores[a])
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| nodes[a].is_test.cmp(&nodes[b].is_test))
            .then_with(|| nodes[a].qualname.cmp(&nodes[b].qualname))
            .then_with(|| nodes[a].file_path.cmp(&nodes[b].file_path))
            .then_with(|| nodes[a].line_start.cmp(&nodes[b].line_start))
    });

    let scope_total = ranked.len();
    let scope_files: HashSet<&str> = ranked
        .iter()
        .map(|&i| nodes[i].file_path.as_str())
        .collect();
    let max_tokens = opts.max_tokens.clamp(MIN_MAP_TOKENS, MAX_MAP_TOKENS);
    let byte_budget = max_tokens * 4;
    let disp = if scope.is_empty() { "." } else { &scope };

    let top_idxs: Vec<usize> = ranked.iter().copied().take(limit.min(256)).collect();

    let mut admitted: Vec<(usize, String)> = Vec::new();
    let mut used_files: HashSet<&str> = HashSet::new();
    let mut used_bytes = 96usize;
    for idx in top_idxs {
        let node = &nodes[idx];
        let line = format_ranked_line(node, &node.signature, node.inbound_callers as i64);
        let line_len = line.len() + 1;
        let file_hdr = if used_files.contains(node.file_path.as_str()) {
            0
        } else {
            node.file_path.len() + 1
        };
        if !admitted.is_empty() && used_bytes + line_len + file_hdr > byte_budget {
            break;
        }
        used_bytes += line_len + file_hdr;
        used_files.insert(node.file_path.as_str());
        admitted.push((idx, line));
    }

    let mut by_file: BTreeMap<&str, Vec<(usize, String)>> = BTreeMap::new();
    for (idx, line) in &admitted {
        by_file
            .entry(nodes[*idx].file_path.as_str())
            .or_default()
            .push((*idx, line.clone()));
    }
    let displayed_paths: BTreeSet<String> = by_file.keys().map(|s| (*s).to_string()).collect();
    let (header, stale) = staleness_header(ctx, &displayed_paths);

    let mut out = Vec::new();
    if let Some(h) = header {
        out.push(h);
    }
    out.push(format!(
        "eg: ranked symbols {} — {} of {} files, {} of {} symbols (budget={max_tokens} tokens)",
        sanitize(disp),
        by_file.len(),
        scope_files.len(),
        admitted.len(),
        scope_total
    ));
    for (file, mut idxs) in by_file {
        idxs.sort_by(|(a, _), (b, _)| {
            nodes[*a]
                .line_start
                .cmp(&nodes[*b].line_start)
                .then_with(|| nodes[*a].qualname.cmp(&nodes[*b].qualname))
        });
        out.push(sanitize(file));
        for (_, line) in idxs {
            out.push(line);
        }
    }
    let top_files: Vec<String> = displayed_paths.iter().take(5).cloned().collect();
    let top_syms: Vec<String> = admitted
        .iter()
        .take(5)
        .map(|(i, _)| nodes[*i].qualname.clone())
        .collect();
    crate::query::mem_surface::append_anchored_memories(ctx, &top_files, &top_syms, &mut out);
    crate::journal::set_src_bytes(crate::query::sum_src_bytes(ctx.conn, &displayed_paths));
    crate::journal::record_result(
        crate::journal::OutcomeCounts::of(admitted.len(), scope_total),
        stale,
        0,
    );
    let mut lq = LineQuery::new(out, String::new(), admitted.len());
    lq.truncated = scope_total > admitted.len();
    Ok(lq)
}
