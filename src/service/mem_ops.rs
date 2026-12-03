//! Memory operations: get, delete, export, garbage-collection entry, and
//! connection openers for both stores.

use super::*;

/// Current row for one exact key plus its revision count.
pub(super) fn run_mem_get(
    key: &str,
    global: bool,
    include_superseded: bool,
    root_arg: Option<&Path>,
    surface: Surface,
) -> Result<ArmOut> {
    let (root, index_conn) = stale_ref_root_and_conn(root_arg, surface);
    let pairs: Vec<(bool, Option<rusqlite::Connection>)> = if global {
        vec![(
            true,
            Some(open_mem_conn(None, true, crate::db::StoreMode::Query)?),
        )]
    } else {
        let stores = resolve_memory_stores(root_arg)?;
        if stores.local.is_none() && stores.global.is_none() {
            return Err(no_memory_store_error(root_arg));
        }
        vec![(false, stores.local), (true, stores.global)]
    };

    for (is_global, conn) in pairs {
        let Some(conn) = conn else { continue };
        if let Some((row, revs)) =
            crate::db::memory_get_with_options(&conn, key, include_superseded)?
        {
            let (ic, r) = if is_global {
                (None, None)
            } else {
                (index_conn.as_deref(), root.as_deref())
            };
            let ref_statuses = collect_ref_statuses(ic, r, &row);
            let status = aggregate_ref_status(&ref_statuses);
            let tag = mem_row_tag(&row, is_global, status);
            return Ok(render_mem_hit(&row, &tag, revs, &ref_statuses));
        }
    }
    Err(mem_unknown_key(key))
}

/// Hard-delete every revision of one key.
pub(super) fn run_mem_delete(key: &str, global: bool, root_arg: Option<&Path>) -> Result<ArmOut> {
    let mut conn = open_mem_conn(root_arg, global, crate::db::StoreMode::Mutation)?;
    let Some(revs) = crate::db::memory_delete(&mut conn, key)? else {
        return Err(mem_unknown_key(key));
    };
    crate::journal::record_result(
        crate::journal::OutcomeCounts::uniform(revs.max(0) as usize),
        false,
        0,
    );
    Ok(ArmOut::plain(
        format!(
            "{}\ndeleted '{key}' revs={revs}\n",
            crate::memory::MEMORY_CAVEAT
        ),
        String::new(),
    ))
}

/// Refresh anchored_at (last verified) on the active revision.
pub(super) fn run_mem_touch(key: &str, global: bool, root_arg: Option<&Path>) -> Result<ArmOut> {
    let now = crate::db::unix_now();
    let mut conn = open_mem_conn(root_arg, global, crate::db::StoreMode::Mutation)?;
    let rev = match crate::db::memory_touch(&mut conn, key, now)? {
        Some(rev) => rev,
        None => return Err(mem_unknown_key(key)),
    };
    crate::journal::record_result(crate::journal::OutcomeCounts::uniform(1), false, 0);
    Ok(ArmOut::plain(
        format!(
            "{}\nok: '{key}' rev {rev} touched\n",
            crate::memory::MEMORY_CAVEAT
        ),
        String::new(),
    ))
}

fn collect_ref_statuses(
    index_conn: Option<&rusqlite::Connection>,
    root: Option<&Path>,
    row: &crate::db::MemRow,
) -> Vec<(String, crate::db::RefStatus)> {
    let anchor = row.anchored_at.max(row.created_at);
    row.refs
        .split_whitespace()
        .map(|r| {
            let st = crate::db::resolve_ref_detail(index_conn, root, r, anchor).status;
            (r.to_string(), st)
        })
        .collect()
}

fn aggregate_ref_status(statuses: &[(String, crate::db::RefStatus)]) -> crate::db::RefStatus {
    use crate::db::RefStatus;
    if statuses.iter().any(|(_, s)| *s == RefStatus::Broken) {
        RefStatus::Broken
    } else if statuses.iter().any(|(_, s)| *s == RefStatus::Modified) {
        RefStatus::Modified
    } else if statuses.iter().any(|(_, s)| *s == RefStatus::Unverified) {
        RefStatus::Unverified
    } else {
        RefStatus::Valid
    }
}

/// Best-effort repo root and index connection for stale-ref verification:
/// resolved from the explicit root, else the discovered one; absence degrades
/// reads to unverified (never stale) refs. Shared by the mem query and get paths.
pub(super) fn stale_ref_root_and_conn(
    root_arg: Option<&Path>,
    surface: Surface,
) -> (Option<std::path::PathBuf>, Option<QueryConn>) {
    let root = root_arg
        .and_then(|r| crate::walk::discover_root(Some(r)).ok())
        .or_else(|| crate::walk::discover_root(None).ok());
    let conn = root
        .as_deref()
        .and_then(|r| open_conn_for_surface(r, surface).ok());
    (root, conn)
}

fn open_conn_for_surface(root: &Path, surface: Surface) -> Result<QueryConn> {
    match surface {
        Surface::Mcp => Ok(QueryConn::Cached(crate::db::open_cached_for_mcp(root)?)),
        Surface::Cli => Ok(QueryConn::Owned(crate::db::open_for_query(root)?)),
    }
}

/// Caveated empty-result error shared by the mem read commands (stdout keeps
/// the caveat line, stderr the diagnostic, exit 1).
pub(super) fn mem_empty(detail: &str) -> EgError {
    EgError::NoResultsCaveated {
        caveat: crate::memory::MEMORY_CAVEAT,
        detail: detail.to_string(),
    }
}

/// The mem_empty error for a key with no current row: shared by mem get and
/// mem delete so the message cannot drift.
pub(super) fn mem_unknown_key(key: &str) -> EgError {
    mem_empty(&format!("unknown memory key '{key}'"))
}

struct RankCtx<'a> {
    query_tokens: &'a std::collections::BTreeSet<String>,
    filter: &'a crate::db::MemFilter,
    is_global: bool,
}

/// The resolver: FTS candidates capped at CANDIDATE_CAP, ref/tag token
/// overlap, recency decay, fixed-weight fusion (D4-A). The fetch stays here;
/// the filter/signal work lives in `mem_candidate`, so this function returns
/// candidates with `is_global` marked. Ranked mode never lists superseded rows
/// (`validate_mem_query` pins `include_superseded` to `--all`), so the filter
/// rides through unchanged.
pub(super) fn mem_ranked(
    conn: &rusqlite::Connection,
    joined_terms: &str,
    filter: &crate::db::MemFilter,
    is_global: bool,
) -> Result<Vec<crate::memory::Candidate>> {
    let query = crate::memory::mem_query_terms(joined_terms);
    let query_tokens_vec = crate::memory::mem_tokens(joined_terms);
    let hits = crate::db::memory_fts_candidates(
        conn,
        &query,
        &filter.window,
        filter.now,
        crate::memory::CANDIDATE_CAP,
    )?;
    let query_tokens: std::collections::BTreeSet<String> =
        query_tokens_vec.iter().cloned().collect();

    let fts_ids: std::collections::HashSet<i64> = hits.iter().map(|(id, _)| *id).collect();
    let mut hit_map: std::collections::HashMap<i64, Option<f64>> = hits
        .into_iter()
        .map(|(id, bm25)| (id, Some(bm25)))
        .collect();
    let ref_rows = if !query_tokens_vec.is_empty() {
        crate::db::memory_ref_candidate_rows(
            conn,
            &query_tokens_vec,
            &filter.window,
            filter.now,
            crate::memory::CANDIDATE_CAP,
        )?
    } else {
        Vec::new()
    };

    let mut by_id: std::collections::HashMap<i64, crate::db::MemRow> =
        std::collections::HashMap::new();
    for row in ref_rows {
        // Ref-only hits carry `None` for `lex_raw` so they receive `lex = 0.0`
        // without distorting FTS min-max bounds.
        hit_map.entry(row.id).or_insert(None);
        by_id.insert(row.id, row);
    }

    if hit_map.is_empty() {
        return Ok(Vec::new());
    }

    let missing_ids: Vec<i64> = hit_map
        .keys()
        .copied()
        .filter(|id| !by_id.contains_key(id))
        .collect();
    if !missing_ids.is_empty() {
        for row in crate::db::memory_rows_by_ids(conn, &missing_ids)? {
            by_id.insert(row.id, row);
        }
    }

    let ctx = RankCtx {
        query_tokens: &query_tokens,
        filter,
        is_global,
    };
    let candidates: Vec<crate::memory::Candidate> = hit_map
        .into_iter()
        .filter_map(|(id, lex_raw)| {
            mem_candidate(by_id.get(&id)?, lex_raw, &ctx, fts_ids.contains(&id))
        })
        .collect();

    Ok(candidates)
}

/// One ranked candidate: the current-row filter (same rules as the `--all`
/// SQL filter via `db::memory_row_is_current`) plus the ref/tag overlap and
/// recency signals. `None` when the row is not current or its FTS entry
/// outlived the row.
fn mem_candidate(
    row: &crate::db::MemRow,
    lex_raw: Option<f64>,
    ctx: &RankCtx<'_>,
    from_fts: bool,
) -> Option<crate::memory::Candidate> {
    // Defense in depth: `memory_write` removes the FTS row on supersession,
    // so a superseded row here only comes from a store written by an older
    // build.
    if !crate::db::memory_row_is_current(row, ctx.filter) {
        return None;
    }
    let set = crate::memory::mem_ref_tag_tokens(&row.refs, &row.tags);
    let ref_raw = if set.is_empty() {
        0.0
    } else {
        set.intersection(ctx.query_tokens).count() as f64 / set.len() as f64
    };
    // Recency anchors on the verify clock: `mem touch` moves anchored_at
    // forward, and a touched note must actually rise in the ranking.
    let age_days = (ctx.filter.now - row.anchor()).max(0) as f64 / 86400.0;
    Some(crate::memory::Candidate {
        row: row.clone(),
        lex_raw,
        ref_raw,
        graph_raw: 0.0,
        sem_raw: None,
        age_days,
        score: 0.0,
        is_global: ctx.is_global,
        from_fts,
    })
}

/// Read-only index connection wrapper so CLI (`Connection`) and MCP
/// (`CachedConnection`) share a single dispatch path.
pub(super) enum QueryConn {
    Owned(rusqlite::Connection),
    Cached(crate::db::CachedConnection),
}

impl std::ops::Deref for QueryConn {
    type Target = rusqlite::Connection;
    fn deref(&self) -> &Self::Target {
        match self {
            Self::Owned(c) => c,
            Self::Cached(c) => c,
        }
    }
}

/// Resolve the repo root and open the index read-only (the shared query gate:
/// missing -> 1, corrupt -> 3, skew -> 5).
pub(super) fn open_query_for_surface(
    root_arg: Option<&Path>,
    surface: Surface,
) -> Result<(std::path::PathBuf, QueryConn)> {
    let root = crate::walk::discover_root(root_arg)?;
    let conn = open_conn_for_surface(&root, surface)?;
    Ok((root, conn))
}

/// The single mem-command connection gate: `global` routes to the home-dir
/// store, otherwise the project store under `root_arg`, both in `store_mode`.
pub(super) fn open_mem_conn(
    root_arg: Option<&Path>,
    global: bool,
    store_mode: crate::db::StoreMode,
) -> Result<rusqlite::Connection> {
    if global {
        crate::db::open_memory(crate::db::StoreLocation::Global, store_mode)
    } else {
        let root = crate::walk::discover_root(root_arg)?;
        crate::db::open_memory(crate::db::StoreLocation::Local(&root), store_mode)
    }
}

// ---------------------------------------------------------------------------
// MCP tool registry: the single declarative table both the JSON Schema
// renderer and the required-argument validator read.
// ---------------------------------------------------------------------------
