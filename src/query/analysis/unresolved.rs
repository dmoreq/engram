//! Unresolved-callsite reports: the name-level rows with locations and the
//! per-file count view.

use super::*;
use crate::extract::EdgeSiteKind;

/// The scoped unresolved-set bundle the unresolved helpers share: connection,
/// `WHERE` clause, and its bound parameters travel as one value (the
/// ImpactCtx pattern) instead of a loose `(conn, scope, params)` triple.
struct UnresolvedScope<'a> {
    conn: &'a Connection,
    clause: String,
    params: Vec<rusqlite::types::Value>,
    internal: bool,
}

impl UnresolvedScope<'_> {
    /// The `--internal` filter for the caller's `unresolved_calls` alias, or
    /// empty when the flag is off.
    fn internal_and(&self, alias: &str) -> String {
        if self.internal {
            format!(" AND {}", internal_exists(alias))
        } else {
            String::new()
        }
    }
}

/// `[internal]` detector shared by every unresolved view: the written name
/// matches an indexed symbol `name` or `qualname`. `alias` is the
/// `unresolved_calls` alias in the calling statement.
fn internal_exists(alias: &str) -> String {
    format!(
        "EXISTS (SELECT 1 FROM symbols s WHERE s.name = {alias}.dst_name OR s.qualname = {alias}.dst_name)"
    )
}

/// Unresolved edge names with locations (Amendment 19). Report shape: header,
/// then one `path:line kind name [internal]` row per unresolved site.
pub fn unresolved_names(
    ctx: &QueryCtx<'_>,
    path: Option<&str>,
    limit: usize,
    internal: bool,
) -> Result<LineQuery> {
    let norm = path.map(|p| normalize_repo_path(ctx.root, p));
    let (limit, clause, params) = scoped_query(norm.as_deref(), limit, "f", "path", 1)?;
    let scope = UnresolvedScope {
        conn: ctx.conn,
        clause,
        params,
        internal,
    };
    let Some((total, files, unlocated)) = unresolved_counts(&scope)? else {
        return Err(EgError::NoResults(
            "0 unresolved names (external/builtin calls are not counted)".to_string(),
        ));
    };
    let rows = unresolved_rows(&scope, limit)?;
    let shown = rows.len().min(limit);
    let displayed: BTreeSet<String> = rows
        .iter()
        .take(shown)
        .map(|row| row.path.clone())
        .collect();
    let (header, stale) = staleness_header(ctx, &displayed);
    let mut out = vec![format!(
        "eg: unresolved={total} rows in {files} files (call/import/inherit)"
    )];
    if let Some(header) = header {
        out.push(header);
    }
    out.extend(rows.into_iter().take(shown).map(|row| {
        let UnresolvedRow {
            path,
            line,
            kind,
            name,
            internal,
        } = row;
        let tag = if internal { " [internal]" } else { "" };
        format!(
            "{}:{line} {} {}{tag}",
            sanitize(&path),
            sanitize(&kind),
            sanitize(&name)
        )
    }));
    let cap = finish_capped(&mut out, shown, total as usize, stale, "rows");
    let cap = if unlocated > 0 {
        format!("[eg] {unlocated} unresolved row(s) have site_line=0 and are omitted\n{cap}")
    } else {
        cap
    };
    Ok(LineQuery::new(out, cap, shown))
}

/// Total, distinct files, and unlocated rows. `None` when the scoped set is
/// empty, so the caller can return the no-results error without two extra
/// count queries.
fn unresolved_counts(scope: &UnresolvedScope<'_>) -> Result<Option<(i64, i64, i64)>> {
    let sql = format!(
        "SELECT
             COALESCE(SUM(CASE WHEN u.site_line > 0 THEN 1 ELSE 0 END), 0),
             COUNT(DISTINCT CASE WHEN u.site_line > 0 THEN u.file_id END),
             COALESCE(SUM(CASE WHEN u.site_line = 0 THEN 1 ELSE 0 END), 0)
         FROM unresolved_calls u
         JOIN files f ON f.id = u.file_id
         WHERE 1=1 {}{}",
        scope.clause,
        scope.internal_and("u")
    );
    let (total, files, unlocated) = scope.conn.query_row(
        &sql,
        rusqlite::params_from_iter(scope.params.iter()),
        crate::db::ints3,
    )?;
    if total == 0 {
        return Ok(None);
    }
    Ok(Some((total, files, unlocated)))
}

/// One unresolved-site row: file path, site line, site kind, and callee name.
/// Named so the renderer and the SELECT cannot drift apart positionally.
struct UnresolvedRow {
    path: String,
    line: i64,
    kind: String,
    name: String,
    internal: bool,
}

fn unresolved_rows(scope: &UnresolvedScope<'_>, limit: usize) -> Result<Vec<UnresolvedRow>> {
    // The display limit is the trailing bind parameter after the scope params.
    let limit_param = scope.params.len() + 1;
    let mut params = scope.params.clone();
    params.push(rusqlite::types::Value::from(limit as i64));
    let mut stmt = scope.conn.prepare(&format!(
        "SELECT f.path, u.site_line, u.kind, u.dst_name, {}
         FROM unresolved_calls u JOIN files f ON f.id = u.file_id
         WHERE u.site_line > 0 {}{}
         ORDER BY f.path, u.site_line, u.kind, u.dst_name LIMIT ?{limit_param}",
        internal_exists("u"),
        scope.clause,
        scope.internal_and("u")
    ))?;
    let rows = stmt
        .query_map(rusqlite::params_from_iter(params.iter()), |r| {
            Ok(UnresolvedRow {
                path: r.get(0)?,
                line: r.get(1)?,
                kind: r.get(2)?,
                name: r.get(3)?,
                internal: r.get::<_, i64>(4)? != 0,
            })
        })?
        .collect::<std::result::Result<Vec<_>, _>>()?;
    Ok(rows)
}

/// Unresolved-callee report (Amendment 5): files with counts, descending.
/// Report shape — cap, no staleness; header carries the index total.
pub fn unresolved(
    ctx: &QueryCtx<'_>,
    path: Option<&str>,
    limit: usize,
    internal: bool,
) -> Result<LineQuery> {
    let norm = path.map(|p| normalize_repo_path(ctx.root, p));
    let (limit, clause, params) = scoped_query(norm.as_deref(), limit, "f", "path", 1)?;
    let scope = UnresolvedScope {
        conn: ctx.conn,
        clause,
        params,
        internal,
    };
    let rows = unresolved_file_rows(&scope)?;
    let total: i64 = rows.iter().map(|(_, n)| *n).sum();
    if total == 0 {
        return Err(EgError::NoResults(
            "0 unresolved in indexed scope (external/builtin calls are not counted)".to_string(),
        ));
    }
    let n_files = rows.len();
    let shown = n_files.min(limit);
    let (names, internal, distinct) = unresolved_name_view(&scope)?;
    let mut out = vec![format!(
        "eg: unresolved={total} callees in {n_files} files, {distinct} distinct names (internal={internal})"
    )];
    if !names.is_empty() {
        out.push("top unresolved names:".to_string());
        out.extend(names.into_iter().map(|(name, n, internal)| {
            if internal {
                format!("  {} n={n} [internal]", sanitize(&name))
            } else {
                format!("  {} n={n}", sanitize(&name))
            }
        }));
    }
    out.extend(
        rows.into_iter()
            .take(shown)
            .map(|(path, n)| format!("{} unresolved={n}", sanitize(&path))),
    );
    let cap = finish_capped(&mut out, shown, n_files, false, "");
    Ok(LineQuery::new(out, cap, shown))
}

/// Files with unresolved callees, descending by count. The `--internal` view
/// counts only names present in the index, so it aggregates `unresolved_calls`
/// instead of the precomputed `files.unresolved` total.
fn unresolved_file_rows(scope: &UnresolvedScope<'_>) -> Result<Vec<(String, i64)>> {
    let sql = if scope.internal {
        format!(
            "SELECT f.path, COUNT(*) AS n
             FROM unresolved_calls u JOIN files f ON f.id = u.file_id
             WHERE u.kind = '{}' {}{}
             GROUP BY f.path
             ORDER BY n DESC, f.path",
            EdgeSiteKind::Call.as_str(),
            scope.clause,
            scope.internal_and("u")
        )
    } else {
        format!(
            "SELECT f.path, f.unresolved FROM files f WHERE f.unresolved > 0 {}
             ORDER BY f.unresolved DESC, f.path",
            scope.clause
        )
    };
    let mut stmt = scope.conn.prepare(&sql)?;
    let rows = stmt
        .query_map(rusqlite::params_from_iter(scope.params.iter()), |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?))
        })?
        .collect::<std::result::Result<Vec<_>, _>>()?;
    Ok(rows)
}

/// `(name, count, is_internal)` rows plus the internal-name and distinct-name
/// totals.
type UnresolvedNames = (Vec<(String, i64, bool)>, i64, i64);

/// The `unresolved_calls` scan shape shared by all three name-view
/// statements: the `files` JOIN plus the call-kind filter. Each statement
/// appends its own tail (extra predicates, the scope clause) so the JOIN
/// shape cannot drift between them.
fn unresolved_from_where() -> String {
    format!(
        "FROM unresolved_calls uc JOIN files f ON f.id = uc.file_id
         WHERE uc.kind = '{}'",
        EdgeSiteKind::Call.as_str()
    )
}

/// Name-level view (R7 L4): file counts alone say where resolution failed,
/// not what it missed. `[internal]` marks names that exist in the index — an
/// actionable resolver gap — versus external/builtin calls. Single-pass CTE
/// evaluates `EXISTS` once per distinct name.
fn unresolved_name_view(scope: &UnresolvedScope<'_>) -> Result<UnresolvedNames> {
    // `is_internal` is constant within a group (the `EXISTS` only reads the
    // group key), so any aggregate over it selects the internal groups.
    let having = if scope.internal {
        "HAVING MAX(is_internal) = 1".to_string()
    } else {
        String::new()
    };
    let sql = format!(
        "WITH grouped AS (
             SELECT uc.dst_name AS name,
                    COUNT(*) AS n,
                    {} AS is_internal
             {} {}
             GROUP BY uc.dst_name
             {}
         ),
         totals AS (
             SELECT COUNT(*) AS distinct_cnt,
                    COALESCE(SUM(is_internal), 0) AS internal_cnt
             FROM grouped
         )
         SELECT g.name, g.n, g.is_internal, t.internal_cnt, t.distinct_cnt
         FROM grouped g, totals t
         ORDER BY g.n DESC, g.name
         LIMIT 10",
        internal_exists("uc"),
        unresolved_from_where(),
        scope.clause,
        having
    );
    let mut stmt = scope.conn.prepare(&sql)?;
    let mut names = Vec::new();
    let mut internal = 0i64;
    let mut distinct = 0i64;
    let rows = stmt.query_map(rusqlite::params_from_iter(scope.params.iter()), |r| {
        Ok((
            r.get::<_, String>(0)?,
            r.get::<_, i64>(1)?,
            r.get::<_, i64>(2)? != 0,
            r.get::<_, i64>(3)?,
            r.get::<_, i64>(4)?,
        ))
    })?;
    for row in rows {
        let (name, n, is_internal, int_cnt, dist_cnt) = row?;
        internal = int_cnt;
        distinct = dist_cnt;
        names.push((name, n, is_internal));
    }
    Ok((names, internal, distinct))
}
