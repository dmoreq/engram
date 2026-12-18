//! Task-seeded Personalized PageRank (PPR) architectural map (`eg symbols --ranked`).
//! Unseeded mode uses precomputed `symbols.pagerank` (`O(N)`); `--diff` and `--seed`
//! run 15 iterations of Personalized PageRank over resolved graph + `co_changes`
//! and pack the highest-ranked definitions under a strict `--max-tokens` budget.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use super::*;
use crate::query::analysis::dir_has_files;
use crate::query::impact::diff_parse::{parse_diff_hunks, run_git_diff};

pub const DEFAULT_MAP_TOKENS: usize = 1200;
pub const MIN_MAP_TOKENS: usize = 128;
pub const MAX_MAP_TOKENS: usize = 8192;

const PPR_ALPHA: f64 = 0.20;
const PPR_ITERS: usize = 15;

#[derive(Debug, Clone, Default)]
pub struct PprMapOpts {
    pub diff: bool,
    pub seed: Option<String>,
    pub max_tokens: usize,
}

struct SymNode {
    id: i64,
    kind: String,
    name: String,
    qualname: String,
    file_path: String,
    line_start: i64,
    line_end: i64,
    is_test: bool,
    pagerank: f64,
}

fn load_nodes(conn: &Connection) -> Result<(Vec<SymNode>, HashMap<i64, usize>)> {
    let mut stmt = conn.prepare(
        "SELECT id, kind, name, qualname, file_path, line_start, line_end, is_test, pagerank
         FROM symbols
         WHERE kind != 'module'
         ORDER BY id ASC",
    )?;
    let mut nodes = Vec::new();
    let mut id_to_idx = HashMap::new();
    for row in stmt.query_map([], |r| {
        Ok(SymNode {
            id: r.get(0)?,
            kind: r.get(1)?,
            name: r.get(2)?,
            qualname: r.get(3)?,
            file_path: r.get(4)?,
            line_start: r.get(5)?,
            line_end: r.get(6)?,
            is_test: r.get::<_, i64>(7)? != 0,
            pagerank: r.get(8)?,
        })
    })? {
        let node = row?;
        id_to_idx.insert(node.id, nodes.len());
        nodes.push(node);
    }
    Ok((nodes, id_to_idx))
}

fn load_caller_counts(conn: &Connection, ids: &[i64]) -> Result<HashMap<i64, i64>> {
    let mut counts = HashMap::new();
    if ids.is_empty() {
        return Ok(counts);
    }
    let ph = crate::db::sql_placeholders(ids.len());
    let sql = format!(
        "SELECT dst_id, COUNT(DISTINCT src_id)
         FROM edges WHERE kind = 'calls' AND dst_id IN ({ph}) AND src_id != dst_id
         GROUP BY dst_id"
    );
    let params = id_params(ids);
    let mut stmt = conn.prepare(&sql)?;
    for row in stmt.query_map(rusqlite::params_from_iter(params.iter()), |r| {
        Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?))
    })? {
        let (id, cnt) = row?;
        counts.insert(id, cnt);
    }
    Ok(counts)
}

fn load_signatures(conn: &Connection, ids: &[i64]) -> Result<HashMap<i64, String>> {
    let mut sigs = HashMap::new();
    if ids.is_empty() {
        return Ok(sigs);
    }
    let ph = crate::db::sql_placeholders(ids.len());
    let sql = format!("SELECT id, signature FROM symbols WHERE id IN ({ph})");
    let params = id_params(ids);
    let mut stmt = conn.prepare(&sql)?;
    for row in stmt.query_map(rusqlite::params_from_iter(params.iter()), |r| {
        Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?))
    })? {
        let (id, sig) = row?;
        sigs.insert(id, sig);
    }
    Ok(sigs)
}

fn add_diff_seeds(ctx: &QueryCtx<'_>, nodes: &[SymNode], weights: &mut [f64]) -> Result<bool> {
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

fn add_term_seeds(
    conn: &Connection,
    raw_seed: &str,
    nodes: &[SymNode],
    id_to_idx: &HashMap<i64, usize>,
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
        if lower_parts
            .iter()
            .any(|p| p == &n.name.to_ascii_lowercase() || p == &n.qualname.to_ascii_lowercase())
        {
            weights[idx] += 3.0;
        } else if lower_parts
            .iter()
            .any(|p| p.len() >= 3 && n.file_path.to_ascii_lowercase().contains(p))
        {
            weights[idx] += 1.5;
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
         ORDER BY bm25(symbols_fts) LIMIT 25",
    ) else {
        return;
    };
    if let Ok(rows) = stmt.query_map([expr], |r| r.get::<_, i64>(0)) {
        for id in rows.flatten() {
            if let Some(&idx) = id_to_idx.get(&id) {
                weights[idx] += 1.5;
            }
        }
    };
}

fn run_ppr(
    conn: &Connection,
    nodes: &[SymNode],
    id_to_idx: &HashMap<i64, usize>,
    seed_weights: &[f64],
) -> Result<Vec<f64>> {
    let n = nodes.len();
    let seed_sum: f64 = seed_weights.iter().sum();
    if seed_sum <= 0.0 || n == 0 {
        return Ok(nodes
            .iter()
            .map(|s| s.pagerank * if s.is_test { 0.15 } else { 1.0 })
            .collect());
    }
    let teleport: Vec<f64> = seed_weights.iter().map(|w| w / seed_sum).collect();

    let mut adj: Vec<Vec<(usize, f64)>> = vec![Vec::new(); n];
    let mut out_sum = vec![0.0f64; n];
    let mut estmt = conn.prepare(
        "SELECT src_id, dst_id,
                CASE kind WHEN 'calls' THEN 1.0 WHEN 'inherits' THEN 0.8 WHEN 'type_ref' THEN 0.5 WHEN 'imports' THEN 0.3 ELSE 0.0 END
                * CASE confidence WHEN 'AMBIGUOUS' THEN 0.5 ELSE 1.0 END,
                CASE kind WHEN 'calls' THEN 0.7 WHEN 'inherits' THEN 0.8 WHEN 'type_ref' THEN 0.3 WHEN 'imports' THEN 0.2 ELSE 0.0 END
                * CASE confidence WHEN 'AMBIGUOUS' THEN 0.5 ELSE 1.0 END
         FROM edges WHERE dst_id IS NOT NULL",
    )?;
    for row in estmt.query_map([], |r| {
        Ok((
            r.get::<_, i64>(0)?,
            r.get::<_, i64>(1)?,
            r.get::<_, f64>(2)?,
            r.get::<_, f64>(3)?,
        ))
    })? {
        let (src_id, dst_id, wf, wr) = row?;
        if wf <= 0.0 {
            continue;
        }
        let (Some(&u), Some(&v)) = (id_to_idx.get(&src_id), id_to_idx.get(&dst_id)) else {
            continue;
        };
        if u == v {
            continue;
        }
        adj[u].push((v, wf));
        out_sum[u] += wf;
        adj[v].push((u, wr));
        out_sum[v] += wr;
    }

    let mut pr = teleport.clone();
    let mut next = vec![0.0f64; n];
    for _ in 0..PPR_ITERS {
        let mut dangling = 0.0f64;
        for (i, &os) in out_sum.iter().enumerate() {
            if os <= 0.0 {
                dangling += pr[i];
            }
        }
        for i in 0..n {
            next[i] = (PPR_ALPHA + (1.0 - PPR_ALPHA) * dangling) * teleport[i];
        }
        for (u, targets) in adj.iter().enumerate() {
            let os = out_sum[u];
            if os <= 0.0 {
                continue;
            }
            let contrib = (1.0 - PPR_ALPHA) * (pr[u] / os);
            for &(v, w) in targets {
                next[v] += contrib * w;
            }
        }
        std::mem::swap(&mut pr, &mut next);
    }

    for (i, s) in nodes.iter().enumerate() {
        if s.is_test && seed_weights[i] <= 0.0 {
            pr[i] *= 0.20;
        }
    }
    Ok(pr)
}

fn format_ranked_line(n: &SymNode, sig_raw: &str, callers: i64) -> String {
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
        sanitize(&n.kind),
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
    let exact_file = indexed_file_opt(ctx.conn, &scope)?.is_some();
    if !exact_file && !dir_has_files(ctx.conn, &scope)? {
        return Err(EgError::not_indexed(file_or_dir));
    }

    let (nodes, id_to_idx) = load_nodes(ctx.conn)?;
    let scoped_idxs: Vec<usize> = nodes
        .iter()
        .enumerate()
        .filter(|(_, n)| scope_matches(&n.file_path, &scope, exact_file))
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
            add_diff_seeds(ctx, &nodes, &mut weights)?
        } else {
            false
        };
        if opts.diff && !diff_hit && seed_str.is_empty() {
            return Err(EgError::NoResults("no git diff changes found".to_string()));
        }
        if !seed_str.is_empty() {
            add_term_seeds(ctx.conn, seed_str, &nodes, &id_to_idx, &mut weights);
        }
        run_ppr(ctx.conn, &nodes, &id_to_idx, &weights)?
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
    let top_ids: Vec<i64> = top_idxs.iter().map(|&i| nodes[i].id).collect();
    let sigs = load_signatures(ctx.conn, &top_ids)?;
    let caller_counts = load_caller_counts(ctx.conn, &top_ids)?;

    let mut admitted: Vec<usize> = Vec::new();
    let mut used_files: HashSet<&str> = HashSet::new();
    let mut used_bytes = 96usize;
    for idx in top_idxs {
        let sig = sigs.get(&nodes[idx].id).map(String::as_str).unwrap_or("");
        let cc = caller_counts.get(&nodes[idx].id).copied().unwrap_or(0);
        let line_len = format_ranked_line(&nodes[idx], sig, cc).len() + 1;
        let file_hdr = if used_files.contains(nodes[idx].file_path.as_str()) {
            0
        } else {
            nodes[idx].file_path.len() + 1
        };
        if !admitted.is_empty() && used_bytes + line_len + file_hdr > byte_budget {
            break;
        }
        used_bytes += line_len + file_hdr;
        used_files.insert(nodes[idx].file_path.as_str());
        admitted.push(idx);
    }

    let mut by_file: BTreeMap<&str, Vec<usize>> = BTreeMap::new();
    for &idx in &admitted {
        by_file
            .entry(nodes[idx].file_path.as_str())
            .or_default()
            .push(idx);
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
        idxs.sort_by(|&a, &b| {
            nodes[a]
                .line_start
                .cmp(&nodes[b].line_start)
                .then_with(|| nodes[a].qualname.cmp(&nodes[b].qualname))
        });
        out.push(sanitize(file));
        for idx in idxs {
            let sig = sigs.get(&nodes[idx].id).map(String::as_str).unwrap_or("");
            let cc = caller_counts.get(&nodes[idx].id).copied().unwrap_or(0);
            out.push(format_ranked_line(&nodes[idx], sig, cc));
        }
    }
    let top_files: Vec<String> = displayed_paths.iter().take(5).cloned().collect();
    let top_syms: Vec<String> = admitted
        .iter()
        .take(5)
        .map(|&i| nodes[i].qualname.clone())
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
