//! Multi-seed heterogeneous ego-graph helpers for `eg context`: direct/2-hop
//! call, inheritance, and type_ref bridges, shared caller/callee motifs, and
//! top-ranked 2-hop neighborhood hubs (`--hops 2`).

use std::collections::HashSet;

use super::*;

const BRIDGE_CAP: usize = 12;

fn push_unique_bridge(
    bridges: &mut Vec<String>,
    seen_pairs: &mut HashSet<(String, String)>,
    a: &str,
    b: &str,
    line: String,
) -> bool {
    if bridges.len() >= BRIDGE_CAP {
        return false;
    }
    if seen_pairs.insert((a.to_string(), b.to_string())) {
        bridges.push(line);
    }
    bridges.len() < BRIDGE_CAP
}

/// Find heterogeneous 1-hop (`A -[kind]-> B`), 2-hop (`A -> M -> B`), shared
/// orchestrator (`A <- M -> B`), and shared dependency/type (`A -> M <- B`)
/// bridges connecting distinct symbols in `seed_ids`. Deterministic, capped at 12 lines.
pub(super) fn find_seed_bridges(conn: &Connection, seed_ids: &[i64]) -> Result<Vec<String>> {
    if seed_ids.len() < 2 {
        return Ok(Vec::new());
    }
    let ph = crate::db::sql_placeholders(seed_ids.len());
    let mut params: Vec<rusqlite::types::Value> = id_params(seed_ids);
    params.extend(id_params(seed_ids));

    let mut bridges: Vec<String> = Vec::new();
    let mut seen_pairs: HashSet<(String, String)> = HashSet::new();

    // 1. Direct heterogeneous 1-hop bridges: A -[calls|inherits|type_ref]-> B
    let direct_sql = format!(
        "SELECT DISTINCT s1.qualname, e.kind, s2.qualname
         FROM edges e
         JOIN symbols s1 ON s1.id = e.src_id
         JOIN symbols s2 ON s2.id = e.dst_id
         WHERE e.kind IN ('calls', 'inherits', 'type_ref')
           AND e.src_id IN ({ph}) AND e.dst_id IN ({ph})
           AND e.src_id != e.dst_id
         ORDER BY s1.qualname, e.kind, s2.qualname
         LIMIT 12"
    );
    {
        let mut stmt = conn.prepare(&direct_sql)?;
        for row in stmt.query_map(rusqlite::params_from_iter(params.iter()), |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
            ))
        })? {
            let (a, kind, b) = row?;
            let line = if kind == "calls" {
                format!("  {} -> {}", sanitize(&a), sanitize(&b))
            } else {
                format!("  {} -[{kind}]-> {}", sanitize(&a), sanitize(&b))
            };
            if !push_unique_bridge(&mut bridges, &mut seen_pairs, &a, &b, line) {
                return Ok(bridges);
            }
        }
    }

    // 2. Directed 2-hop bridges: A -[k1]-> M -[k2]-> B
    let two_hop_sql = format!(
        "SELECT DISTINCT s1.qualname, sm.qualname, s2.qualname
         FROM edges e1
         JOIN edges e2 ON e2.src_id = e1.dst_id AND e2.kind IN ('calls', 'inherits', 'type_ref')
         JOIN symbols s1 ON s1.id = e1.src_id
         JOIN symbols sm ON sm.id = e1.dst_id
         JOIN symbols s2 ON s2.id = e2.dst_id
         WHERE e1.kind IN ('calls', 'inherits', 'type_ref')
           AND e1.src_id IN ({ph}) AND e2.dst_id IN ({ph})
           AND e1.src_id != e2.dst_id AND e1.dst_id != e1.src_id AND e1.dst_id != e2.dst_id
         ORDER BY s1.qualname, sm.qualname, s2.qualname
         LIMIT 24"
    );
    {
        let mut stmt = conn.prepare(&two_hop_sql)?;
        for row in stmt.query_map(rusqlite::params_from_iter(params.iter()), |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
            ))
        })? {
            let (a, m, b) = row?;
            let line = format!("  {} -> {} -> {}", sanitize(&a), sanitize(&m), sanitize(&b));
            if !push_unique_bridge(&mut bridges, &mut seen_pairs, &a, &b, line) {
                return Ok(bridges);
            }
        }
    }

    // 3. Shared orchestrator (common caller): A <-[calls]- M -[calls]-> B
    let shared_caller_sql = format!(
        "SELECT DISTINCT s1.qualname, sm.qualname, s2.qualname
         FROM edges e1
         JOIN edges e2 ON e2.src_id = e1.src_id AND e2.kind = 'calls'
         JOIN symbols s1 ON s1.id = e1.dst_id
         JOIN symbols sm ON sm.id = e1.src_id
         JOIN symbols s2 ON s2.id = e2.dst_id
         WHERE e1.kind = 'calls'
           AND e1.dst_id IN ({ph}) AND e2.dst_id IN ({ph})
           AND e1.dst_id < e2.dst_id AND e1.src_id != e1.dst_id AND e1.src_id != e2.dst_id
         ORDER BY s1.qualname, sm.qualname, s2.qualname
         LIMIT 16"
    );
    {
        let mut stmt = conn.prepare(&shared_caller_sql)?;
        for row in stmt.query_map(rusqlite::params_from_iter(params.iter()), |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
            ))
        })? {
            let (a, m, b) = row?;
            let line = format!("  {} <- {} -> {}", sanitize(&a), sanitize(&m), sanitize(&b));
            if !push_unique_bridge(&mut bridges, &mut seen_pairs, &a, &b, line) {
                return Ok(bridges);
            }
        }
    }

    // 4. Shared dependency/type: A -[calls|type_ref]-> M <-[calls|type_ref]- B
    let shared_dep_sql = format!(
        "SELECT DISTINCT s1.qualname, sm.qualname, s2.qualname
         FROM edges e1
         JOIN edges e2 ON e2.dst_id = e1.dst_id AND e2.kind IN ('calls', 'type_ref')
         JOIN symbols s1 ON s1.id = e1.src_id
         JOIN symbols sm ON sm.id = e1.dst_id
         JOIN symbols s2 ON s2.id = e2.src_id
         WHERE e1.kind IN ('calls', 'type_ref')
           AND e1.src_id IN ({ph}) AND e2.src_id IN ({ph})
           AND e1.src_id < e2.src_id AND e1.dst_id != e1.src_id AND e1.dst_id != e2.src_id
         ORDER BY s1.qualname, sm.qualname, s2.qualname
         LIMIT 16"
    );
    let mut stmt = conn.prepare(&shared_dep_sql)?;
    for row in stmt.query_map(rusqlite::params_from_iter(params.iter()), |r| {
        Ok((
            r.get::<_, String>(0)?,
            r.get::<_, String>(1)?,
            r.get::<_, String>(2)?,
        ))
    })? {
        let (a, m, b) = row?;
        let line = format!("  {} -> {} <- {}", sanitize(&a), sanitize(&m), sanitize(&b));
        if !push_unique_bridge(&mut bridges, &mut seen_pairs, &a, &b, line) {
            break;
        }
    }
    Ok(bridges)
}

/// Top 2-hop heterogeneous hubs (`calls`, `inherits`, `type_ref`) around
/// `seed_ids` not already in `exclude_qns`, ranked by Adamic-Adar degree-damped
/// seed affinity with production-over-test weighting.
pub(super) fn find_two_hop_hubs(
    ctx: &QueryCtx<'_>,
    seed_ids: &[i64],
    exclude_qns: &HashSet<String>,
    limit: usize,
) -> Result<Vec<String>> {
    use crate::extract::{EdgeKind, SymbolKind};
    use crate::query::graph_csr::CsrGraph;

    if seed_ids.is_empty() || limit == 0 {
        return Ok(Vec::new());
    }
    let cap = limit.min(10);
    let csr = CsrGraph::load_cached(ctx.root, ctx.conn)?;
    let is_het =
        |k: EdgeKind| matches!(k, EdgeKind::Calls | EdgeKind::Inherits | EdgeKind::TypeRef);

    let seed_set: std::collections::BTreeSet<usize> = seed_ids
        .iter()
        .filter_map(|id| csr.id_to_idx.get(id).copied().map(|u| u as usize))
        .collect();
    if seed_set.is_empty() {
        return Ok(Vec::new());
    }

    let mut hop1: std::collections::BTreeMap<usize, &'static str> =
        std::collections::BTreeMap::new();
    for &s_idx in &seed_set {
        for e in csr.out_of(s_idx).iter().chain(csr.in_of(s_idx).iter()) {
            if !is_het(e.kind) {
                continue;
            }
            let m = e.peer as usize;
            if !seed_set.contains(&m) {
                hop1.entry(m).or_insert(e.kind.as_str());
            }
        }
    }

    let mut scores: std::collections::BTreeMap<usize, (f64, &'static str)> =
        std::collections::BTreeMap::new();
    for (&m, &via) in &hop1 {
        let mid_deg = csr.out_of(m).len() + csr.in_of(m).len();
        let aa = 1.0 / (2.0 + mid_deg as f64).ln();
        let m_node = &csr.nodes[m];
        for e in csr.out_of(m).iter().chain(csr.in_of(m).iter()) {
            if !is_het(e.kind) {
                continue;
            }
            let v = e.peer as usize;
            let vn = &csr.nodes[v];
            if vn.kind == SymbolKind::Module
                || seed_set.contains(&v)
                || hop1.contains_key(&v)
                || exclude_qns.contains(&vn.qualname)
            {
                continue;
            }
            let bonus = if vn.file_idx == m_node.file_idx {
                1.25
            } else {
                1.0
            };
            let entry = scores.entry(v).or_insert((0.0, via));
            entry.0 += aa * bonus;
        }
    }

    let mut ranked: Vec<(usize, f64, &'static str)> = scores
        .into_iter()
        .map(|(v, (sc, via))| {
            let pen = if csr.nodes[v].is_test { 0.15 } else { 1.0 };
            (v, sc * pen, via)
        })
        .collect();
    ranked.sort_by(|a, b| {
        b.1.total_cmp(&a.1)
            .then_with(|| csr.nodes[a.0].is_test.cmp(&csr.nodes[b.0].is_test))
            .then_with(|| csr.nodes[a.0].qualname.cmp(&csr.nodes[b.0].qualname))
            .then_with(|| csr.nodes[a.0].file_path.cmp(&csr.nodes[b.0].file_path))
            .then_with(|| csr.nodes[a.0].line_start.cmp(&csr.nodes[b.0].line_start))
    });
    ranked.truncate(cap);

    let out = ranked
        .into_iter()
        .map(|(v, _, via)| {
            let n = &csr.nodes[v];
            let callers = csr
                .in_of(v)
                .iter()
                .filter(|e| e.kind == EdgeKind::Calls)
                .map(|e| e.peer)
                .collect::<HashSet<u32>>()
                .len();
            format!(
                "  {}:{} {} {} [callers={callers}] [via={via}]",
                sanitize(&n.file_path),
                n.line_start,
                sanitize(n.kind.as_str()),
                sanitize(&n.qualname),
            )
        })
        .collect();
    Ok(out)
}

/// Direct `type_ref` and `inherits` neighbors of `seed_ids` not already in `exclude_qns`.
pub(super) fn find_related_types(
    conn: &Connection,
    seed_ids: &[i64],
    exclude_qns: &HashSet<String>,
    limit: usize,
) -> Result<Vec<String>> {
    if seed_ids.is_empty() || limit == 0 {
        return Ok(Vec::new());
    }
    let cap = limit.min(10);
    let ph = crate::db::sql_placeholders(seed_ids.len());
    let params = id_params(seed_ids);
    let mut all_params = Vec::with_capacity(params.len() * 3);
    all_params.extend(params.clone());
    all_params.extend(params.clone());
    all_params.extend(params);

    let sql = format!(
        "SELECT DISTINCT s.file_path, s.line_start, s.kind, s.qualname, e.kind
         FROM edges e
         JOIN symbols s ON s.id = CASE WHEN e.src_id IN ({ph}) THEN e.dst_id ELSE e.src_id END
         WHERE e.kind IN ('type_ref', 'inherits')
           AND (e.src_id IN ({ph}) OR e.dst_id IN ({ph}))
           AND e.dst_id IS NOT NULL
           AND s.kind != 'module'
         ORDER BY s.pagerank DESC, s.qualname ASC, s.file_path ASC, s.line_start ASC
         LIMIT 50"
    );
    let mut stmt = conn.prepare(&sql)?;
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for row in stmt.query_map(rusqlite::params_from_iter(all_params.iter()), |r| {
        Ok((
            r.get::<_, String>(0)?,
            r.get::<_, i64>(1)?,
            r.get::<_, String>(2)?,
            r.get::<_, String>(3)?,
            r.get::<_, String>(4)?,
        ))
    })? {
        let (path, line, kind, qn, edge_kind) = row?;
        if exclude_qns.contains(&qn) || !seen.insert(qn.clone()) {
            continue;
        }
        out.push(format!(
            "  {}:{} {} {} [{edge_kind}]",
            sanitize(&path),
            line,
            sanitize(&kind),
            sanitize(&qn),
        ));
        if out.len() >= cap {
            break;
        }
    }
    Ok(out)
}
