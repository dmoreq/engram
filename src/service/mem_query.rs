//! Memory queries: ranked FTS search, `--all` listings, multi-store merge,
//! stale-ref checks, and row rendering.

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
) -> Result<ArmOut> {
    let MemAction::Query {
        terms,
        all,
        reference,
        kind,
        scope,
        limit,
        include_superseded,
        global,
        since,
        until,
        local,
        explain,
        max_bytes,
        stale,
    } = action
    else {
        unreachable!("run_mem_query called with non-Query action");
    };
    let (all, limit, include_superseded, global, local, explain, max_bytes, stale) = (
        *all,
        *limit,
        *include_superseded,
        *global,
        *local,
        *explain,
        *max_bytes,
        *stale,
    );
    let (kind, scope, reference, since, until) = (
        kind.as_deref(),
        scope.as_deref(),
        reference.as_deref(),
        since.as_deref(),
        until.as_deref(),
    );
    let store_scope = StoreScope::from_flags(local, global)?;
    let window = crate::memory::time::parse_time_window(since, until, "mem query")?;
    let parsed_kind = crate::memory::parse_kind_filter("mem query", kind)?;
    let parsed_scope = crate::memory::parse_scope_filter("mem query", scope)?;
    let clean_terms: Vec<String> = terms
        .iter()
        .map(|t| t.trim().to_string())
        .filter(|t| !t.is_empty())
        .collect();
    let effective_all = all || clean_terms.is_empty();
    validate_mem_query(&clean_terms, all, effective_all, include_superseded)?;
    if explain && effective_all {
        return Err(EgError::Usage(
            "mem query: --explain requires terms".to_string(),
        ));
    }
    let (root, index_conn) = stale_ref_root_and_conn(root_arg, surface);
    let args = MemQueryArgs {
        terms: &clean_terms,
        all: effective_all,
        limit: limit.clamp(1, crate::memory::MAX_MEM_LIMIT),
        filter: crate::db::MemFilter {
            kind: parsed_kind,
            scope: parsed_scope,
            now: crate::db::unix_now(),
            include_superseded,
            window,
        },
        index_conn: index_conn.as_deref(),
        root: root.as_deref(),
        reference,
        explain,
        max_bytes: max_bytes.map(|b| {
            b.clamp(
                crate::memory::MIN_MEM_MAX_BYTES,
                crate::memory::MAX_MEM_MAX_BYTES,
            )
        }),
        stale,
    };

    match store_scope {
        StoreScope::Local => {
            let conn = open_mem_conn(root_arg, false, crate::db::StoreMode::Query)?;
            query_single_store(&conn, &args, false)
        }
        StoreScope::Global => {
            let conn = open_mem_conn(root_arg, true, crate::db::StoreMode::Query)?;
            query_single_store(&conn, &args, true)
        }
        StoreScope::Merged => {
            let stores = resolve_memory_stores(root_arg)?;
            match (stores.local, stores.global) {
                (None, None) => Err(no_memory_store_error(root_arg)),
                (Some(local), None) => query_single_store(&local, &args, false),
                (None, Some(global)) => query_single_store(&global, &args, true),
                (Some(local), Some(global)) => query_merged_stores(&local, &global, &args),
            }
        }
    }
}

// The ref-status helper lives in the db layer (`crate::db::query_state`)
// so the reuse allowlist can consume it without a query->service edge.
#[cfg(test)]
use crate::db::check_ref_status;
use crate::db::RefStatus;

pub(super) fn check_note_ref_status_cached(
    index_conn: Option<&rusqlite::Connection>,
    root: Option<&Path>,
    canon_root: Option<&Path>,
    row: &crate::db::MemRow,
    cache: &mut std::collections::HashMap<String, crate::db::ResolvedRef>,
) -> RefStatus {
    if row.refs.trim().is_empty() {
        return RefStatus::Valid;
    }
    let anchor = row.anchor();
    let mut has_modified = false;
    for r in row.refs.split_whitespace() {
        let resolved = cache
            .entry(r.to_string())
            .or_insert_with(|| {
                crate::db::resolve_ref_detail_with_canon(index_conn, root, canon_root, r, anchor)
            })
            .with_anchor(anchor);
        match resolved.status {
            RefStatus::Broken => return RefStatus::Broken,
            RefStatus::Modified => has_modified = true,
            RefStatus::Valid | RefStatus::Unverified => {}
        }
    }
    if has_modified {
        RefStatus::Modified
    } else {
        RefStatus::Valid
    }
}

/// The `[global] [stale-ref]` store markers shared by `mem get` output and
/// the listing tag builder, so the suffix order cannot drift.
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

/// The `[superseded]`/`[global]`/`[stale-ref]` listing tag for one row, shared
/// by the single-store and merged listings so the markers cannot drift.
pub(super) fn mem_row_tag(row: &crate::db::MemRow, is_global: bool, status: RefStatus) -> String {
    let mut tag = String::new();
    if row.superseded_by.is_some() {
        tag.push_str(" [superseded]");
    }
    tag.push_str(&store_tags(is_global, status, &row.source));
    tag
}

/// The caveated empty error for the `--all` listing, keyed on whether the
/// listing extended to superseded revisions.
fn mem_all_empty(include_superseded: bool) -> EgError {
    mem_empty(if include_superseded {
        "memory store has no notes"
    } else {
        "memory store has no current notes"
    })
}

/// The listing tail shared by the single-store and merged queries: the
/// empty guard with the caller's caveated error, the cap, the per-store
/// tag, and the journal. Each row carries its store marker (`true` = global).
fn render_mem_rows(
    rows: Vec<(crate::db::MemRow, bool)>,
    args: &MemQueryArgs<'_>,
    explain: Option<&std::collections::HashMap<(bool, i64), String>>,
    empty_error: impl FnOnce() -> EgError,
) -> Result<ArmOut> {
    if rows.is_empty() {
        return Err(empty_error());
    }
    let mut ref_cache = std::collections::HashMap::new();
    let canon_root = args.root.and_then(|r| std::fs::canonicalize(r).ok());
    let tagged_rows: Vec<(crate::db::MemRow, bool, Option<RefStatus>)> = if args.stale {
        let filtered: Vec<_> = rows
            .into_iter()
            .filter_map(|(row, is_global)| {
                let status = check_note_ref_status_cached(
                    args.index_conn,
                    args.root,
                    canon_root.as_deref(),
                    &row,
                    &mut ref_cache,
                );
                matches!(status, RefStatus::Broken | RefStatus::Modified).then_some((
                    row,
                    is_global,
                    Some(status),
                ))
            })
            .collect();
        if filtered.is_empty() {
            return Err(mem_empty("no stale memory notes found"));
        }
        filtered
    } else {
        rows.into_iter()
            .map(|(row, is_global)| (row, is_global, None))
            .collect()
    };
    let total = tagged_rows.len();
    let shown = total.min(args.limit);
    let rendered: Vec<String> = tagged_rows
        .iter()
        .take(shown)
        .map(|(row, is_global, cached_status)| {
            let status = cached_status.unwrap_or_else(|| {
                check_note_ref_status_cached(
                    args.index_conn,
                    args.root,
                    canon_root.as_deref(),
                    row,
                    &mut ref_cache,
                )
            });
            let mut line =
                crate::memory::render_row_tagged(row, &mem_row_tag(row, *is_global, status));
            if let Some(map) = explain {
                if let Some(why) = map.get(&(*is_global, row.id)) {
                    line.push_str("\n  why: ");
                    line.push_str(why);
                }
            }
            line
        })
        .collect();
    Ok(render_mem_list(&rendered, total, shown, args.max_bytes))
}

/// The ranked tail shared by the single-store and merged listings: filter
/// `--ref` before fusion, fuse, cap, render with the per-candidate store tag,
/// and journal.
fn render_ranked(
    candidates: Vec<crate::memory::Candidate>,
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
    let explain = args.explain.then(|| {
        super::explain::build(
            &candidates,
            &args.terms.join(" "),
            args.filter.now,
            args.index_conn.is_some(),
        )
    });
    let fused = crate::memory::fuse(candidates);
    render_mem_rows(
        fused
            .into_iter()
            .map(|cand| (cand.row, cand.is_global))
            .collect(),
        args,
        explain.as_ref(),
        || mem_empty(&format!("no memory matches '{}'", args.terms.join(" "))),
    )
}

/// The `--all` listing tail shared by the single-store and merged queries:
/// the caveated empty error keyed on superseded revisions.
fn render_all_rows(
    rows: Vec<(crate::db::MemRow, bool)>,
    args: &MemQueryArgs<'_>,
) -> Result<ArmOut> {
    let rows: Vec<_> = if let Some(target_ref) = args.reference {
        rows.into_iter()
            .filter(|(row, _)| crate::memory::ref_matches_target(&row.refs, target_ref))
            .collect()
    } else {
        rows
    };
    render_mem_rows(rows, args, None, || {
        mem_all_empty(args.filter.include_superseded)
    })
}

fn query_single_store(
    conn: &rusqlite::Connection,
    args: &MemQueryArgs<'_>,
    is_global: bool,
) -> Result<ArmOut> {
    if args.all {
        let rows = crate::db::memory_current_rows_with_refs(
            conn,
            &args.filter,
            None,
            args.reference.is_some(),
        )?;
        return render_all_rows(rows.into_iter().map(|row| (row, is_global)).collect(), args);
    }
    let joined = args.terms.join(" ");
    let candidates = mem_ranked(conn, &joined, &args.filter, is_global)?;
    render_ranked(candidates, args)
}

/// Local-first `--all` merge of the two stores: local current rows, then
/// global rows whose key the local store does not carry, newest first with
/// the key as tie-breaker. Each row keeps its store marker.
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
    combined.sort_by(|(a, _), (b, _)| {
        b.created_at
            .cmp(&a.created_at)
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
        return render_all_rows(combined, args);
    }
    let joined = args.terms.join(" ");
    let mut combined = mem_ranked(local_conn, &joined, &args.filter, false)?;
    crate::memory::normalize_lex_per_store(&mut combined);
    let seen_keys: std::collections::HashSet<String> =
        combined.iter().map(|c| c.row.key.clone()).collect();
    let mut global = mem_ranked(global_conn, &joined, &args.filter, true)?;
    crate::memory::normalize_lex_per_store(&mut global);
    // One batched existence probe replaces the per-candidate `memory_get`
    // (N+1 with a revision COUNT per key): only keys the local ranking has
    // not already surfaced need the shadowing check.
    let probe: Vec<String> = global
        .iter()
        .map(|c| c.row.key.clone())
        .filter(|key| !seen_keys.contains(key))
        .collect();
    let local_keys: std::collections::HashSet<String> =
        crate::db::memory_current_keys(local_conn, &probe, &args.filter.window, args.filter.now)?
            .into_iter()
            .collect();
    for c in global {
        if seen_keys.contains(&c.row.key) || local_keys.contains(&c.row.key) {
            continue;
        }
        combined.push(c);
    }
    render_ranked(combined, args)
}

/// Reject the flag combinations the two query modes cannot serve.
fn validate_mem_query(
    terms: &[String],
    explicit_all: bool,
    effective_all: bool,
    include_superseded: bool,
) -> Result<()> {
    if explicit_all && !terms.is_empty() {
        return Err(EgError::Usage(
            "mem query: --all and terms are mutually exclusive".to_string(),
        ));
    }
    // Superseded rows participate in the explicit listing only; the
    // ranked resolver keeps supersession-at-result-time exclusion.
    if include_superseded && !effective_all {
        return Err(EgError::Usage(
            "mem query: --include-superseded requires --all".to_string(),
        ));
    }
    Ok(())
}

mod render;
pub(super) use render::render_mem_hit;
use render::render_mem_list;

#[cfg(test)]
mod tests;
