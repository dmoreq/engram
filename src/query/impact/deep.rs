//! Depth > 1 reverse BFS traversal and the bounded per-file record store.

use super::*;

struct TraversalState {
    /// Keyed by `(file, is_test && split_tests)` so `--split-tests` separates
    /// production and test callers of one file while default mode stays 1 row/file.
    records: std::collections::HashMap<(String, bool), (usize, i64)>,
    /// Distinct files reached; the BFS cap is a file count, not a row count.
    files: HashSet<String>,
    frontier: Vec<i64>,
    visited: HashSet<i64>,
    split_tests: bool,
}

impl TraversalState {
    fn new(split_tests: bool) -> Self {
        Self {
            records: std::collections::HashMap::new(),
            files: HashSet::new(),
            frontier: Vec::new(),
            visited: HashSet::new(),
            split_tests,
        }
    }

    fn insert(&mut self, path: String, is_test: bool, depth: usize, line: i64) {
        self.files.insert(path.clone());
        let entry = self
            .records
            .entry((path, is_test && self.split_tests))
            .or_insert((depth, line));
        if (depth, line) < *entry {
            *entry = (depth, line);
        }
    }
}

/// Seed the BFS with depth-1 records and the initial frontier in one query.
fn seed_impact(conn: &Connection, ctx: &ImpactCtx<'_>, state: &mut TraversalState) -> Result<()> {
    let symbol_scoped = !ctx.target_ids.is_empty();
    state.visited = if symbol_scoped {
        ctx.target_ids.iter().copied().collect()
    } else {
        file_symbol_ids(conn, ctx.rel)?.into_iter().collect()
    };
    let kind_sql = ctx.kind_sql;
    let dst_filter = if ctx.target_ids.is_empty() {
        String::new()
    } else {
        let ids: Vec<String> = ctx.target_ids.iter().map(i64::to_string).collect();
        format!(" AND e.dst_id IN ({})", ids.join(","))
    };
    let sql = format!(
        "SELECT e.src_id, MIN(e.site_line), s.file_path, MAX(s.is_test), s.kind
         FROM edges e
         {IMPACT_DST_JOIN}
         {EDGE_SRC_JOIN}
         WHERE ds.file_path = ?1{dst_filter} AND e.kind IN ({kind_sql})
         GROUP BY e.src_id",
    );
    let mut stmt = conn.prepare(&sql)?;
    let rows = stmt.query_map([ctx.rel], |r| {
        Ok((
            r.get::<_, i64>(0)?,
            r.get::<_, i64>(1)?,
            r.get::<_, String>(2)?,
            r.get::<_, i64>(3)? != 0,
            r.get::<_, String>(4)?,
        ))
    })?;
    for row in rows {
        let (src_id, line, path, is_test, kind) = row?;
        if !(symbol_scoped && path == ctx.rel) {
            state.insert(path, is_test, 1, line);
        }
        if !(symbol_scoped && kind == "module") && state.visited.insert(src_id) {
            state.frontier.push(src_id);
        }
    }
    Ok(())
}

/// Expand deeper levels until the cap, an empty frontier, or the known file count.
fn walk_levels(conn: &Connection, ctx: &ImpactCtx<'_>, state: &mut TraversalState) -> Result<bool> {
    let total_files = impact_source_files(conn, ctx)?;
    for d in 2..=ctx.depth {
        if (!ctx.split_tests && state.files.len() >= total_files) || state.frontier.is_empty() {
            return Ok(false);
        }
        let next = level_impact(conn, ctx, state, d)?;
        if next.is_empty() {
            return Ok(false);
        }
        state.frontier = next;
    }
    if (ctx.split_tests || state.files.len() < total_files) && !state.frontier.is_empty() {
        return has_unvisited_in_edge(conn, ctx, &state.frontier, &state.visited);
    }
    Ok(false)
}

fn has_unvisited_in_edge(
    conn: &Connection,
    ctx: &ImpactCtx<'_>,
    frontier: &[i64],
    visited: &HashSet<i64>,
) -> Result<bool> {
    let kind_sql = ctx.kind_sql;
    let mut found = false;
    crate::db::for_each_chunk(conn, frontier, |conn, placeholders, chunk| {
        if found {
            return Ok(());
        }
        let sql = format!(
            "SELECT DISTINCT e.src_id FROM edges e
             WHERE e.dst_id IN ({placeholders}) AND e.kind IN ({kind_sql})"
        );
        let mut stmt = conn.prepare(&sql)?;
        let params = id_params(chunk);
        let rows = stmt.query_map(rusqlite::params_from_iter(params.iter()), |r| {
            r.get::<_, i64>(0)
        })?;
        for r in rows {
            if !visited.contains(&r?) {
                found = true;
                break;
            }
        }
        Ok(())
    })?;
    Ok(found)
}

/// Depth > 1: reverse BFS. R1 is the exact depth-1 edge set; deeper levels
/// expand from R1's source symbols, so deeper search is monotone.
pub(super) fn impact_deep(qctx: &QueryCtx<'_>, ctx: &ImpactCtx<'_>) -> Result<QueryOutput> {
    let conn = qctx.conn;
    let mut state = TraversalState::new(ctx.split_tests);
    seed_impact(conn, ctx, &mut state)?;
    let truncated = walk_levels(conn, ctx, &mut state)?;
    let total = state.records.len();
    if total == 0 {
        return Err(impact_no_results(ctx));
    }
    let mut entries: Vec<((String, bool), (usize, i64))> = state.records.into_iter().collect();
    if ctx.split_tests {
        entries.sort_by(|a, b| a.0 .1.cmp(&b.0 .1).then_with(|| a.0 .0.cmp(&b.0 .0)));
    } else {
        entries.sort_by(|a, b| a.0.cmp(&b.0));
    }
    entries.truncate(ctx.limit);
    let split = ctx.split_tests;
    let pointers: Vec<Pointer> = entries
        .into_iter()
        .map(|((file, is_test), (_, line))| Pointer {
            file,
            line,
            tag: "",
            detail: String::new(),
            section: row_section(is_test, split),
        })
        .collect();
    let out = collect_output(qctx, pointers.into_iter().map(Ok), ctx.limit, total)?;
    let mut out = impact_with_caveat(out, ctx.caveat, ctx.extended);
    if truncated {
        let header = out.header.get_or_insert_with(String::new);
        header.push_str(&format!(
            "\neg: depth cap {} reached; deeper dependents may exist",
            ctx.depth
        ));
    }
    Ok(out)
}

/// Exact upper bound on files that can be an edge source for the selected
/// kinds. Single-kind and all-kind queries read the build-time meta counters;
/// mixed 2-kind subsets fall back to an edge scan. The calls-only case must
/// include module-level call sites: a module symbol can be a `calls` edge source.
fn impact_source_files(conn: &Connection, ctx: &ImpactCtx<'_>) -> Result<usize> {
    let kind_sql = ctx.kind_sql;
    let key = match ctx.kinds {
        [kind] => match *kind {
            EdgeKind::Calls => Some(db::meta_keys::EDGE_CALLS_SRC_FILES),
            EdgeKind::Imports => Some(db::meta_keys::EDGE_IMPORTS_SRC_FILES),
            EdgeKind::Inherits => Some(db::meta_keys::EDGE_INHERITS_SRC_FILES),
            _ => None,
        },
        _ if ctx.kinds.len() == 3
            && ctx.kinds.iter().all(|k| {
                matches!(*k, EdgeKind::Calls | EdgeKind::Imports | EdgeKind::Inherits)
            }) =>
        {
            Some(db::meta_keys::EDGE_ALL_SRC_FILES)
        }
        _ => None,
    };
    if let Some(key) = key {
        if let Some(value) = db::meta_get(conn, key) {
            if let Ok(n) = value.parse::<usize>() {
                return Ok(n);
            }
        }
    }
    Ok(conn.query_row(
        &format!(
            "SELECT COUNT(DISTINCT s.file_path) FROM edges e
             {EDGE_SRC_JOIN}
             WHERE e.kind IN ({kind_sql})"
        ),
        [],
        |r| r.get::<_, i64>(0),
    )? as usize)
}

fn level_impact(
    conn: &Connection,
    ctx: &ImpactCtx<'_>,
    state: &mut TraversalState,
    depth: usize,
) -> Result<Vec<i64>> {
    let kind_sql = ctx.kind_sql;
    if state.frontier.is_empty() {
        return Ok(Vec::new());
    }
    let frontier = std::mem::take(&mut state.frontier);
    let mut next = Vec::new();
    let symbol_scoped = !ctx.target_ids.is_empty();
    crate::db::for_each_chunk(conn, &frontier, |conn, placeholders, chunk| {
        let sql = format!(
            "SELECT e.src_id, e.site_line, s.file_path, s.is_test, s.kind
             FROM edges e
             {EDGE_SRC_JOIN}
             WHERE e.dst_id IN ({placeholders}) AND e.kind IN ({kind_sql})"
        );
        let mut stmt = conn.prepare(&sql)?;
        let params = id_params(chunk);
        let rows = stmt.query_map(rusqlite::params_from_iter(params.iter()), |r| {
            Ok((
                r.get::<_, i64>(0)?,
                r.get::<_, i64>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, i64>(3)? != 0,
                r.get::<_, String>(4)?,
            ))
        })?;
        for r in rows {
            let (src, line, path, is_test, kind) = r?;
            if path != ctx.rel {
                state.insert(path, is_test, depth, line);
            }
            if !(symbol_scoped && kind == "module") && state.visited.insert(src) {
                next.push(src);
            }
        }
        Ok(())
    })?;
    Ok(next)
}

/// Symbol ids defined by one indexed file (the impact BFS seed set).
fn file_symbol_ids(conn: &Connection, rel: &str) -> Result<Vec<i64>> {
    let mut stmt = conn.prepare("SELECT s.id FROM symbols s WHERE s.file_path = ?1")?;
    let rows = stmt.query_map([rel], |r| r.get(0))?;
    Ok(rows.collect::<std::result::Result<_, _>>()?)
}
