//! Memory queries: ranked FTS search, `--all` listings, multi-store merge,
//! ref-status checks, and row rendering.

use super::*;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum StoreScope {
    Merged,
    Local,
    Global,
}

impl StoreScope {
    pub(super) fn from_flags(local: bool, global: bool) -> Result<Self> {
        match (local, global) {
            (true, true) => Err(EgError::Usage(
                "mem query: --local and --global are mutually exclusive".into(),
            )),
            (true, false) => Ok(StoreScope::Local),
            (false, true) => Ok(StoreScope::Global),
            (false, false) => Ok(StoreScope::Merged),
        }
    }
}

/// Ranked search or the explicit `--all` listing.
pub(super) fn run_mem_query(
    action: &MemAction,
    root_arg: Option<&Path>,
    surface: Surface,
    judge: &mut Option<crate::query::reuse::judge::JudgeSession>,
) -> Result<ArmOut> {
    let MemAction::Query {
        terms,
        all,
        reference,
        kind,
        limit,
        global,
        local,
        max_bytes,
        compact,
        stale,
    } = action
    else {
        unreachable!("run_mem_query called with non-Query action");
    };
    let (all, limit, global, local, max_bytes, compact, stale) =
        (*all, *limit, *global, *local, *max_bytes, *compact, *stale);
    let (kind, reference) = (kind.as_deref(), reference.as_deref());
    let store_scope = StoreScope::from_flags(local, global)?;
    let parsed_kind = crate::memory::parse_kind_filter("mem query", kind)?;
    let clean_terms: Vec<String> = terms
        .iter()
        .map(|t| t.trim().to_string())
        .filter(|t| !t.is_empty())
        .collect();
    if all && !clean_terms.is_empty() {
        return Err(EgError::Usage(
            "mem query: --all and terms are mutually exclusive".to_string(),
        ));
    }
    let effective_all = all || clean_terms.is_empty();
    let (root, index_conn) = stale_ref_root_and_conn(root_arg, surface);
    let canon_root = root.as_deref().and_then(|r| std::fs::canonicalize(r).ok());
    let mut args = MemQueryArgs {
        terms: &clean_terms,
        all: effective_all,
        limit: limit.clamp(1, crate::memory::MAX_MEM_LIMIT),
        filter: crate::db::MemFilter {
            kind: parsed_kind,
            now: crate::db::unix_now(),
        },
        index_conn: index_conn.as_deref(),
        root: root.as_deref(),
        canon_root: canon_root.as_deref(),
        reference,
        max_bytes: max_bytes.map(|b| {
            b.clamp(
                crate::memory::MIN_MEM_MAX_BYTES,
                crate::memory::MAX_MEM_MAX_BYTES,
            )
        }),
        compact,
        stale,
        q_vec: None,
    };
    let joined = clean_terms.join(" ");
    let q_vec = (!stale && !effective_all && !joined.trim().is_empty())
        .then(|| super::mem_embed::embed_query_vector(&joined, judge))
        .flatten();
    args.q_vec = q_vec
        .as_ref()
        .map(|(vec, stamp)| (vec.as_slice(), stamp.as_str()));

    match store_scope {
        StoreScope::Local => {
            let conn = open_mem_conn_for_surface(root_arg, false, surface)?;
            query_single_store(&conn, &args, false)
        }
        StoreScope::Global => {
            let conn = open_mem_conn_for_surface(root_arg, true, surface)?;
            query_single_store(&conn, &args, true)
        }
        StoreScope::Merged => {
            let stores = resolve_memory_stores(root_arg, surface)?;
            match (stores.local, stores.global) {
                (None, None) => Err(no_memory_store_error(root_arg)),
                (Some(local), None) => query_single_store(&local, &args, false),
                (None, Some(global)) => query_single_store(&global, &args, true),
                (Some(local), Some(global)) => query_merged_stores(&local, &global, &args),
            }
        }
    }
}

use crate::db::RefStatus;

pub(super) fn store_tags(is_global: bool, status: RefStatus, source: &str) -> String {
    let mut tag = String::new();
    if source == "import" {
        tag.push_str(" [imported]");
    }
    if is_global {
        tag.push_str(" [global]");
    }
    match status {
        RefStatus::Broken => tag.push_str(" [stale-ref] [broken-ref]"),
        RefStatus::Modified => tag.push_str(" [stale-ref] [modified-ref]"),
        RefStatus::Valid | RefStatus::Unverified => {}
    }
    tag
}

pub(super) fn mem_row_tag(row: &crate::db::MemRow, is_global: bool, status: RefStatus) -> String {
    store_tags(is_global, status, &row.source)
}

type RefsMap = std::collections::HashMap<i64, Vec<crate::db::MemoryRefRecord>>;

/// Ref records of the local-store rows in `rows` (global rows carry none).
fn local_refs_map<'a>(
    local_conn: Option<&rusqlite::Connection>,
    rows: impl Iterator<Item = &'a (crate::db::MemRow, bool)>,
) -> Result<RefsMap> {
    let ids: Vec<i64> = rows
        .filter(|(r, is_g)| !*is_g && !r.refs.is_empty())
        .map(|(r, _)| r.id)
        .collect();
    match (local_conn, ids.is_empty()) {
        (Some(lc), false) => crate::db::memory_refs_for_ids(lc, &ids),
        _ => Ok(RefsMap::new()),
    }
}

/// `--stale`: keep only local rows whose refs are broken or modified.
fn retain_stale_rows(
    rows: &mut Vec<(crate::db::MemRow, bool)>,
    local_conn: Option<&rusqlite::Connection>,
    args: &MemQueryArgs<'_>,
    canon_root: Option<&Path>,
) -> Result<RefsMap> {
    let refs_map = local_refs_map(local_conn, rows.iter())?;
    rows.retain(|(row, is_global)| {
        if *is_global {
            return false;
        }
        let recs = refs_map.get(&row.id).map(Vec::as_slice).unwrap_or(&[]);
        let statuses =
            collect_ref_statuses(args.index_conn, args.root, canon_root, row, recs, false);
        matches!(
            aggregate_ref_status(&statuses),
            RefStatus::Broken | RefStatus::Modified
        )
    });
    Ok(refs_map)
}

/// No row matched: when pinned directives match the query domain, answer with
/// the caveat plus those directives instead of an empty-result error.
fn directives_only_answer(
    local_conn: Option<&rusqlite::Connection>,
    global_conn: Option<&rusqlite::Connection>,
    args: &MemQueryArgs<'_>,
    query_text: &str,
) -> Option<ArmOut> {
    let dir_budget =
        args.max_bytes
            .map_or(crate::service::directives::DEFAULT_DIRECTIVE_BUDGET, |b| {
                b.saturating_sub(crate::memory::MEMORY_CAVEAT.len() + 2)
                    .min(crate::service::directives::DEFAULT_DIRECTIVE_BUDGET)
            });
    let (directives_block, domain_matched_count) =
        crate::service::directives::collect_pinned_directives(
            local_conn,
            global_conn,
            query_text,
            "",
            &std::collections::HashSet::new(),
            dir_budget,
            "  ",
        );
    if domain_matched_count < 1 {
        return None;
    }
    let mut stdout = format!("{}\n", crate::memory::MEMORY_CAVEAT);
    if !directives_block.is_empty()
        && args
            .max_bytes
            .is_none_or(|b| stdout.len() + directives_block.len() < b)
    {
        stdout.push_str(&directives_block);
        stdout.push('\n');
    }
    crate::journal::record_result(crate::journal::OutcomeCounts::uniform(0), false, 0);
    Some(ArmOut::plain(stdout, String::new()))
}

/// Pinned directives not already among the shown rows.
fn shown_directives(
    local_conn: Option<&rusqlite::Connection>,
    global_conn: Option<&rusqlite::Connection>,
    query_text: &str,
    exclude_keys: &std::collections::HashSet<String>,
) -> String {
    crate::service::directives::collect_pinned_directives(
        local_conn,
        global_conn,
        query_text,
        "",
        exclude_keys,
        crate::service::directives::DEFAULT_DIRECTIVE_BUDGET,
        "  ",
    )
    .0
}

/// Render each shown row as its `(full, compact)` text pair with ref-status tags.
fn render_items(
    shown_rows: &[(crate::db::MemRow, bool)],
    args: &MemQueryArgs<'_>,
    canon_root: Option<&Path>,
    refs_map: &RefsMap,
) -> Vec<(String, String)> {
    shown_rows
        .iter()
        .map(|(row, is_global)| {
            let (ic, r, cr, recs) = if *is_global {
                (None, None, None, &[][..])
            } else {
                (
                    args.index_conn,
                    args.root,
                    canon_root,
                    refs_map.get(&row.id).map(Vec::as_slice).unwrap_or(&[]),
                )
            };
            let statuses = collect_ref_statuses(ic, r, cr, row, recs, *is_global);
            let status = aggregate_ref_status(&statuses);
            let tag = mem_row_tag(row, *is_global, status);
            let full = crate::memory::render_row_tagged(row, &tag);
            let summary = crate::memory::render_row_compact(row, false, &tag);
            (full, summary)
        })
        .collect()
}

fn render_mem_rows(
    rows: Vec<(crate::db::MemRow, bool)>,
    local_conn: Option<&rusqlite::Connection>,
    global_conn: Option<&rusqlite::Connection>,
    args: &MemQueryArgs<'_>,
    empty_error: impl FnOnce() -> EgError,
) -> Result<ArmOut> {
    let canon_root = args.canon_root;
    let mut rows = rows;
    let mut preloaded_refs: Option<RefsMap> = None;
    if args.stale && !rows.is_empty() {
        preloaded_refs = Some(retain_stale_rows(&mut rows, local_conn, args, canon_root)?);
    }

    let directives_active = !args.stale && args.reference.is_none() && args.filter.kind.is_none();
    let query_text = args.terms.join(" ");

    if rows.is_empty() {
        if !args.all && directives_active {
            if let Some(arm) = directives_only_answer(local_conn, global_conn, args, &query_text) {
                return Ok(arm);
            }
        }
        return Err(empty_error());
    }

    let total = rows.len();
    let shown = total.min(args.limit);
    let refs_map = match preloaded_refs {
        Some(map) => map,
        None => local_refs_map(local_conn, rows.iter().take(shown))?,
    };
    let items = render_items(&rows[..shown], args, canon_root, &refs_map);
    let directives_block = if directives_active {
        let keys = rows[..shown].iter().map(|(r, _)| r.key.clone()).collect();
        shown_directives(local_conn, global_conn, &query_text, &keys)
    } else {
        String::new()
    };
    Ok(render_mem_list(
        &items,
        total,
        shown,
        args.max_bytes,
        args.compact,
        &directives_block,
    ))
}

fn render_ranked(
    candidates: Vec<crate::memory::Candidate>,
    local_conn: Option<&rusqlite::Connection>,
    global_conn: Option<&rusqlite::Connection>,
    args: &MemQueryArgs<'_>,
) -> Result<ArmOut> {
    let candidates: Vec<_> = if let Some(target_ref) = args.reference {
        candidates
            .into_iter()
            .filter(|c| crate::memory::ref_matches_target(&c.row.refs, target_ref))
            .collect()
    } else {
        candidates
    };
    let fused = crate::memory::fuse(candidates);
    render_mem_rows(
        fused
            .into_iter()
            .map(|cand| (cand.row, cand.is_global))
            .collect(),
        local_conn,
        global_conn,
        args,
        || mem_empty(&format!("no memory matches '{}'", args.terms.join(" "))),
    )
}

fn render_all_rows(
    rows: Vec<(crate::db::MemRow, bool)>,
    local_conn: Option<&rusqlite::Connection>,
    global_conn: Option<&rusqlite::Connection>,
    args: &MemQueryArgs<'_>,
) -> Result<ArmOut> {
    let rows: Vec<_> = if let Some(target_ref) = args.reference {
        rows.into_iter()
            .filter(|(row, _)| crate::memory::ref_matches_target(&row.refs, target_ref))
            .collect()
    } else {
        rows
    };
    render_mem_rows(rows, local_conn, global_conn, args, || {
        mem_empty("memory store has no notes")
    })
}

fn query_single_store(
    conn: &rusqlite::Connection,
    args: &MemQueryArgs<'_>,
    is_global: bool,
) -> Result<ArmOut> {
    let local_conn = (!is_global).then_some(conn);
    let global_conn = is_global.then_some(conn);
    if args.all {
        let rows = crate::db::memory_current_rows_with_refs(
            conn,
            &args.filter,
            None,
            args.reference.is_some(),
        )?;
        return render_all_rows(
            rows.into_iter().map(|row| (row, is_global)).collect(),
            local_conn,
            global_conn,
            args,
        );
    }
    let joined = args.terms.join(" ");
    let candidates = mem_ranked(conn, &joined, args, is_global)?;
    render_ranked(candidates, local_conn, global_conn, args)
}

fn merge_all_rows(
    local_conn: &rusqlite::Connection,
    global_conn: &rusqlite::Connection,
    filter: &crate::db::MemFilter,
    require_refs: bool,
) -> Result<Vec<(crate::db::MemRow, bool)>> {
    let local_rows =
        crate::db::memory_current_rows_with_refs(local_conn, filter, None, require_refs)?;
    let global_rows =
        crate::db::memory_current_rows_with_refs(global_conn, filter, None, require_refs)?;
    let mut seen_keys = std::collections::HashSet::new();
    let mut combined = Vec::new();
    for row in local_rows {
        seen_keys.insert(row.key.clone());
        combined.push((row, false));
    }
    for row in global_rows {
        if !seen_keys.contains(&row.key) {
            combined.push((row, true));
        }
    }
    combined.sort_by(|(a, a_global), (b, b_global)| {
        a_global
            .cmp(b_global)
            .then_with(|| b.updated_at.cmp(&a.updated_at))
            .then_with(|| a.key.cmp(&b.key))
    });
    Ok(combined)
}

fn query_merged_stores(
    local_conn: &rusqlite::Connection,
    global_conn: &rusqlite::Connection,
    args: &MemQueryArgs<'_>,
) -> Result<ArmOut> {
    if args.all {
        let combined = merge_all_rows(
            local_conn,
            global_conn,
            &args.filter,
            args.reference.is_some(),
        )?;
        return render_all_rows(combined, Some(local_conn), Some(global_conn), args);
    }
    let joined = args.terms.join(" ");
    let mut combined = mem_ranked(local_conn, &joined, args, false)?;
    let seen_keys: std::collections::HashSet<String> =
        combined.iter().map(|c| c.row.key.clone()).collect();
    let global = mem_ranked(global_conn, &joined, args, true)?;
    let probe: Vec<String> = global
        .iter()
        .map(|c| c.row.key.clone())
        .filter(|key| !seen_keys.contains(key))
        .collect();
    let local_keys: std::collections::HashSet<String> =
        crate::db::memory_current_keys(local_conn, &probe)?
            .into_iter()
            .collect();
    for c in global {
        if seen_keys.contains(&c.row.key) || local_keys.contains(&c.row.key) {
            continue;
        }
        combined.push(c);
    }
    render_ranked(combined, Some(local_conn), Some(global_conn), args)
}

mod render;
pub(super) use render::render_mem_hit;
use render::render_mem_list;

#[cfg(test)]
mod tests;
