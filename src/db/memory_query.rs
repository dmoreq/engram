//! Memory read paths: current-row filtering, FTS candidates, id/key
//! lookups, get/delete, anchored lookups, and ref records.

use super::*;
use rusqlite::OptionalExtension;

/// Filter bundle shared by the memory read paths.
pub struct MemFilter {
    pub kind: Option<crate::memory::MemKind>,
    pub now: i64,
}

/// Row predicate matching `memory_current_rows`.
pub(crate) fn memory_row_is_current(row: &MemRow, filter: &MemFilter) -> bool {
    if let Some(k) = filter.kind {
        if row.kind != k.as_str() {
            return false;
        }
    }
    true
}

/// All rows matching `filter`, ordered by `updated_at DESC, key ASC`.
pub fn memory_current_rows(
    conn: &Connection,
    filter: &MemFilter,
    limit: Option<usize>,
) -> Result<Vec<MemRow>> {
    memory_current_rows_with_refs(conn, filter, limit, false)
}

pub fn memory_current_rows_with_refs(
    conn: &Connection,
    filter: &MemFilter,
    limit: Option<usize>,
    require_refs: bool,
) -> Result<Vec<MemRow>> {
    let refs_clause = if require_refs { "AND refs != ''" } else { "" };
    let cols = MEM_ROW_SQL;
    let sql = format!(
        "SELECT {cols} FROM memories
         WHERE (?1 = '' OR kind = ?1) {refs_clause}
         ORDER BY updated_at DESC, key ASC
         LIMIT ?2"
    );
    let mut stmt = conn.prepare(&sql).map_err(map_memory_err)?;
    let kind = filter
        .kind
        .map(crate::memory::MemKind::as_str)
        .unwrap_or("");
    let rows = stmt
        .query_map(
            rusqlite::params![kind, limit.map_or(-1, |n| n as i64)],
            mem_row,
        )
        .map_err(map_memory_err)?;
    rows.collect::<std::result::Result<Vec<_>, _>>()
        .map_err(map_memory_err)
}

/// FTS candidates from one index: (rowid, bm25 rank) best-first, capped.
pub fn memory_fts_candidates(
    conn: &Connection,
    match_query: &str,
    kind: Option<crate::memory::MemKind>,
    cap: usize,
) -> Result<Vec<(i64, f64)>> {
    if match_query.is_empty() || cap == 0 {
        return Ok(Vec::new());
    }
    let kind_str = kind.map(crate::memory::MemKind::as_str).unwrap_or("");
    let hits = memory_fts_raw(conn, match_query, kind_str, cap)?;
    if !hits.is_empty() {
        return Ok(hits);
    }
    let toks: Vec<&str> = match_query.split_whitespace().collect();
    if toks.is_empty() {
        return Ok(Vec::new());
    }
    let prefix_terms: Vec<String> = toks
        .iter()
        .map(|t| {
            let clean = t.replace('"', "");
            if clean.chars().count() >= 3 {
                format!("\"{clean}\"*")
            } else {
                format!("\"{clean}\"")
            }
        })
        .collect();
    let prefix_and = prefix_terms.join(" ");
    let hits = memory_fts_raw(conn, &prefix_and, kind_str, cap)?;
    if !hits.is_empty() || toks.len() < 2 {
        return Ok(hits);
    }
    let prefix_or = prefix_terms.join(" OR ");
    memory_fts_or_with_overlap(conn, &prefix_or, &toks, kind_str, cap)
}

fn memory_fts_raw(
    conn: &Connection,
    match_query: &str,
    kind_str: &str,
    cap: usize,
) -> Result<Vec<(i64, f64)>> {
    let sql = "SELECT memories_fts.rowid, bm25(memories_fts) FROM memories_fts
         JOIN memories m ON m.id = memories_fts.rowid
         WHERE memories_fts MATCH ?1
           AND (?2 = '' OR m.kind = ?2)
         ORDER BY rank, memories_fts.rowid LIMIT ?3";
    let mut stmt = conn.prepare(sql).map_err(map_memory_err)?;
    let rows = stmt
        .query_map(rusqlite::params![match_query, kind_str, cap as i64], |r| {
            Ok((r.get::<_, i64>(0)?, r.get::<_, f64>(1)?))
        })
        .map_err(map_memory_err)?;
    rows.collect::<std::result::Result<Vec<_>, _>>()
        .map_err(map_memory_err)
}

fn memory_fts_or_with_overlap(
    conn: &Connection,
    match_query: &str,
    toks: &[&str],
    kind_str: &str,
    cap: usize,
) -> Result<Vec<(i64, f64)>> {
    let min_overlap = if toks.len() == 2 {
        1
    } else {
        (toks.len() / 2).max(2)
    };
    let fetch_cap = (cap.saturating_mul(4)).clamp(cap, 500);
    let sql = "SELECT memories_fts.rowid, bm25(memories_fts), m.key, m.tags, m.body
         FROM memories_fts
         JOIN memories m ON m.id = memories_fts.rowid
         WHERE memories_fts MATCH ?1
           AND (?2 = '' OR m.kind = ?2)
         ORDER BY rank, memories_fts.rowid LIMIT ?3";
    let mut stmt = conn.prepare(sql).map_err(map_memory_err)?;
    let rows = stmt
        .query_map(
            rusqlite::params![match_query, kind_str, fetch_cap as i64],
            |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, f64>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, String>(3)?,
                    r.get::<_, String>(4)?,
                ))
            },
        )
        .map_err(map_memory_err)?;
    let mut out = Vec::new();
    for row in rows {
        let (id, bm25, key, tags, body) = row.map_err(map_memory_err)?;
        if !row_meets_overlap(toks, min_overlap, &key, &tags, &body) {
            continue;
        }
        out.push((id, bm25));
        if out.len() >= cap {
            break;
        }
    }
    Ok(out)
}

fn row_meets_overlap(toks: &[&str], min_overlap: usize, key: &str, tags: &str, body: &str) -> bool {
    let mut note_toks: std::collections::HashSet<String> =
        crate::memory::mem_tokens(key).into_iter().collect();
    note_toks.extend(crate::memory::mem_tokens(tags));
    note_toks.extend(crate::memory::mem_tokens(body));
    let mut overlap = 0usize;
    let mut specific_hit = false;
    for &qt in toks {
        let matched = note_toks.contains(qt)
            || (qt.chars().count() >= 3 && note_toks.iter().any(|nt| nt.starts_with(qt)));
        if !matched {
            continue;
        }
        overlap += 1;
        specific_hit |= qt.chars().count() >= 4;
    }
    overlap >= min_overlap && (toks.len() != 2 || specific_hit)
}

pub fn memory_rows_by_ids(conn: &Connection, ids: &[i64]) -> Result<Vec<MemRow>> {
    if ids.is_empty() {
        return Ok(Vec::new());
    }
    let cols = MEM_ROW_SQL;
    let placeholders = sql_placeholders(ids.len());
    let mut stmt = conn
        .prepare(&format!(
            "SELECT {cols} FROM memories WHERE id IN ({placeholders})"
        ))
        .map_err(map_memory_err)?;
    let rows = stmt
        .query_map(rusqlite::params_from_iter(ids.iter()), mem_row)
        .map_err(map_memory_err)?;
    rows.collect::<std::result::Result<Vec<_>, _>>()
        .map_err(map_memory_err)
}

/// The subset of `keys` present in this store.
pub fn memory_current_keys(conn: &Connection, keys: &[String]) -> Result<Vec<String>> {
    if keys.is_empty() {
        return Ok(Vec::new());
    }
    let placeholders = sql_placeholders(keys.len());
    let mut stmt = conn
        .prepare(&format!(
            "SELECT key FROM memories WHERE key IN ({placeholders})"
        ))
        .map_err(map_memory_err)?;
    let rows = stmt
        .query_map(rusqlite::params_from_iter(keys.iter()), |r| {
            r.get::<_, String>(0)
        })
        .map_err(map_memory_err)?;
    rows.collect::<std::result::Result<Vec<_>, _>>()
        .map_err(map_memory_err)
}

/// Fetch one exact key and its revision number `(row, row.rev)`.
pub fn memory_get(conn: &Connection, key: &str) -> Result<Option<(MemRow, i64)>> {
    let cols = MEM_ROW_SQL;
    let row = conn
        .query_row(
            &format!("SELECT {cols} FROM memories WHERE key = ?1"),
            rusqlite::params![key],
            mem_row,
        )
        .optional()
        .map_err(map_memory_err)?;
    Ok(row.map(|r| {
        let rev = r.rev;
        (r, rev)
    }))
}

/// Hard-delete one key plus its `memory_refs` and FTS row. Returns `Some(rev)` or `None`.
pub fn memory_delete(conn: &mut Connection, key: &str) -> Result<Option<i64>> {
    let tx = conn
        .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
        .map_err(map_memory_err)?;
    let found: Option<(i64, i64)> = tx
        .query_row(
            "SELECT id, rev FROM memories WHERE key = ?1",
            rusqlite::params![key],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()
        .map_err(map_memory_err)?;
    let Some((id, rev)) = found else {
        return Ok(None);
    };
    tx.execute(
        "DELETE FROM memory_refs WHERE memory_id = ?1",
        rusqlite::params![id],
    )
    .map_err(map_memory_err)?;
    tx.execute(
        "DELETE FROM memories_fts WHERE rowid = ?1",
        rusqlite::params![id],
    )
    .map_err(map_memory_err)?;
    tx.execute("DELETE FROM memories WHERE id = ?1", rusqlite::params![id])
        .map_err(map_memory_err)?;
    tx.commit().map_err(map_memory_err)?;
    Ok(Some(rev))
}

/// Total memory note count.
pub fn durable_note_count(conn: &Connection) -> rusqlite::Result<i64> {
    conn.query_row("SELECT COUNT(*) FROM memories", [], |r| r.get(0))
}

mod anchored;
mod refs;
pub use anchored::{
    memory_anchored_for_targets, memory_decisions_for_targets, memory_directive_rows,
};
pub use refs::{memory_ref_candidate_rows, memory_refs_for_ids};
