//! SQL loaders for D5 semantic clone detection.

use std::collections::{HashMap, HashSet};

use rusqlite::Connection;

use super::super::super::guards::language_family_for;
use super::super::super::judge::registry::language_name;
use super::super::super::judge::{is_embeddable_span, JudgeSession};
use super::super::super::target::{path_matches, ResolvedScope};
use super::super::super::Result;
use super::{EmbeddedSymbol, TargetSymbol, MAX_D5_TARGETS};

pub(super) fn load_caller_counts(conn: &Connection) -> HashMap<i64, i64> {
    let Ok(mut stmt) = conn.prepare(
        "SELECT e.dst_id, COUNT(DISTINCT e.src_id)
         FROM edges e
         JOIN symbols src ON src.id = e.src_id
         WHERE e.dst_id IS NOT NULL
           AND e.kind = 'calls'
           AND e.src_id != e.dst_id
           AND src.is_test = 0
         GROUP BY e.dst_id",
    ) else {
        return HashMap::new();
    };
    let Ok(rows) = stmt.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?))) else {
        return HashMap::new();
    };
    rows.flatten().collect()
}

pub(super) fn load_embedded(
    conn: &Connection,
    targets: &[TargetSymbol],
    caller_counts: &HashMap<i64, i64>,
) -> Result<Vec<EmbeddedSymbol>> {
    let mut lang_stamps: Vec<(&str, &str)> = targets
        .iter()
        .map(|t| (t.lang_name.as_str(), t.model_stamp.as_str()))
        .collect();
    lang_stamps.sort_unstable();
    lang_stamps.dedup();
    let mut stmt = conn.prepare(
        "SELECT s.id, s.qualname, s.file_id, s.file_path, s.line_start, s.line_end,
                s.signature, s.pagerank, se.lang, se.model_stamp, se.body_hash, se.vec
         FROM symbol_embeddings se
         JOIN symbols s ON s.id = se.symbol_id
         WHERE s.is_test = 0 AND se.lang = ?1 AND se.model_stamp = ?2
           AND se.dim > 0 AND se.dim <= 4096 AND length(se.vec) = se.dim * 2",
    )?;
    let mut out = Vec::new();
    for (lang, stamp) in lang_stamps {
        let rows = stmt.query_map([lang, stamp], |r| {
            let id: i64 = r.get(0)?;
            let pagerank: f64 = r.get(7)?;
            Ok(EmbeddedSymbol {
                id,
                qualname: r.get(1)?,
                file_id: r.get(2)?,
                file_path: r.get(3)?,
                line_start: r.get(4)?,
                line_end: r.get(5)?,
                signature: r.get(6)?,
                inbound_callers: caller_counts.get(&id).copied().unwrap_or(0),
                pagerank_q: (pagerank * 1000.0).round() as i64,
                lang: r.get(8)?,
                model_stamp: r.get(9)?,
                body_hash: r.get(10)?,
                vec: r.get(11)?,
            })
        })?;
        for row in rows {
            out.push(row?);
        }
    }
    Ok(out)
}

pub(super) fn load_target_call_pairs(
    conn: &Connection,
    targets: &[TargetSymbol],
) -> HashSet<(i64, i64)> {
    let ids: Vec<i64> = targets.iter().map(|t| t.id).collect();
    load_call_pairs_for_ids(conn, &ids)
}

pub(super) fn load_call_pairs_for_ids(conn: &Connection, ids: &[i64]) -> HashSet<(i64, i64)> {
    let mut pairs = HashSet::new();
    let _ = crate::db::for_each_chunk(conn, ids, |conn, placeholders, chunk| {
        let params: Vec<rusqlite::types::Value> = chunk
            .iter()
            .map(|&id| rusqlite::types::Value::Integer(id))
            .collect();
        for col in ["src_id", "dst_id"] {
            let sql = format!(
                "SELECT src_id, dst_id FROM edges
                 WHERE kind = 'calls' AND dst_id IS NOT NULL AND {col} IN ({placeholders})"
            );
            let mut stmt = conn.prepare(&sql)?;
            let rows = stmt.query_map(rusqlite::params_from_iter(params.iter()), |r| {
                Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?))
            })?;
            for pair in rows.flatten() {
                pairs.insert(pair);
            }
        }
        Ok(())
    });
    pairs
}

struct RawTargetRow {
    id: i64,
    name: String,
    qualname: String,
    file_id: i64,
    file_path: String,
    line_start: i64,
    line_end: i64,
    signature: String,
    ast_flags: u32,
    pagerank: f64,
}

pub(super) fn load_targets(
    conn: &Connection,
    scope: &ResolvedScope,
    sess: &JudgeSession,
    surviving_targets: &HashSet<(&str, &str)>,
    caller_counts: &HashMap<i64, i64>,
) -> (Vec<TargetSymbol>, Option<(usize, usize)>) {
    let Ok(mut stmt) = conn.prepare(
        "SELECT s.id, s.name, s.qualname, s.file_id, s.file_path, s.line_start, s.line_end,
                s.signature, s.ast_flags, s.pagerank
         FROM symbols s
         WHERE s.is_test = 0 AND s.kind IN ('function', 'method')",
    ) else {
        return (Vec::new(), None);
    };
    let Ok(rows) = stmt.query_map([], |r| {
        Ok(RawTargetRow {
            id: r.get(0)?,
            name: r.get(1)?,
            qualname: r.get(2)?,
            file_id: r.get(3)?,
            file_path: r.get(4)?,
            line_start: r.get(5)?,
            line_end: r.get(6)?,
            signature: r.get(7)?,
            ast_flags: r.get(8)?,
            pagerank: r.get(9)?,
        })
    }) else {
        return (Vec::new(), None);
    };
    let mut out: Vec<TargetSymbol> = rows
        .flatten()
        .filter_map(|row| build_target_symbol(row, scope, sess, surviving_targets, caller_counts))
        .collect();
    sort_and_cap_targets(&mut out, scope.is_scoped())
}

fn build_target_symbol(
    row: RawTargetRow,
    scope: &ResolvedScope,
    sess: &JudgeSession,
    surviving_targets: &HashSet<(&str, &str)>,
    caller_counts: &HashMap<i64, i64>,
) -> Option<TargetSymbol> {
    if !is_embeddable_span(row.line_start, row.line_end)
        || surviving_targets.contains(&(row.qualname.as_str(), row.file_path.as_str()))
    {
        return None;
    }
    if scope
        .target_names()
        .is_some_and(|n| !n.contains(&row.qualname) && !n.contains(&row.name))
    {
        return None;
    }
    if scope
        .path_filter()
        .is_some_and(|p| !path_matches(&row.file_path, p))
    {
        return None;
    }
    let lf = language_family_for(&row.file_path, row.ast_flags);
    let lang_name = language_name(lf)?;
    let spec = sess.registry().get(lf)?;
    Some(TargetSymbol {
        id: row.id,
        qualname: row.qualname,
        file_id: row.file_id,
        file_path: row.file_path,
        line_start: row.line_start,
        line_end: row.line_end,
        signature: row.signature,
        inbound_callers: caller_counts.get(&row.id).copied().unwrap_or(0),
        pagerank_q: (row.pagerank * 1000.0).round() as i64,
        lang_family: lf,
        lang_name: lang_name.to_string(),
        model_stamp: spec.model_stamp.clone(),
        threshold: spec.threshold,
    })
}

fn sort_and_cap_targets(
    out: &mut Vec<TargetSymbol>,
    scoped: bool,
) -> (Vec<TargetSymbol>, Option<(usize, usize)>) {
    out.sort_by(|a, b| {
        (b.line_end - b.line_start)
            .cmp(&(a.line_end - a.line_start))
            .then_with(|| a.qualname.cmp(&b.qualname))
            .then_with(|| a.file_path.cmp(&b.file_path))
            .then_with(|| a.line_start.cmp(&b.line_start))
    });
    let truncated = if !scoped && out.len() > MAX_D5_TARGETS {
        let total = out.len();
        out.truncate(MAX_D5_TARGETS);
        Some((MAX_D5_TARGETS, total))
    } else {
        None
    };
    (std::mem::take(out), truncated)
}

pub(super) fn load_direct_callers_map(conn: &Connection) -> HashMap<i64, HashSet<i64>> {
    let mut map: HashMap<i64, HashSet<i64>> = HashMap::new();
    let Ok(mut stmt) = conn.prepare(
        "SELECT src_id, dst_id FROM edges
         WHERE kind = 'calls' AND dst_id IS NOT NULL AND src_id != dst_id",
    ) else {
        return map;
    };
    let Ok(rows) = stmt.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?))) else {
        return map;
    };
    for (src_id, dst_id) in rows.flatten() {
        map.entry(dst_id).or_default().insert(src_id);
    }
    map
}
