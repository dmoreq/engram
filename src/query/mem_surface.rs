//! Bidirectional AST graph -> memory surfacing: appends up to 2 valid
//! anchored gotcha/decision notes to `context`, `impact`, and `impact --diff`.

use crate::db::{
    memory_anchored_for_targets, open_memory, resolve_ref_v6, MemRow, RefStatus, StoreLocation,
    StoreMode,
};

use super::QueryCtx;

const MAX_SURFACED_MEMORIES: usize = 2;

fn first_line_100(body: &str) -> String {
    let raw = body
        .lines()
        .map(str::trim)
        .find(|l| !l.is_empty())
        .unwrap_or("");
    if raw.chars().count() > 100 {
        let mut s: String = raw.chars().take(97).collect();
        s.push_str("...");
        s
    } else {
        raw.to_string()
    }
}

fn expand_target_symbols(symbols: &[String]) -> Vec<String> {
    let mut out = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for s in symbols {
        let norm = s.trim().replace("::", ".");
        if !norm.is_empty() && seen.insert(norm.clone()) {
            out.push(norm.clone());
        }
        if let Some((_, short)) = norm.rsplit_once('.') {
            if !short.is_empty() && seen.insert(short.to_string()) {
                out.push(short.to_string());
            }
        }
    }
    out
}

fn query_whole_file_symbols(conn: &rusqlite::Connection, files: &[String]) -> Vec<String> {
    if files.is_empty() {
        return Vec::new();
    }
    let placeholders: Vec<String> = (1..=files.len()).map(|i| format!("?{i}")).collect();
    let sql = format!(
        "SELECT DISTINCT name, qualname FROM symbols WHERE file_path IN ({}) LIMIT 256",
        placeholders.join(",")
    );
    let Ok(mut stmt) = conn.prepare(&sql) else {
        return Vec::new();
    };
    let params: Vec<rusqlite::types::Value> = files.iter().cloned().map(Into::into).collect();
    let Ok(rows) = stmt.query_map(rusqlite::params_from_iter(params.iter()), |r| {
        Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
    }) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for row in rows.flatten() {
        if !row.0.is_empty() && seen.insert(row.0.clone()) {
            out.push(row.0);
        }
        if !row.1.is_empty() && seen.insert(row.1.clone()) {
            out.push(row.1);
        }
    }
    out
}

/// Append up to 2 valid anchored `gotcha` / `decision` notes matching
/// `files` or `symbols` to `lines`. When no valid notes match (or the local
/// memory DB is absent/unreadable), leaves `lines` untouched (0 extra bytes).
pub fn append_anchored_memories(
    ctx: &QueryCtx<'_>,
    files: &[String],
    symbols: &[String],
    lines: &mut Vec<String>,
) {
    if files.is_empty() && symbols.is_empty() {
        return;
    }
    let Ok(mem_conn) = open_memory(StoreLocation::Local(ctx.root), StoreMode::Query) else {
        return;
    };
    let expanded_syms = expand_target_symbols(symbols);
    let whole_file_syms = if expanded_syms.is_empty() {
        query_whole_file_symbols(ctx.conn, files)
    } else {
        Vec::new()
    };
    let Ok(candidates) = memory_anchored_for_targets(
        &mem_conn,
        files,
        &expanded_syms,
        &whole_file_syms,
        MAX_SURFACED_MEMORIES,
    ) else {
        return;
    };
    if candidates.is_empty() {
        return;
    }
    let canon_root = std::fs::canonicalize(ctx.root).ok();
    let mut kept: Vec<MemRow> = Vec::with_capacity(MAX_SURFACED_MEMORIES);
    for (row, recs, _) in candidates {
        let any_broken = recs.iter().any(|rec| {
            resolve_ref_v6(
                Some(ctx.conn),
                Some(ctx.root),
                canon_root.as_deref(),
                rec,
                false,
            ) == RefStatus::Broken
        });
        if any_broken {
            continue;
        }
        kept.push(row);
        if kept.len() >= MAX_SURFACED_MEMORIES {
            break;
        }
    }
    if kept.is_empty() {
        return;
    }
    lines.push(format!("memory ({}):", kept.len()));
    for row in kept {
        lines.push(format!(
            "  key={} [{}] ({}B): {} (eg mem get {})",
            row.key,
            row.kind,
            row.body.len(),
            first_line_100(&row.body),
            row.key
        ));
    }
}
