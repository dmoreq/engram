//! Memory operations: get, delete, touch, candidate ranking, and
//! connection openers for both stores.

use super::*;

/// Current row for one exact key plus its revision count.
pub(super) fn run_mem_get(
    key: &str,
    global: bool,
    root_arg: Option<&Path>,
    surface: Surface,
) -> Result<ArmOut> {
    let (root, index_conn) = stale_ref_root_and_conn(root_arg, surface);
    let canon_root = root.as_deref().and_then(|r| std::fs::canonicalize(r).ok());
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
        if let Some((row, revs)) = crate::db::memory_get(&conn, key)? {
            let (ic, r, cr) = if is_global {
                (None, None, None)
            } else {
                (
                    index_conn.as_deref(),
                    root.as_deref(),
                    canon_root.as_deref(),
                )
            };
            let records = crate::db::memory_refs_for_ids(&conn, &[row.id])?
                .remove(&row.id)
                .unwrap_or_default();
            let ref_statuses = collect_ref_statuses(ic, r, cr, &row, &records, is_global);
            let status = aggregate_ref_status(&ref_statuses);
            let tag = mem_row_tag(&row, is_global, status);
            crate::journal::set_mem_keys(vec![row.key.clone()], "get");
            return Ok(render_mem_hit(&row, &tag, revs, &ref_statuses));
        }
    }
    Err(mem_unknown_key(key))
}

/// Hard-delete one key.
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

/// Refresh `anchored_at` and re-compute `memory_refs` without revision churn.
pub(super) fn run_mem_touch(
    key: &str,
    global: bool,
    root_arg: Option<&Path>,
    surface: Surface,
) -> Result<ArmOut> {
    let now = crate::db::unix_now();
    let (root, index_conn) = if !global {
        stale_ref_root_and_conn(root_arg, surface)
    } else {
        (None, None)
    };
    let canon_root = root.as_deref().and_then(|r| std::fs::canonicalize(r).ok());
    let mut conn = open_mem_conn(root_arg, global, crate::db::StoreMode::Mutation)?;
    let rev = match crate::db::memory_touch_with_refs(&mut conn, key, now, |refs| {
        build_ref_records(
            refs,
            index_conn.as_deref(),
            root.as_deref(),
            canon_root.as_deref(),
            global,
        )
    })? {
        Some(rev) => rev,
        None => return Err(mem_unknown_key(key)),
    };
    crate::journal::set_mem_keys(vec![key.to_string()], "touch");
    crate::journal::record_result(crate::journal::OutcomeCounts::uniform(1), false, 0);
    Ok(ArmOut::plain(
        format!(
            "{}\nok: '{key}' rev {rev} touched\n",
            crate::memory::MEMORY_CAVEAT
        ),
        String::new(),
    ))
}

pub(super) fn collect_ref_statuses(
    index_conn: Option<&rusqlite::Connection>,
    root: Option<&Path>,
    canon_root: Option<&Path>,
    row: &crate::db::MemRow,
    records: &[crate::db::MemoryRefRecord],
    is_global: bool,
) -> Vec<(String, crate::db::RefStatus)> {
    if !records.is_empty() {
        return records
            .iter()
            .map(|rec| {
                let st = crate::db::resolve_ref_v6(index_conn, root, canon_root, rec, is_global);
                (rec.ref_raw.clone(), st)
            })
            .collect();
    }
    row.refs
        .split_whitespace()
        .map(|r| {
            let rec = crate::db::MemoryRefRecord {
                ref_raw: r.to_string(),
                file_path: String::new(),
                symbol_name: String::new(),
                anchor_hash: 0,
            };
            let st = crate::db::resolve_ref_v6(index_conn, root, canon_root, &rec, is_global);
            (r.to_string(), st)
        })
        .collect()
}

pub(super) fn aggregate_ref_status(
    statuses: &[(String, crate::db::RefStatus)],
) -> crate::db::RefStatus {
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

pub(super) fn mem_empty(detail: &str) -> EgError {
    EgError::NoResultsCaveated {
        caveat: crate::memory::MEMORY_CAVEAT,
        detail: detail.to_string(),
    }
}

pub(super) fn mem_unknown_key(key: &str) -> EgError {
    mem_empty(&format!("unknown memory key '{key}'"))
}

struct RankCtx<'a> {
    query_tokens: &'a std::collections::BTreeSet<String>,
    filter: &'a crate::db::MemFilter,
    is_global: bool,
    index_conn: Option<&'a rusqlite::Connection>,
    root: Option<&'a Path>,
    canon_root: Option<&'a Path>,
}

pub(super) fn mem_ranked(
    conn: &rusqlite::Connection,
    joined_terms: &str,
    args: &MemQueryArgs<'_>,
    is_global: bool,
) -> Result<Vec<crate::memory::Candidate>> {
    let query = crate::memory::mem_query_terms(joined_terms);
    let query_tokens_vec = crate::memory::mem_tokens(joined_terms);
    let hits = crate::db::memory_fts_candidates(
        conn,
        &query,
        args.filter.kind,
        crate::memory::CANDIDATE_CAP,
    )?;
    let query_tokens: std::collections::BTreeSet<String> =
        query_tokens_vec.iter().cloned().collect();

    let mut hit_map: std::collections::HashMap<i64, Option<f64>> = hits
        .into_iter()
        .map(|(id, bm25)| (id, Some(bm25)))
        .collect();
    let ref_rows = if !query_tokens_vec.is_empty() {
        crate::db::memory_ref_candidate_rows(
            conn,
            &query_tokens_vec,
            args.filter.kind,
            crate::memory::CANDIDATE_CAP,
        )?
    } else {
        Vec::new()
    };

    let mut by_id: std::collections::HashMap<i64, crate::db::MemRow> =
        std::collections::HashMap::new();
    for row in ref_rows {
        hit_map.entry(row.id).or_insert(None);
        by_id.insert(row.id, row);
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

    let graph_boosts = if !is_global && !args.stale {
        if let Some(idx_conn) = args.index_conn {
            let (assoc_rows, boosts) = super::mem_assoc::associative_graph_candidates(
                conn,
                idx_conn,
                &query_tokens_vec,
                &by_id,
                args.filter.kind,
            )?;
            for row in assoc_rows {
                hit_map.entry(row.id).or_insert(None);
                by_id.insert(row.id, row);
            }
            boosts
        } else {
            std::collections::HashMap::new()
        }
    } else {
        std::collections::HashMap::new()
    };

    let sem_map = if !args.stale && !joined_terms.trim().is_empty() {
        semantic_memory_candidates(conn, joined_terms)
    } else {
        std::collections::HashMap::new()
    };
    let mut sem_missing = Vec::new();
    for (&id, &cos) in &sem_map {
        if cos >= crate::memory::SEM_ADMIT_FLOOR {
            hit_map.entry(id).or_insert(None);
            if !by_id.contains_key(&id) {
                sem_missing.push(id);
            }
        }
    }
    if !sem_missing.is_empty() {
        for row in crate::db::memory_rows_by_ids(conn, &sem_missing)? {
            by_id.insert(row.id, row);
        }
    }

    if hit_map.is_empty() {
        return Ok(Vec::new());
    }

    let all_ids: Vec<i64> = by_id
        .iter()
        .filter(|(_, r)| !r.refs.is_empty())
        .map(|(id, _)| *id)
        .collect();
    let refs_map = if !is_global && !all_ids.is_empty() {
        crate::db::memory_refs_for_ids(conn, &all_ids)?
    } else {
        std::collections::HashMap::new()
    };
    let canon_root = args.root.and_then(|r| std::fs::canonicalize(r).ok());
    let ctx = RankCtx {
        query_tokens: &query_tokens,
        filter: &args.filter,
        is_global,
        index_conn: args.index_conn,
        root: args.root,
        canon_root: canon_root.as_deref(),
    };
    let candidates: Vec<crate::memory::Candidate> = hit_map
        .into_iter()
        .filter_map(|(id, lex_raw)| {
            let row = by_id.get(&id)?;
            let recs = refs_map.get(&id).map(Vec::as_slice).unwrap_or(&[]);
            let boost = graph_boosts.get(&id).copied().unwrap_or(0.0);
            let sem_cos = sem_map.get(&id).copied();
            mem_candidate(row, recs, lex_raw, boost, sem_cos, &ctx)
        })
        .collect();

    Ok(candidates)
}

fn mem_candidate(
    row: &crate::db::MemRow,
    records: &[crate::db::MemoryRefRecord],
    lex_raw: Option<f64>,
    graph_boost: f64,
    sem_cos: Option<f64>,
    ctx: &RankCtx<'_>,
) -> Option<crate::memory::Candidate> {
    if !crate::db::memory_row_is_current(row, ctx.filter) {
        return None;
    }
    let set = crate::memory::mem_ref_tag_tokens(&row.refs, &row.tags);
    let ref_cov = (set.intersection(ctx.query_tokens).count() as f64
        / ctx.query_tokens.len().max(1) as f64)
        .min(1.0);
    if lex_raw.is_none()
        && ref_cov == 0.0
        && graph_boost <= 0.0
        && !sem_cos.is_some_and(|s| s >= crate::memory::SEM_ADMIT_FLOOR)
    {
        return None;
    }
    let is_broken = if !ctx.is_global && !records.is_empty() {
        records.iter().any(|rec| {
            crate::db::resolve_ref_v6(ctx.index_conn, ctx.root, ctx.canon_root, rec, false)
                == crate::db::RefStatus::Broken
        })
    } else {
        false
    };
    let age_days = (ctx.filter.now - row.anchor()).max(0) as f64 / 86400.0;
    Some(crate::memory::Candidate {
        row: row.clone(),
        lex_raw,
        ref_cov,
        graph_boost,
        sem_cos,
        age_days,
        score: 0.0,
        is_global: ctx.is_global,
        is_broken,
    })
}

pub(super) fn embed_missing_memories(conn: &rusqlite::Connection) {
    #[cfg(feature = "judge")]
    {
        use crate::query::reuse::judge::client::{EmbedTaskKind, JudgeSession};
        use crate::query::reuse::judge::f16::encode_f16_le;
        use crate::query::reuse::judge::registry::Registry;

        let Ok(reg) = Registry::discover() else {
            return;
        };
        let lang = reg.core().default_language().to_string();
        let Some(stamp) = reg.languages.get(&lang).map(|l| l.model_stamp.clone()) else {
            return;
        };
        let Ok(rows) = crate::db::load_unembedded_memory_rows(conn, &stamp) else {
            return;
        };
        if rows.is_empty() {
            return;
        }
        let mut sess = JudgeSession::new(reg);
        for chunk in rows.chunks(32) {
            let texts: Vec<&str> = chunk.iter().map(|(_, _, t)| t.as_str()).collect();
            let Some(vecs) = sess.embed_batch_with_task(&lang, EmbedTaskKind::Memory, &texts)
            else {
                break;
            };
            for ((id, hash, _), vec) in chunk.iter().zip(vecs) {
                let bytes = encode_f16_le(&vec);
                let _ = crate::db::upsert_memory_embedding(
                    conn,
                    *id,
                    &stamp,
                    *hash,
                    vec.len() as i64,
                    &bytes,
                );
            }
        }
    }
    #[cfg(not(feature = "judge"))]
    let _ = conn;
}

fn semantic_memory_candidates(
    conn: &rusqlite::Connection,
    joined_terms: &str,
) -> std::collections::HashMap<i64, f64> {
    #[cfg(feature = "judge")]
    {
        use crate::query::reuse::judge::client::{EmbedTaskKind, JudgeSession};
        use crate::query::reuse::judge::f16::dot_f32_f16_le;
        use crate::query::reuse::judge::registry::Registry;

        let Ok(reg) = Registry::discover() else {
            return std::collections::HashMap::new();
        };
        let lang = reg.core().default_language().to_string();
        let Some(stamp) = reg.languages.get(&lang).map(|l| l.model_stamp.as_str()) else {
            return std::collections::HashMap::new();
        };
        let Ok(rows) = crate::db::load_memory_embeddings(conn, stamp) else {
            return std::collections::HashMap::new();
        };
        if rows.is_empty() {
            return std::collections::HashMap::new();
        }
        let mut sess = JudgeSession::new(reg);
        let Some(q_vec) = sess.embed_with_task(&lang, EmbedTaskKind::Query, joined_terms) else {
            return std::collections::HashMap::new();
        };
        rows.into_iter()
            .map(|(id, blob)| (id, f64::from(dot_f32_f16_le(&q_vec, &blob))))
            .collect()
    }
    #[cfg(not(feature = "judge"))]
    {
        let _ = (conn, joined_terms);
        std::collections::HashMap::new()
    }
}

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

pub(super) fn open_query_for_surface(
    root_arg: Option<&Path>,
    surface: Surface,
) -> Result<(std::path::PathBuf, QueryConn)> {
    let root = crate::walk::discover_root(root_arg)?;
    let conn = open_conn_for_surface(&root, surface)?;
    Ok((root, conn))
}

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
