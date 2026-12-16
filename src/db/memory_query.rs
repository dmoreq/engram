//! Memory read paths: current-row filtering, FTS candidates, id/key
//! lookups, get/delete, export rows, and garbage collection.

use super::*;
use rusqlite::OptionalExtension;

/// Filter bundle shared by the memory read paths: the optional kind/scope
/// restrictions, the `now` clock, and whether the listing extends to
/// superseded revisions. One struct keeps the four call sites from re-ordering
/// or re-spelling the argument list.
pub struct MemFilter {
    pub kind: Option<crate::memory::MemKind>,
    pub scope: Option<crate::memory::MemScope>,
    pub now: i64,
    pub include_superseded: bool,
    pub window: crate::memory::TimeWindow,
}

/// SQL clause builder for the shared window and expiration predicates.
fn window_expiry_clause(
    prefix: &str,
    now_idx: usize,
    since_idx: usize,
    until_idx: usize,
) -> String {
    let p = if prefix.is_empty() {
        String::new()
    } else {
        format!("{prefix}.")
    };
    format!(
        "({p}expires_at = 0 OR {p}expires_at > ?{now_idx}) \
         AND (?{since_idx} = -1 OR {p}created_at >= ?{since_idx}) \
         AND (?{until_idx} = -1 OR {p}created_at < ?{until_idx})"
    )
}

/// The one "current row" rule set, stated in Rust: not superseded (unless the
/// listing extends to superseded revisions), not expired, and matching the
/// optional kind/scope filters. `memory_current_rows` compiles the same rules
/// into the `--all` SQL WHERE clause (kind/scope empty-string filters mirror
/// the `None` arms); `service.rs::mem_ranked` applies this predicate to the
/// ranked fetch, so the two modes cannot drift apart.
pub(crate) fn memory_row_is_current(row: &MemRow, filter: &MemFilter) -> bool {
    if row.superseded_by.is_some() && !filter.include_superseded {
        return false;
    }
    if row.expires_at != 0 && row.expires_at <= filter.now {
        return false;
    }
    if let Some(k) = filter.kind {
        if row.kind != k.as_str() {
            return false;
        }
    }
    if let Some(s) = filter.scope {
        if row.scope != s.as_str() {
            return false;
        }
    }
    if let Some(since) = filter.window.since {
        if row.created_at < since {
            return false;
        }
    }
    if let Some(until) = filter.window.until {
        if row.created_at >= until {
            return false;
        }
    }
    true
}

/// Current, non-expired rows (the resolver's candidate universe), newest
/// first. `include_superseded` extends the listing with superseded revisions
/// (the `--all --include-superseded` view); expired rows stay invisible in
/// every mode. Empty filter values match everything; all filters are bound
/// parameters, never string interpolation. The WHERE clause mirrors
/// `memory_row_is_current` (same rule set, SQL spelling; a unit test holds
/// the two row-by-row equal).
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
    let superseded_clause = if filter.include_superseded {
        ""
    } else {
        "AND superseded_by IS NULL"
    };
    let refs_clause = if require_refs { "AND refs != ''" } else { "" };
    let (cols, win_exp) = (MEM_ROW_SQL, window_expiry_clause("", 1, 5, 6));
    let sql = format!("SELECT {cols} FROM memories WHERE {win_exp} {superseded_clause} {refs_clause} AND (?2 = '' OR kind = ?2) AND (?3 = '' OR scope = ?3) ORDER BY created_at DESC, key ASC, rev DESC LIMIT ?4");
    let mut stmt = conn.prepare(&sql).map_err(map_memory_err)?;
    let kind = filter
        .kind
        .map(crate::memory::MemKind::as_str)
        .unwrap_or("");
    let scope = filter
        .scope
        .map(crate::memory::MemScope::as_str)
        .unwrap_or("");
    let rows = stmt
        .query_map(
            rusqlite::params![
                filter.now,
                kind,
                scope,
                limit.map_or(-1, |n| n as i64),
                filter.window.since.unwrap_or(-1),
                filter.window.until.unwrap_or(-1)
            ],
            mem_row,
        )
        .map_err(map_memory_err)?;
    rows.collect::<std::result::Result<Vec<_>, _>>()
        .map_err(map_memory_err)
}

/// FTS candidates from one index: (rowid, bm25 rank) best-first, capped.
/// Current-row, expiry, and time predicates run before `LIMIT`, so stale rows
/// cannot consume the candidate cap. Smaller rank is the better match.
///
/// Tiered fallback when exact AND returns empty:
/// 1) exact `match_query` (implicit AND),
/// 2) prefix AND (`"tok"*` for tokens >= 3 chars),
/// 3) prefix OR with minimum token overlap (>= 2 for 3+ tokens, >= 1 with
///    len >= 4 for 2 tokens) to recover multi-term misses without hurting
///    negative-control precision.
pub fn memory_fts_candidates(
    conn: &Connection,
    match_query: &str,
    window: &crate::memory::TimeWindow,
    now: i64,
    cap: usize,
) -> Result<Vec<(i64, f64)>> {
    if match_query.is_empty() {
        return Ok(Vec::new());
    }
    let hits = memory_fts_raw(conn, match_query, window, now, cap)?;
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
    let hits = memory_fts_raw(conn, &prefix_and, window, now, cap)?;
    if !hits.is_empty() || toks.len() < 2 {
        return Ok(hits);
    }
    let prefix_or = prefix_terms.join(" OR ");
    memory_fts_or_with_overlap(conn, &prefix_or, &toks, window, now, cap)
}

fn memory_fts_raw(
    conn: &Connection,
    match_query: &str,
    window: &crate::memory::TimeWindow,
    now: i64,
    cap: usize,
) -> Result<Vec<(i64, f64)>> {
    let win_exp = window_expiry_clause("m", 2, 3, 4);
    let sql = format!(
        "SELECT memories_fts.rowid, bm25(memories_fts) FROM memories_fts
         JOIN memories m ON m.id = memories_fts.rowid
         WHERE memories_fts MATCH ?1
           AND m.superseded_by IS NULL
           AND {win_exp}
         ORDER BY rank, memories_fts.rowid LIMIT ?5"
    );
    let mut stmt = conn.prepare(&sql).map_err(map_memory_err)?;
    let rows = stmt
        .query_map(
            rusqlite::params![
                match_query,
                now,
                window.since.unwrap_or(-1),
                window.until.unwrap_or(-1),
                cap as i64,
            ],
            |r| Ok((r.get::<_, i64>(0)?, r.get::<_, f64>(1)?)),
        )
        .map_err(map_memory_err)?;
    rows.collect::<std::result::Result<Vec<_>, _>>()
        .map_err(map_memory_err)
}

fn memory_fts_or_with_overlap(
    conn: &Connection,
    match_query: &str,
    toks: &[&str],
    window: &crate::memory::TimeWindow,
    now: i64,
    cap: usize,
) -> Result<Vec<(i64, f64)>> {
    let min_overlap = if toks.len() == 2 {
        1
    } else {
        (toks.len() / 2).max(2)
    };
    let fetch_cap = (cap.saturating_mul(4)).clamp(cap, 500);
    let win_exp = window_expiry_clause("m", 2, 3, 4);
    let sql = format!(
        "SELECT memories_fts.rowid, bm25(memories_fts), m.key, m.tags, m.body
         FROM memories_fts
         JOIN memories m ON m.id = memories_fts.rowid
         WHERE memories_fts MATCH ?1
           AND m.superseded_by IS NULL
           AND {win_exp}
         ORDER BY rank, memories_fts.rowid LIMIT ?5"
    );
    let mut stmt = conn.prepare(&sql).map_err(map_memory_err)?;
    let rows = stmt
        .query_map(
            rusqlite::params![
                match_query,
                now,
                window.since.unwrap_or(-1),
                window.until.unwrap_or(-1),
                fetch_cap as i64,
            ],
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

mod refs;
pub use refs::memory_ref_candidate_rows;

/// The subset of `keys` that carry a current, unexpired row — the existence
/// probe behind the merged-store shadowing check (one IN query replaces a
/// per-key `memory_get`, at most CANDIDATE_CAP keys). Matches `memory_get`'s
/// row visibility: current revision only, zero `expires_at` never expires.
pub fn memory_current_keys(
    conn: &Connection,
    keys: &[String],
    window: &crate::memory::TimeWindow,
    now: i64,
) -> Result<Vec<String>> {
    if keys.is_empty() {
        return Ok(Vec::new());
    }
    let placeholders = sql_placeholders(keys.len());
    let mut values: Vec<rusqlite::types::Value> = keys.iter().map(|k| k.clone().into()).collect();
    values.push(now.into());
    let now_param = values.len();
    values.push(window.since.unwrap_or(-1).into());
    let since_param = values.len();
    values.push(window.until.unwrap_or(-1).into());
    let until_param = values.len();
    let win_exp = window_expiry_clause("", now_param, since_param, until_param);
    let mut stmt = conn
        .prepare(&format!("SELECT DISTINCT key FROM memories WHERE key IN ({placeholders}) AND superseded_by IS NULL AND {win_exp}"))
        .map_err(map_memory_err)?;
    let rows = stmt
        .query_map(rusqlite::params_from_iter(values.iter()), |r| {
            r.get::<_, String>(0)
        })
        .map_err(map_memory_err)?;
    rows.collect::<std::result::Result<Vec<_>, _>>()
        .map_err(map_memory_err)
}

/// Current row for one exact key plus its total revision count. The highest
/// revision wins: since inactive-revision gating, an expired row can be
/// re-written without being marked superseded, so two rows of one key may
/// both carry `superseded_by IS NULL` and the pick must be deterministic.
#[cfg(test)]
pub fn memory_get(conn: &Connection, key: &str) -> Result<Option<(MemRow, i64)>> {
    memory_get_with_options(conn, key, false)
}

/// Fetch the latest revision for `key` (optionally including superseded or
/// retired revisions) plus its total revision count.
pub fn memory_get_with_options(
    conn: &Connection,
    key: &str,
    include_superseded: bool,
) -> Result<Option<(MemRow, i64)>> {
    let cols = MEM_ROW_SQL;
    let sql = if include_superseded {
        format!(
            "SELECT {cols} FROM memories
             WHERE key = ?1
             ORDER BY rev DESC LIMIT 1"
        )
    } else {
        format!(
            "SELECT {cols} FROM memories
             WHERE key = ?1 AND superseded_by IS NULL
             ORDER BY rev DESC LIMIT 1"
        )
    };
    let row = conn
        .query_row(&sql, rusqlite::params![key], mem_row)
        .optional()
        .map_err(map_memory_err)?;
    let Some(row) = row else {
        return Ok(None);
    };
    if row.expires_at != 0 && row.expires_at <= unix_now() {
        return Ok(None);
    }
    let revs: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM memories WHERE key = ?1",
            rusqlite::params![key],
            |r| r.get(0),
        )
        .map_err(map_memory_err)?;
    Ok(Some((row, revs)))
}

/// Hard-delete every revision of one key plus their FTS rows, one
/// transaction. Returns None for an unknown key (nothing deleted).
pub fn memory_delete(conn: &mut Connection, key: &str) -> Result<Option<i64>> {
    let tx = conn
        .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
        .map_err(map_memory_err)?;
    let ids: Vec<i64> = {
        let mut stmt = tx
            .prepare("SELECT id FROM memories WHERE key = ?1")
            .map_err(map_memory_err)?;
        let rows = stmt
            .query_map(rusqlite::params![key], |r| r.get::<_, i64>(0))
            .map_err(map_memory_err)?;
        rows.collect::<std::result::Result<Vec<_>, _>>()
            .map_err(map_memory_err)?
    };
    if ids.is_empty() {
        return Ok(None); // tx dropped -> rollback, nothing written
    }
    delete_memory_ids(&tx, &ids)?;
    let removed = ids.len() as i64;
    tx.commit().map_err(map_memory_err)?;
    Ok(Some(removed))
}

/// Durable (non-superseded) memory note count. Single source of the
/// tombstone semantics (`superseded_by IS NULL`), shared by `memory_gc` and
/// the `doctor` memory report line; `&Transaction` call sites deref to
/// `&Connection`.
pub fn durable_note_count(conn: &Connection) -> rusqlite::Result<i64> {
    conn.query_row(
        "SELECT COUNT(*) FROM memories WHERE superseded_by IS NULL",
        [],
        |r| r.get(0),
    )
}

/// gc purge (Phase 2 retention rule), one `BEGIN IMMEDIATE` transaction:
/// expired session notes (read-time invisible already; this reclaims disk)
/// lose their rows AND their FTS rows; superseded revisions whose
/// `superseded_at` is older than the 30-day retention constant are purged
/// (they have no FTS rows — deleted at supersede time — so a rev superseded
/// yesterday but created 40 days ago survives, clocked by supersession, not
/// creation). Returns (expired removed, superseded removed, durable rows left).
pub fn memory_gc(conn: &mut Connection, now: i64) -> Result<(i64, i64, i64)> {
    let tx = conn
        .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
        .map_err(map_memory_err)?;
    let expired_ids: Vec<i64> = {
        let mut stmt = tx
            .prepare("SELECT id FROM memories WHERE expires_at > 0 AND expires_at <= ?1")
            .map_err(map_memory_err)?;
        let rows = stmt
            .query_map(rusqlite::params![now], |r| r.get::<_, i64>(0))
            .map_err(map_memory_err)?;
        rows.collect::<std::result::Result<Vec<_>, _>>()
            .map_err(map_memory_err)?
    };
    delete_memory_ids(&tx, &expired_ids)?;
    let retention_horizon = now - crate::memory::RETENTION_DAYS * 86_400;
    tx.execute(
        "DELETE FROM memories_fts WHERE rowid IN (SELECT id FROM memories WHERE superseded_by IS NOT NULL AND superseded_at > 0 AND superseded_at <= ?1)",
        rusqlite::params![retention_horizon],
    ).map_err(map_memory_err)?;
    let superseded = tx
        .execute("DELETE FROM memories WHERE superseded_by IS NOT NULL AND superseded_at > 0 AND superseded_at <= ?1", rusqlite::params![retention_horizon])
        .map_err(map_memory_err)? as i64;
    let durable: i64 = durable_note_count(&tx).map_err(map_memory_err)?;
    tx.commit().map_err(map_memory_err)?;
    Ok((expired_ids.len() as i64, superseded, durable))
}

/// Chunked delete across `memories` and both FTS tables.
fn delete_memory_ids(tx: &rusqlite::Transaction<'_>, ids: &[i64]) -> Result<()> {
    for_each_chunk(tx, ids, |conn, placeholders, chunk| {
        conn.execute(
            &format!("DELETE FROM memories WHERE id IN ({placeholders})"),
            rusqlite::params_from_iter(chunk.iter()),
        )
        .map_err(map_memory_err)?;
        conn.execute(
            &format!("DELETE FROM memories_fts WHERE rowid IN ({placeholders})"),
            rusqlite::params_from_iter(chunk.iter()),
        )
        .map_err(map_memory_err)?;
        Ok(())
    })
}
