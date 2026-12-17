//! Bidirectional AST graph -> memory surfacing: appends up to 2 direct
//! 0-hop and up to 1 high-centrality 1-hop valid anchored gotcha/decision
//! notes to `context`, `impact`, `impact --diff`, `callers`, and `symbols --ranked`.

use std::collections::HashSet;

use crate::db::{
    memory_anchored_for_targets, open_memory, resolve_ref_v6, MemRow, RefStatus, StoreLocation,
    StoreMode,
};

use super::QueryCtx;

const MAX_DIRECT_MEMORIES: usize = 2;
const MAX_SURFACED_MEMORIES: usize = 3;
const MAX_ONE_HOP_NEIGHBORS: usize = 5;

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
        "SELECT DISTINCT name, qualname FROM symbols WHERE file_path IN ({}) ORDER BY qualname ASC, file_path ASC, line_start ASC LIMIT 256",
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

fn resolve_seed_symbol_ids(
    conn: &rusqlite::Connection,
    files: &[String],
    expanded_syms: &[String],
) -> Vec<i64> {
    let mut values: Vec<rusqlite::types::Value> = Vec::new();
    let sql = if !expanded_syms.is_empty() {
        let sym_in: Vec<String> = expanded_syms
            .iter()
            .map(|s| {
                values.push(s.clone().into());
                format!("?{}", values.len())
            })
            .collect();
        let sym_list = sym_in.join(",");
        if files.is_empty() {
            format!("SELECT id FROM symbols WHERE qualname IN ({sym_list}) OR name IN ({sym_list}) ORDER BY qualname ASC, file_path ASC, line_start ASC LIMIT 64")
        } else {
            let file_in: Vec<String> = files
                .iter()
                .map(|f| {
                    values.push(f.clone().into());
                    format!("?{}", values.len())
                })
                .collect();
            format!(
                "SELECT id FROM symbols WHERE (qualname IN ({sym_list}) OR name IN ({sym_list})) AND file_path IN ({}) ORDER BY qualname ASC, file_path ASC, line_start ASC LIMIT 64",
                file_in.join(",")
            )
        }
    } else if !files.is_empty() {
        let file_in: Vec<String> = files
            .iter()
            .map(|f| {
                values.push(f.clone().into());
                format!("?{}", values.len())
            })
            .collect();
        format!(
            "SELECT id FROM symbols WHERE file_path IN ({}) ORDER BY qualname ASC, file_path ASC, line_start ASC LIMIT 64",
            file_in.join(",")
        )
    } else {
        return Vec::new();
    };
    let Ok(mut stmt) = conn.prepare(&sql) else {
        return Vec::new();
    };
    let Ok(rows) = stmt.query_map(rusqlite::params_from_iter(values.iter()), |r| {
        r.get::<_, i64>(0)
    }) else {
        return Vec::new();
    };
    rows.flatten().collect()
}

fn high_centrality_one_hop_neighbors(
    conn: &rusqlite::Connection,
    seed_ids: &[i64],
) -> Vec<(String, String, String)> {
    if seed_ids.is_empty() {
        return Vec::new();
    }
    let ph = (1..=seed_ids.len())
        .map(|i| format!("?{i}"))
        .collect::<Vec<_>>()
        .join(",");
    let sql = format!(
        "SELECT n.qualname, n.name,
                CASE WHEN MAX(CASE WHEN e.src_id IN ({ph}) THEN 1 ELSE 0 END) = 1
                     THEN 'callee' ELSE 'caller' END AS rel
         FROM edges e
         JOIN symbols n ON n.id = CASE WHEN e.src_id IN ({ph}) THEN e.dst_id ELSE e.src_id END
         WHERE e.kind = 'calls' AND e.dst_id IS NOT NULL
           AND (e.src_id IN ({ph}) OR e.dst_id IN ({ph}))
           AND n.id NOT IN ({ph})
         GROUP BY n.id
         ORDER BY n.pagerank DESC, n.qualname ASC
         LIMIT {MAX_ONE_HOP_NEIGHBORS}"
    );
    let Ok(mut stmt) = conn.prepare(&sql) else {
        return Vec::new();
    };
    let params: Vec<rusqlite::types::Value> = seed_ids
        .iter()
        .copied()
        .map(rusqlite::types::Value::Integer)
        .collect();
    let Ok(rows) = stmt.query_map(rusqlite::params_from_iter(params.iter()), |r| {
        Ok((
            r.get::<_, String>(0)?,
            r.get::<_, String>(1)?,
            r.get::<_, String>(2)?,
        ))
    }) else {
        return Vec::new();
    };
    rows.flatten().collect()
}

fn has_broken_ref(
    ctx: &QueryCtx<'_>,
    canon_root: Option<&std::path::Path>,
    recs: &[crate::db::MemoryRefRecord],
) -> bool {
    recs.iter().any(|rec| {
        resolve_ref_v6(Some(ctx.conn), Some(ctx.root), canon_root, rec, false) == RefStatus::Broken
    })
}

fn collect_one_hop_memories(
    ctx: &QueryCtx<'_>,
    mem_conn: &rusqlite::Connection,
    canon_root: Option<&std::path::Path>,
    files: &[String],
    expanded_syms: &[String],
    seen_keys: &mut HashSet<String>,
    kept: &mut Vec<(MemRow, Option<(&'static str, String)>)>,
) {
    if kept.len() >= MAX_SURFACED_MEMORIES {
        return;
    }
    let seed_ids = resolve_seed_symbol_ids(ctx.conn, files, expanded_syms);
    if seed_ids.is_empty() {
        return;
    }
    let neighbors = high_centrality_one_hop_neighbors(ctx.conn, &seed_ids);
    for (nqn, nname, rel) in neighbors {
        if kept.len() >= MAX_SURFACED_MEMORIES {
            break;
        }
        let syms = if nname.is_empty() || nname == nqn {
            vec![nqn.clone()]
        } else {
            vec![nqn.clone(), nname]
        };
        let remaining = MAX_SURFACED_MEMORIES - kept.len();
        let Ok(cands) = memory_anchored_for_targets(mem_conn, &[], &syms, &[], remaining) else {
            continue;
        };
        let role = if rel == "callee" { "callee" } else { "caller" };
        for (row, recs, sym_hit) in cands {
            if !sym_hit || seen_keys.contains(&row.key) || has_broken_ref(ctx, canon_root, &recs) {
                continue;
            }
            seen_keys.insert(row.key.clone());
            kept.push((row, Some((role, nqn.clone()))));
            if kept.len() >= MAX_SURFACED_MEMORIES {
                break;
            }
        }
    }
}

/// Append up to 2 direct (0-hop) and up to 3 total (including 1-hop
/// high-centrality) valid anchored `gotcha` / `decision` notes matching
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
    let canon_root = std::fs::canonicalize(ctx.root).ok();
    let mut seen_keys = HashSet::new();
    let mut kept: Vec<(MemRow, Option<(&'static str, String)>)> =
        Vec::with_capacity(MAX_SURFACED_MEMORIES);

    if let Ok(candidates) = memory_anchored_for_targets(
        &mem_conn,
        files,
        &expanded_syms,
        &whole_file_syms,
        MAX_DIRECT_MEMORIES,
    ) {
        for (row, recs, _) in candidates {
            if has_broken_ref(ctx, canon_root.as_deref(), &recs) {
                continue;
            }
            if seen_keys.insert(row.key.clone()) {
                kept.push((row, None));
            }
            if kept.len() >= MAX_DIRECT_MEMORIES {
                break;
            }
        }
    }
    collect_one_hop_memories(
        ctx,
        &mem_conn,
        canon_root.as_deref(),
        files,
        &expanded_syms,
        &mut seen_keys,
        &mut kept,
    );
    if kept.is_empty() {
        return;
    }
    let surfaced_keys: Vec<String> = kept.iter().map(|(r, _)| r.key.clone()).collect();
    crate::journal::set_mem_keys(surfaced_keys, "graph_anchor");
    lines.push(format!("memory ({}):", kept.len()));
    for (row, via) in kept {
        let provenance = match via {
            Some((role, target)) => format!(" (via {role} {})", crate::query::sanitize(&target)),
            None => String::new(),
        };
        lines.push(format!(
            "  key={} [{}]{provenance} ({}B): {} (eg mem get {})",
            row.key,
            row.kind,
            row.body.len(),
            first_line_100(&row.body),
            row.key
        ));
    }
}
