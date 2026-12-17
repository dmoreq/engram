//! Call-graph queries: imports, callers, callees, context.

use super::*;
use crate::db::EDGE_SRC_FILE_JOIN;

mod context;
mod ego;
mod frame;
mod graph;

pub use self::context::{context, context_many, ContextOpts};
pub use self::graph::{callees, callers, GraphQueryOpts};

pub fn imports(ctx: &QueryCtx<'_>, file: &str, limit: usize) -> Result<QueryOutput> {
    let QueryCtx { conn, root } = *ctx;
    let limit = clamp_limit(limit)?;
    let norm = normalize_repo_path(root, file);
    let rel = indexed_file_opt(conn, &norm)?.ok_or_else(|| EgError::not_indexed(file))?;
    let total: usize = conn.query_row(
        &format!(
            "SELECT COUNT(*) FROM edges e
         {EDGE_SRC_FILE_JOIN}
         WHERE f.path = ?1 AND e.kind = '{}'",
            EdgeKind::Imports.as_str()
        ),
        [&rel],
        |r| r.get::<_, i64>(0),
    )? as usize;
    if total == 0 {
        return Err(EgError::NoResultsCaveated {
            caveat: IMPORTS_CAVEAT,
            detail: "0 imports found (external and unresolved imports are omitted)".to_string(),
        });
    }
    let sql = format!(
        "SELECT e.site_line, e.dst_name FROM edges e
         {EDGE_SRC_FILE_JOIN}
         WHERE f.path = ?1 AND e.kind = '{}'
         ORDER BY e.site_line, e.dst_name LIMIT ?2",
        EdgeKind::Imports.as_str()
    );
    let mut stmt = conn.prepare(&sql)?;
    let rows = stmt.query_map(rusqlite::params![rel, limit as i64], |r| {
        Ok(Pointer {
            file: rel.clone(),
            line: r.get(0)?,
            tag: "",
            detail: r.get(1)?,
            section: "",
        })
    })?;
    let mut out = collect_output(ctx, rows, limit, total)?;
    prepend_header(&mut out, IMPORTS_CAVEAT);
    Ok(out)
}

/// Resolve a query name to target ids, failing on a missing or ambiguous
/// name. `role` labels the candidate list for the two `path` endpoints.
fn resolve_targets(
    ctx: &QueryCtx<'_>,
    name: &str,
    role: Option<&'static str>,
) -> Result<(Vec<i64>, Vec<NameCandidate>)> {
    let (ids, cands) = target_ids(ctx.conn, ctx.root, name)?;
    if ids.is_empty() {
        crate::journal::set_outcome("miss");
        return Err(EgError::NoResults(symbol_not_found_for(ctx, name)));
    }
    if cands.len() > 1 {
        let is_qualified = name.contains('.') || name.contains("::");
        let same_file_and_qn = cands
            .first()
            .is_some_and(|first| cands.iter().all(|c| c.0 == first.0 && c.2 == first.2));
        if is_qualified && same_file_and_qn {
            return Ok((ids, cands));
        }
        // CUJ4: no merged-silent result; name the Class.method form. The
        // candidate list travels IN the error so non-CLI surfaces render it.
        return Err(EgError::Ambiguous {
            name: name.to_string(),
            total: ids.len(),
            candidates: cands,
            role,
        });
    }
    Ok((ids, cands))
}

fn symbol_not_found_for(ctx: &QueryCtx<'_>, name: &str) -> String {
    let trimmed = name.trim();
    if !trimmed.contains('/')
        && !trimmed.contains(' ')
        && ![".py", ".rs", ".ts", ".tsx", ".js", ".jsx"]
            .iter()
            .any(|ext| trimmed.ends_with(ext))
    {
        if let Some((parent, field)) = trimmed.rsplit_once('.') {
            if !parent.is_empty()
                && !field.is_empty()
                && has_indexed_type(ctx.conn, ctx.root, parent)
            {
                return format!(
                    "symbol '{}' not in index (engram indexes callables and types, not field accesses on '{}' — grep for '.{}' instead)",
                    sanitize(name),
                    sanitize(parent),
                    sanitize(field)
                );
            }
        }
    }
    let mut msg = symbol_not_found_msg(name);
    if !trimmed.contains('/') && !trimmed.contains(' ') {
        if let Some(hint) = fts_did_you_mean(ctx.conn, trimmed) {
            msg.push_str(&hint);
        }
    }
    msg
}

fn fts_did_you_mean(conn: &Connection, name: &str) -> Option<String> {
    let toks: Vec<String> = crate::extract::split_ident(name)
        .split_whitespace()
        .take(8)
        .map(|t| format!("\"{}\"*", t.replace('"', "")))
        .collect();
    if toks.is_empty() {
        return None;
    }
    let expr = toks.join(" OR ");
    let sql = format!(
        "SELECT s.qualname, {} AS callers
         FROM symbols_fts ft
         JOIN symbols s ON s.id = ft.rowid
         WHERE symbols_fts MATCH ?1 AND s.kind != '{}'
         ORDER BY bm25(symbols_fts), s.qualname
         LIMIT 3",
        db::CALLER_COUNT_SQL,
        SymbolKind::Module.as_str(),
    );
    let mut stmt = conn.prepare(&sql).ok()?;
    let rows: Vec<String> = stmt
        .query_map([expr], |r| {
            let qn: String = r.get(0)?;
            let callers: i64 = r.get(1)?;
            Ok(format!("{} [callers={callers}]", sanitize(&qn)))
        })
        .ok()?
        .flatten()
        .collect();
    if rows.is_empty() {
        None
    } else {
        Some(format!(" (did you mean: {}?)", rows.join(", ")))
    }
}

fn has_indexed_type(conn: &Connection, root: &Path, parent: &str) -> bool {
    let Ok((ids, _)) = target_ids(conn, root, parent) else {
        return false;
    };
    if ids.is_empty() {
        return false;
    }
    let placeholders = crate::db::sql_placeholders(ids.len());
    let sql = format!(
        "SELECT 1 FROM symbols WHERE id IN ({placeholders}) AND kind IN ('{}', '{}', '{}') LIMIT 1",
        SymbolKind::Class.as_str(),
        SymbolKind::Trait.as_str(),
        SymbolKind::Interface.as_str(),
    );
    let params = id_params(&ids);
    conn.query_row(&sql, rusqlite::params_from_iter(params.iter()), |_| Ok(()))
        .is_ok()
}

fn symbol_not_found_msg(name: &str) -> String {
    let mut msg = format!("symbol '{name}' not in index");
    let trimmed = name.trim();
    if trimmed.contains('/')
        || [".py", ".rs", ".ts", ".tsx", ".js", ".jsx"]
            .iter()
            .any(|ext| trimmed.ends_with(ext))
    {
        msg.push_str(" (hint: for file symbols use 'eg symbols <path>')");
    } else if trimmed.contains(' ') {
        msg.push_str(" (hint: for keyword search use 'eg search \"<terms>\"')");
    }
    msg
}
