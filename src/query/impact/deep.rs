//! Depth > 1 reverse BFS traversal and the bounded per-file record store.

use super::*;

struct TraversalState {
    records: std::collections::HashMap<String, (usize, i64)>,
    frontier: Vec<i64>,
    visited: HashSet<i64>,
}

impl TraversalState {
    fn new() -> Self {
        Self {
            records: std::collections::HashMap::new(),
            frontier: Vec::new(),
            visited: HashSet::new(),
        }
    }

    fn insert(&mut self, path: String, depth: usize, line: i64) {
        let entry = self.records.entry(path).or_insert((depth, line));
        if (depth, line) < *entry {
            *entry = (depth, line);
        }
    }
}

/// Seed the BFS with depth-1 records and the initial frontier in one query.
fn seed_impact(conn: &Connection, ctx: &ImpactCtx<'_>, state: &mut TraversalState) -> Result<()> {
    state.visited = file_symbol_ids(conn, ctx.rel)?.into_iter().collect();
    let kind_sql = ctx.kind_sql;
    let sql = format!(
        "SELECT e.src_id, MIN(e.site_line), s.file_path
         FROM edges e
         {IMPACT_DST_JOIN}
         {EDGE_SRC_JOIN}
         WHERE ds.file_path = ?1 AND e.kind IN ({kind_sql})
         GROUP BY e.src_id"
    );
    let mut stmt = conn.prepare(&sql)?;
    let rows = stmt.query_map([ctx.rel], |r| {
        Ok((
            r.get::<_, i64>(0)?,
            r.get::<_, i64>(1)?,
            r.get::<_, String>(2)?,
        ))
    })?;
    for row in rows {
        let (src_id, line, path) = row?;
        state.insert(path, 1, line);
        if state.visited.insert(src_id) {
            state.frontier.push(src_id);
        }
    }
    Ok(())
}

/// Expand deeper levels until the cap, an empty frontier, or the known file count.
fn walk_levels(conn: &Connection, ctx: &ImpactCtx<'_>, state: &mut TraversalState) -> Result<bool> {
    let total_files = impact_source_files(conn, ctx)?;
    for d in 2..=ctx.depth {
        if state.records.len() >= total_files || state.frontier.is_empty() {
            return Ok(false);
        }
        let next = level_impact(conn, ctx, state, d)?;
        if next.is_empty() {
            return Ok(false);
        }
        state.frontier = next;
    }
    if state.records.len() < total_files && !state.frontier.is_empty() {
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
    let mut state = TraversalState::new();
    seed_impact(conn, ctx, &mut state)?;
    let truncated = walk_levels(conn, ctx, &mut state)?;
    let total = state.records.len();
    if total == 0 {
        return Err(impact_no_results(ctx));
    }
    let mut entries: Vec<(String, (usize, i64))> = state.records.into_iter().collect();
    entries.sort_by(|a, b| a.0.cmp(&b.0));
    entries.truncate(ctx.limit);
    let pointers: Vec<Pointer> = entries
        .into_iter()
        .map(|(file, (_, line))| Pointer {
            file,
            line,
            tag: "",
            detail: String::new(),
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
    crate::db::for_each_chunk(conn, &frontier, |conn, placeholders, chunk| {
        let sql = format!(
            "SELECT e.src_id, e.site_line, s.file_path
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
            ))
        })?;
        for r in rows {
            let (src, line, path) = r?;
            state.insert(path, depth, line);
            if state.visited.insert(src) {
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
