//! Deterministic triage handler for `eg mem triage` and MCP `mem_triage`.

use std::collections::HashMap;
use std::path::Path;

use rusqlite::Connection;

use super::*;
use crate::db::{IndexOpenError, RefFailureKind, RefStatus, ResolvedRef};
use crate::memory::triage::{
    classify_note_pure, render_triage_json, render_triage_text, BrokenRefEntry, GitStats,
    IndexState, SymbolCandidate, TriageItem, TriagePacket, TRIAGE_MAX_LIMIT,
    TRIAGE_MAX_SYMBOL_LOOKUPS,
};

struct RawNote {
    key: String,
    rev: i64,
    kind: String,
    scope: String,
    refs: String,
    created_at: i64,
    anchored_at: i64,
}

fn open_index_with_state(root: Option<&Path>) -> (Option<QueryConn>, IndexState) {
    let Some(r) = root else {
        return (None, IndexState::Missing);
    };
    match crate::db::try_open_index(r) {
        Ok(conn) => (Some(QueryConn::Owned(conn)), IndexState::Ok),
        Err(IndexOpenError::Missing) => (None, IndexState::Missing),
        Err(IndexOpenError::Corrupt) => (None, IndexState::Corrupt),
        Err(IndexOpenError::Schema { .. }) => (None, IndexState::SchemaSkew),
        Err(IndexOpenError::Symlink) => (None, IndexState::SecurityRejected),
    }
}

fn load_active_anchored_notes(
    conn: &Connection,
    key_filter: Option<&str>,
    after_key: Option<&str>,
    now: i64,
) -> Result<Vec<RawNote>> {
    let anchor_expr = if crate::db::column_present(conn, "memories", "anchored_at").unwrap_or(false)
    {
        "anchored_at"
    } else {
        "0"
    };
    let has_expiry = crate::db::column_present(conn, "memories", "expires_at").unwrap_or(false);
    let expiry_pred = if has_expiry {
        "AND (expires_at = 0 OR expires_at > ?1)"
    } else {
        ""
    };
    let key_pred = if key_filter.is_some() {
        "AND key = ?2"
    } else if after_key.is_some() {
        "AND key > ?2"
    } else {
        ""
    };
    let sql = format!(
        "SELECT key, rev, kind, scope, refs, created_at, {anchor_expr}
         FROM memories
         WHERE superseded_by IS NULL {expiry_pred} {key_pred}
         ORDER BY key ASC, rev DESC"
    );
    let mut stmt = conn.prepare(&sql).map_err(crate::db::map_memory_err)?;
    let map_row = |r: &rusqlite::Row<'_>| -> rusqlite::Result<RawNote> {
        Ok(RawNote {
            key: r.get(0)?,
            rev: r.get(1)?,
            kind: r.get(2)?,
            scope: r.get(3)?,
            refs: r.get(4)?,
            created_at: r.get(5)?,
            anchored_at: r.get(6)?,
        })
    };
    let rows = match (has_expiry, key_filter.or(after_key)) {
        (true, Some(k)) => stmt.query_map(rusqlite::params![now, k], map_row),
        (true, None) => stmt.query_map(rusqlite::params![now], map_row),
        (false, Some(k)) => stmt.query_map(rusqlite::params![0i64, k], map_row),
        (false, None) => stmt.query_map([], map_row),
    }
    .map_err(crate::db::map_memory_err)?;

    let mut out = Vec::new();
    for r in rows {
        out.push(r.map_err(crate::db::map_memory_err)?);
    }
    Ok(out)
}

fn like_escape(s: &str) -> String {
    s.replace('\\', "\\\\")
        .replace('%', "\\%")
        .replace('_', "\\_")
}

fn load_local_recalls(root: Option<&Path>) -> HashMap<String, usize> {
    let mut counts = HashMap::new();
    let Some(r) = root else {
        return counts;
    };
    let log_path = crate::journal::usage_log_path(r);
    let Ok(raw) = std::fs::read_to_string(log_path) else {
        return counts;
    };
    for line in raw.lines() {
        let Ok(v) = serde_json::from_str::<serde_json::Value>(line) else {
            continue;
        };
        if v.get("tool").and_then(|x| x.as_str()) == Some("mem_get")
            && v.get("exit_code").and_then(|x| x.as_i64()) == Some(0)
        {
            if let Some(k) = v
                .get("args")
                .and_then(|a| a.get("key"))
                .and_then(|x| x.as_str())
            {
                *counts.entry(k.to_string()).or_insert(0) += 1;
            }
        }
    }
    counts
}

fn lookup_symbol_candidates(iconn: &Connection, token: &str) -> Vec<SymbolCandidate> {
    let clean = crate::db::split_line_suffix(token);
    let stem = Path::new(clean)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or(clean);
    if stem.is_empty() {
        return Vec::new();
    }
    let pattern = format!("%{}%", like_escape(stem));
    let Ok(mut stmt) = iconn.prepare_cached(
        "SELECT qualname, file_path, line_start FROM symbols
         WHERE name = ?1 OR qualname LIKE ?2 ESCAPE '\\'
         ORDER BY qualname ASC, file_path ASC, line_start ASC LIMIT 5",
    ) else {
        return Vec::new();
    };
    let Ok(rows) = stmt.query_map(rusqlite::params![stem, pattern], |r| {
        Ok(SymbolCandidate {
            qualname: r.get(0)?,
            file_path: r.get(1)?,
            line_start: r.get(2)?,
        })
    }) else {
        return Vec::new();
    };
    rows.filter_map(std::result::Result::ok).collect()
}

struct TriageRefCtx<'a> {
    index_conn: Option<&'a Connection>,
    root: Option<&'a Path>,
    canon_root: Option<&'a Path>,
    now: i64,
}

fn resolve_triage_root(root_arg: Option<&Path>, global: bool) -> Option<std::path::PathBuf> {
    if global {
        return None;
    }
    root_arg
        .and_then(|r| crate::walk::discover_root(Some(r)).ok())
        .or_else(|| crate::walk::discover_root(None).ok())
}

fn resolve_note_refs(
    note: &RawNote,
    ctx: &TriageRefCtx<'_>,
    ref_cache: &mut HashMap<String, ResolvedRef>,
) -> Vec<(String, ResolvedRef)> {
    let anchor = note.anchored_at.max(note.created_at);
    let mut resolved = Vec::new();
    for tok in note.refs.split_whitespace() {
        let base = if let Some(cached) = ref_cache.get(tok) {
            cached.clone()
        } else {
            let rr = crate::db::resolve_ref_detail_with_canon(
                ctx.index_conn,
                ctx.root,
                ctx.canon_root,
                tok,
                anchor,
            );
            ref_cache.insert(tok.to_string(), rr.clone());
            rr
        };
        resolved.push((tok.to_string(), base.with_anchor(anchor)));
    }
    resolved
}

fn classify_note_status(resolved: &[(String, ResolvedRef)]) -> Option<RefStatus> {
    if resolved.iter().any(|(_, r)| r.status == RefStatus::Broken) {
        Some(RefStatus::Broken)
    } else if resolved
        .iter()
        .any(|(_, r)| r.status == RefStatus::Modified)
    {
        Some(RefStatus::Modified)
    } else {
        None
    }
}

fn classify_and_build_item(
    note: RawNote,
    ctx: &TriageRefCtx<'_>,
    ref_cache: &mut HashMap<String, ResolvedRef>,
    recalls_map: &HashMap<String, usize>,
) -> Option<TriageItem> {
    if note.refs.trim().is_empty() {
        return None;
    }
    let resolved = resolve_note_refs(&note, ctx, ref_cache);
    let ref_status = classify_note_status(&resolved)?;
    let reason = classify_note_pure(&note.kind, &note.scope, ref_status.as_str(), &resolved)?;

    let mut valid_refs = Vec::new();
    let mut broken_refs = Vec::new();
    for (tok, rr) in &resolved {
        if rr.status == RefStatus::Broken {
            broken_refs.push(BrokenRefEntry {
                token: tok.clone(),
                failure_kind: rr
                    .failure_kind
                    .unwrap_or(RefFailureKind::MissingCodePath)
                    .as_str(),
            });
        } else {
            valid_refs.push(tok.clone());
        }
    }

    let recall_count = recalls_map.get(&note.key).copied().unwrap_or(0);
    Some(TriageItem {
        key: note.key,
        rev: note.rev,
        kind: note.kind,
        scope: note.scope,
        age_days: ((ctx.now - note.created_at).max(0)) / 86_400,
        recall_count,
        ref_status: ref_status.as_str(),
        triage_reason: reason,
        triage_label: reason.label(),
        suggested_action: reason.action(),
        valid_refs,
        broken_refs,
        commit_context: None,
        symbol_candidates: Vec::new(),
    })
}

fn enrich_symbol_candidates(iconn: Option<&Connection>, items: &mut [TriageItem]) {
    let Some(iconn) = iconn else {
        return;
    };
    let mut lookups = 0usize;
    for item in items {
        for br in &item.broken_refs {
            if lookups >= TRIAGE_MAX_SYMBOL_LOOKUPS {
                return;
            }
            if !matches!(
                RefFailureKind::parse(br.failure_kind),
                Some(RefFailureKind::MissingSymbol | RefFailureKind::MissingCodePath)
            ) {
                continue;
            }
            lookups += 1;
            for cand in lookup_symbol_candidates(iconn, &br.token) {
                if !item.symbol_candidates.contains(&cand) && item.symbol_candidates.len() < 5 {
                    item.symbol_candidates.push(cand);
                }
            }
        }
    }
}

fn enrich_git_stats(
    root: Option<&Path>,
    items: &mut [TriageItem],
    global: bool,
    no_git: bool,
) -> GitStats {
    if global {
        return GitStats {
            disabled: true,
            ..Default::default()
        };
    }
    crate::memory::triage::git::enrich_with_git(
        root,
        items,
        no_git,
        crate::memory::triage::git::GitBudget::default(),
    )
}

pub(super) fn run_mem_triage(
    req: &CommandRequest,
    root_arg: Option<&Path>,
    surface: Surface,
) -> Result<ArmOut> {
    let CommandRequest::MemTriage {
        key,
        after_key,
        limit,
        no_git,
        global,
        json,
    } = req
    else {
        unreachable!("run_mem_triage called with a non-triage request")
    };

    let limit = (*limit).clamp(1, TRIAGE_MAX_LIMIT);
    let now = crate::db::unix_now();
    let conn = open_mem_query_conn(root_arg, *global, surface)?;
    let root = resolve_triage_root(root_arg, *global);
    let (index_conn, index_state) = open_index_with_state(root.as_deref());
    let canon_root = root.as_deref().and_then(|r| std::fs::canonicalize(r).ok());

    let raw_notes = load_active_anchored_notes(&conn, key.as_deref(), after_key.as_deref(), now)?;
    if let Some(k) = key.as_deref().filter(|_| raw_notes.is_empty()) {
        return Err(mem_empty(&format!("unknown memory key '{k}'")));
    }

    let recalls_map = if *global {
        HashMap::new()
    } else {
        load_local_recalls(root.as_deref())
    };
    let ref_ctx = TriageRefCtx {
        index_conn: index_conn.as_deref(),
        root: root.as_deref(),
        canon_root: canon_root.as_deref(),
        now,
    };
    let mut ref_cache = HashMap::new();
    let mut all_items: Vec<TriageItem> = raw_notes
        .into_iter()
        .filter_map(|note| classify_and_build_item(note, &ref_ctx, &mut ref_cache, &recalls_map))
        .collect();

    let total_candidates = all_items.len();
    all_items.truncate(limit);
    let omitted_by_limit = total_candidates.saturating_sub(all_items.len());
    let next_after = (omitted_by_limit > 0)
        .then(|| all_items.last().map(|i| i.key.clone()))
        .flatten();

    enrich_symbol_candidates(index_conn.as_deref(), &mut all_items);
    let git_stats = enrich_git_stats(root.as_deref(), &mut all_items, *global, *no_git);

    let shown = all_items.len();
    let packet = TriagePacket {
        schema_version: 1,
        untrusted_data: true,
        store: if *global { "global" } else { "local" },
        index_state,
        git_stats,
        total_candidates,
        shown,
        omitted_count: omitted_by_limit,
        next_after_key: next_after,
        truncated: omitted_by_limit > 0,
        items: all_items,
    };

    crate::journal::record_result(
        crate::journal::OutcomeCounts::of(shown, total_candidates),
        false,
        0,
    );
    let stdout = if *json || surface == Surface::Mcp {
        render_triage_json(packet)
    } else {
        render_triage_text(&packet)
    };
    Ok(ArmOut::plain(stdout, String::new()))
}
