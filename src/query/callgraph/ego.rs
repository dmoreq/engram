//! Multi-seed ego-graph helpers for `eg context`: direct/2-hop call bridges
//! between queried symbols and top-ranked 2-hop neighborhood hubs (`--hops 2`).

use std::collections::{HashMap, HashSet};

use super::*;

/// Find 1-hop (`A -> B`) and 2-hop (`A -> M -> B`) call paths connecting
/// distinct symbols in `seed_ids`. Deterministic, capped at 10 lines.
pub(super) fn find_seed_bridges(conn: &Connection, seed_ids: &[i64]) -> Result<Vec<String>> {
    if seed_ids.len() < 2 {
        return Ok(Vec::new());
    }
    let ph = crate::db::sql_placeholders(seed_ids.len());
    let mut params: Vec<rusqlite::types::Value> = id_params(seed_ids);
    params.extend(id_params(seed_ids));

    // Direct 1-hop bridges: A -> B
    let direct_sql = format!(
        "SELECT DISTINCT s1.qualname, s2.qualname
         FROM edges e
         JOIN symbols s1 ON s1.id = e.src_id
         JOIN symbols s2 ON s2.id = e.dst_id
         WHERE e.kind = 'calls' AND e.src_id IN ({ph}) AND e.dst_id IN ({ph})
           AND e.src_id != e.dst_id
         ORDER BY s1.qualname, s2.qualname
         LIMIT 10"
    );
    let mut bridges: Vec<String> = Vec::new();
    let mut direct_pairs: HashSet<(String, String)> = HashSet::new();
    {
        let mut stmt = conn.prepare(&direct_sql)?;
        for row in stmt.query_map(rusqlite::params_from_iter(params.iter()), |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
        })? {
            let (a, b) = row?;
            direct_pairs.insert((a.clone(), b.clone()));
            bridges.push(format!("  {} -> {}", sanitize(&a), sanitize(&b)));
        }
    }

    if bridges.len() >= 10 {
        return Ok(bridges);
    }

    // 2-hop bridges: A -> M -> B (only when no direct A -> B already recorded)
    let two_hop_sql = format!(
        "SELECT DISTINCT s1.qualname, sm.qualname, s2.qualname
         FROM edges e1
         JOIN edges e2 ON e2.src_id = e1.dst_id AND e2.kind = 'calls'
         JOIN symbols s1 ON s1.id = e1.src_id
         JOIN symbols sm ON sm.id = e1.dst_id
         JOIN symbols s2 ON s2.id = e2.dst_id
         WHERE e1.kind = 'calls' AND e1.src_id IN ({ph}) AND e2.dst_id IN ({ph})
           AND e1.src_id != e2.dst_id AND e1.dst_id != e1.src_id AND e1.dst_id != e2.dst_id
         ORDER BY s1.qualname, sm.qualname, s2.qualname
         LIMIT 20"
    );
    let mut stmt = conn.prepare(&two_hop_sql)?;
    for row in stmt.query_map(rusqlite::params_from_iter(params.iter()), |r| {
        Ok((
            r.get::<_, String>(0)?,
            r.get::<_, String>(1)?,
            r.get::<_, String>(2)?,
        ))
    })? {
        let (a, m, b) = row?;
        if direct_pairs.contains(&(a.clone(), b.clone())) {
            continue;
        }
        bridges.push(format!(
            "  {} -> {} -> {}",
            sanitize(&a),
            sanitize(&m),
            sanitize(&b)
        ));
        if bridges.len() >= 10 {
            break;
        }
    }
    Ok(bridges)
}

/// Top 2-hop caller/callee hubs around `seed_ids` not already in `exclude_qns`,
/// ranked by `s.pagerank DESC, s.qualname ASC`.
pub(super) fn find_two_hop_hubs(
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
    let sql = format!(
        "WITH hop1 AS (
             SELECT DISTINCT e.src_id AS id FROM edges e WHERE e.kind = 'calls' AND e.dst_id IN ({ph})
             UNION
             SELECT DISTINCT e.dst_id AS id FROM edges e WHERE e.kind = 'calls' AND e.src_id IN ({ph}) AND e.dst_id IS NOT NULL
         ),
         hop2 AS (
             SELECT DISTINCT e.src_id AS id FROM edges e JOIN hop1 h ON e.dst_id = h.id WHERE e.kind = 'calls'
             UNION
             SELECT DISTINCT e.dst_id AS id FROM edges e JOIN hop1 h ON e.src_id = h.id WHERE e.kind = 'calls' AND e.dst_id IS NOT NULL
         )
         SELECT s.file_path, s.line_start, s.kind, s.qualname, {} AS callers, s.pagerank
         FROM hop2 h
         JOIN symbols s ON s.id = h.id
         WHERE s.kind != 'module' AND s.id NOT IN ({ph})
         ORDER BY s.pagerank DESC, callers DESC, s.qualname ASC, s.file_path ASC, s.line_start ASC
         LIMIT 200",
        db::CALLER_COUNT_SQL
    );
    let mut all_params = Vec::with_capacity(params.len() * 3);
    all_params.extend(params.clone());
    all_params.extend(params.clone());
    all_params.extend(params);

    let mut stmt = conn.prepare(&sql)?;
    let mut seen: HashMap<String, ()> = HashMap::new();
    let mut out = Vec::new();
    for row in stmt.query_map(rusqlite::params_from_iter(all_params.iter()), |r| {
        Ok((
            r.get::<_, String>(0)?,
            r.get::<_, i64>(1)?,
            r.get::<_, String>(2)?,
            r.get::<_, String>(3)?,
            r.get::<_, i64>(4)?,
        ))
    })? {
        let (path, line, kind, qn, callers) = row?;
        if exclude_qns.contains(&qn) || seen.insert(qn.clone(), ()).is_some() {
            continue;
        }
        out.push(format!(
            "  {}:{} {} {} [callers={callers}]",
            sanitize(&path),
            line,
            sanitize(&kind),
            sanitize(&qn)
        ));
        if out.len() >= cap {
            break;
        }
    }
    Ok(out)
}
