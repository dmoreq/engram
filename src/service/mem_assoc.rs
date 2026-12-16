//! Associative 1-hop Memory <-> Graph expansion for `eg mem query`.
//! Expands query-matched and memory-anchored symbols across `calls`/`imports`/
//! `inherits` edges and `co_changes` to surface indirectly related notes.

use std::collections::{BTreeSet, HashMap};

use rusqlite::Connection;

use crate::db::{memory_refs_for_ids, memory_rows_by_ids, sql_placeholders, MemRow};
use crate::error::Result;
use crate::extract::{EdgeKind, SymbolKind};
use crate::memory::MemKind;

fn numbered_ph(count: usize) -> String {
    (1..=count)
        .map(|i| format!("?{i}"))
        .collect::<Vec<_>>()
        .join(",")
}

fn edge_weight(kind: &str) -> f64 {
    match EdgeKind::parse(kind) {
        Some(EdgeKind::Calls) => 1.0,
        Some(EdgeKind::Inherits) => 0.8,
        Some(EdgeKind::Imports) => 0.6,
        _ => 0.0,
    }
}

fn collect_query_seeds(
    idx_conn: &Connection,
    query_tokens: &[String],
    seed_ids: &mut BTreeSet<i64>,
    seed_files: &mut BTreeSet<String>,
) {
    if query_tokens.is_empty() {
        return;
    }
    let fts_terms: Vec<String> = query_tokens
        .iter()
        .take(8)
        .map(|t| format!("\"{}\"*", t.replace('"', "")))
        .collect();
    if let Ok(mut stmt) = idx_conn.prepare(&format!(
        "SELECT s.id, s.file_path
         FROM symbols_fts ft
         JOIN symbols s ON s.id = ft.rowid
         WHERE symbols_fts MATCH ?1 AND s.kind != '{}'
         ORDER BY bm25(symbols_fts), s.qualname
         LIMIT 8",
        SymbolKind::Module.as_str()
    )) {
        if let Ok(rows) = stmt.query_map([fts_terms.join(" OR ")], |r| {
            Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?))
        }) {
            for (id, file) in rows.flatten() {
                seed_ids.insert(id);
                seed_files.insert(file);
            }
        }
    }
    let lower_toks: Vec<String> = query_tokens
        .iter()
        .take(8)
        .map(|t| t.to_ascii_lowercase())
        .collect();
    let ph = numbered_ph(lower_toks.len());
    let sql = format!(
        "SELECT id, file_path FROM symbols
         WHERE LOWER(name) IN ({ph}) OR LOWER(qualname) IN ({ph})
         ORDER BY qualname ASC, file_path ASC, line_start ASC
         LIMIT 8"
    );
    if let Ok(mut stmt) = idx_conn.prepare(&sql) {
        let params: Vec<rusqlite::types::Value> = lower_toks.into_iter().map(Into::into).collect();
        if let Ok(rows) = stmt.query_map(rusqlite::params_from_iter(params.iter()), |r| {
            Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?))
        }) {
            for (id, file) in rows.flatten() {
                seed_ids.insert(id);
                seed_files.insert(file);
            }
        }
    }
}

fn collect_memory_ref_seeds(
    mem_conn: &Connection,
    idx_conn: &Connection,
    existing_by_id: &HashMap<i64, MemRow>,
    seed_ids: &mut BTreeSet<i64>,
    seed_files: &mut BTreeSet<String>,
) {
    let mut mem_ids: Vec<i64> = existing_by_id.keys().copied().collect();
    mem_ids.sort_unstable();
    mem_ids.truncate(5);
    if mem_ids.is_empty() {
        return;
    }
    let Ok(refs_map) = memory_refs_for_ids(mem_conn, &mem_ids) else {
        return;
    };
    let mut sym_names = Vec::new();
    for recs in refs_map.values() {
        for rec in recs {
            if !rec.file_path.is_empty() {
                seed_files.insert(rec.file_path.clone());
            }
            if !rec.symbol_name.is_empty() {
                sym_names.push(rec.symbol_name.clone());
            }
        }
    }
    sym_names.sort();
    sym_names.dedup();
    sym_names.truncate(12);
    if sym_names.is_empty() {
        return;
    }
    let ph = numbered_ph(sym_names.len());
    let sql = format!(
        "SELECT id, file_path FROM symbols
         WHERE qualname IN ({ph}) OR name IN ({ph})
         ORDER BY qualname ASC, file_path ASC, line_start ASC
         LIMIT 12"
    );
    if let Ok(mut stmt) = idx_conn.prepare(&sql) {
        let params: Vec<rusqlite::types::Value> = sym_names.into_iter().map(Into::into).collect();
        if let Ok(rows) = stmt.query_map(rusqlite::params_from_iter(params.iter()), |r| {
            Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?))
        }) {
            for (id, file) in rows.flatten() {
                seed_ids.insert(id);
                seed_files.insert(file);
            }
        }
    }
}

fn expand_neighbors(
    idx_conn: &Connection,
    seed_ids: &[i64],
    seed_files: &[String],
) -> (HashMap<String, f64>, HashMap<String, f64>) {
    let mut sym_weights: HashMap<String, f64> = HashMap::new();
    let mut file_weights: HashMap<String, f64> = HashMap::new();
    if !seed_ids.is_empty() {
        let ph = numbered_ph(seed_ids.len());
        let sql = format!(
            "SELECT n.qualname, n.name, e.kind
             FROM edges e
             JOIN symbols n ON n.id = CASE WHEN e.src_id IN ({ph}) THEN e.dst_id ELSE e.src_id END
             WHERE e.kind IN ('calls', 'imports', 'inherits') AND e.dst_id IS NOT NULL
               AND (e.src_id IN ({ph}) OR e.dst_id IN ({ph}))
               AND n.id NOT IN ({ph})
             ORDER BY n.pagerank DESC, n.qualname ASC
             LIMIT 24"
        );
        if let Ok(mut stmt) = idx_conn.prepare(&sql) {
            let params: Vec<rusqlite::types::Value> = seed_ids
                .iter()
                .copied()
                .map(rusqlite::types::Value::Integer)
                .collect();
            if let Ok(rows) = stmt.query_map(rusqlite::params_from_iter(params.iter()), |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                ))
            }) {
                for (qn, name, kind) in rows.flatten() {
                    let w = edge_weight(&kind);
                    if w <= 0.0 {
                        continue;
                    }
                    sym_weights
                        .entry(qn)
                        .and_modify(|v| *v = v.max(w))
                        .or_insert(w);
                    if !name.is_empty() {
                        sym_weights
                            .entry(name)
                            .and_modify(|v| *v = v.max(w))
                            .or_insert(w);
                    }
                }
            }
        }
    }
    if !seed_files.is_empty() {
        let ph = sql_placeholders(seed_files.len());
        let sql = format!(
            "SELECT dst_path, prob FROM co_changes
             WHERE src_path IN ({ph}) AND prob >= 0.50
             ORDER BY prob DESC, dst_path ASC
             LIMIT 10"
        );
        if let Ok(mut stmt) = idx_conn.prepare(&sql) {
            let params: Vec<rusqlite::types::Value> =
                seed_files.iter().cloned().map(Into::into).collect();
            if let Ok(rows) = stmt.query_map(rusqlite::params_from_iter(params.iter()), |r| {
                Ok((r.get::<_, String>(0)?, r.get::<_, f64>(1)?))
            }) {
                for (dst, prob) in rows.flatten() {
                    file_weights
                        .entry(dst)
                        .and_modify(|v| *v = v.max(prob))
                        .or_insert(prob);
                }
            }
        }
    }
    (sym_weights, file_weights)
}

/// Find active local memories anchored on 1-hop graph neighbors (`calls`,
/// `imports`, `inherits`, `co_changes`) of the query seeds, returning
/// `memory_id -> (Option<MemRow>, graph_boost)`.
pub(super) fn associative_graph_candidates(
    mem_conn: &Connection,
    idx_conn: &Connection,
    query_tokens: &[String],
    existing_by_id: &HashMap<i64, MemRow>,
    kind_filter: Option<MemKind>,
) -> Result<(Vec<MemRow>, HashMap<i64, f64>)> {
    let mut seed_ids_set = BTreeSet::new();
    let mut seed_files_set = BTreeSet::new();
    collect_query_seeds(
        idx_conn,
        query_tokens,
        &mut seed_ids_set,
        &mut seed_files_set,
    );
    collect_memory_ref_seeds(
        mem_conn,
        idx_conn,
        existing_by_id,
        &mut seed_ids_set,
        &mut seed_files_set,
    );
    let seed_ids: Vec<i64> = seed_ids_set.into_iter().take(12).collect();
    let seed_files: Vec<String> = seed_files_set.into_iter().take(12).collect();
    if seed_ids.is_empty() && seed_files.is_empty() {
        return Ok((Vec::new(), HashMap::new()));
    }
    let (sym_weights, file_weights) = expand_neighbors(idx_conn, &seed_ids, &seed_files);
    if sym_weights.is_empty() && file_weights.is_empty() {
        return Ok((Vec::new(), HashMap::new()));
    }

    let mut values: Vec<rusqlite::types::Value> = Vec::new();
    let mut preds = Vec::new();
    if !sym_weights.is_empty() {
        let mut ph = Vec::with_capacity(sym_weights.len());
        for sym in sym_weights.keys() {
            values.push(sym.clone().into());
            ph.push(format!("?{}", values.len()));
        }
        preds.push(format!("r.symbol_name IN ({})", ph.join(",")));
    }
    if !file_weights.is_empty() {
        let mut ph = Vec::with_capacity(file_weights.len());
        for file in file_weights.keys() {
            values.push(file.clone().into());
            ph.push(format!("?{}", values.len()));
        }
        preds.push(format!(
            "(r.symbol_name = '' AND r.file_path IN ({}))",
            ph.join(",")
        ));
    }
    let kind_clause = match kind_filter {
        Some(k) => {
            values.push(k.as_str().to_string().into());
            format!("m.kind = ?{}", values.len())
        }
        None => "m.kind IN ('gotcha', 'decision', 'fact', 'procedure')".to_string(),
    };
    let sql = format!(
        "SELECT m.id, r.symbol_name, r.file_path
         FROM memories m
         JOIN memory_refs r ON m.id = r.memory_id
         WHERE m.key NOT LIKE 'reuse-allow/%'
           AND {kind_clause}
           AND ({})
         ORDER BY m.updated_at DESC, m.key ASC
         LIMIT 48",
        preds.join(" OR ")
    );
    let Ok(mut stmt) = mem_conn.prepare(&sql) else {
        return Ok((Vec::new(), HashMap::new()));
    };
    let Ok(rows) = stmt.query_map(rusqlite::params_from_iter(values.iter()), |r| {
        Ok((
            r.get::<_, i64>(0)?,
            r.get::<_, String>(1)?,
            r.get::<_, String>(2)?,
        ))
    }) else {
        return Ok((Vec::new(), HashMap::new()));
    };
    let mut boosts: HashMap<i64, f64> = HashMap::new();
    for (id, sym, file) in rows.flatten() {
        let sym_b = sym_weights.get(&sym).map_or(0.0, |w| 0.20 * w);
        let file_b = if sym.is_empty() {
            file_weights.get(&file).map_or(0.0, |p| 0.16 * p)
        } else {
            0.0
        };
        let b = sym_b.max(file_b).clamp(0.0, 0.20);
        if b > 0.0 {
            boosts
                .entry(id)
                .and_modify(|cur| *cur = cur.max(b))
                .or_insert(b);
        }
    }
    let fetch_ids: Vec<i64> = boosts
        .keys()
        .copied()
        .filter(|id| !existing_by_id.contains_key(id))
        .collect();
    let new_rows = memory_rows_by_ids(mem_conn, &fetch_ids)?;
    Ok((new_rows, boosts))
}
