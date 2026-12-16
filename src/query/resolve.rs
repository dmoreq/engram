//! Query-name resolution: exact and `Class.method` suffix lookups over the
//! symbol table, with the module-disambiguation and dedupe phases shared by
//! every name-addressed entry point.

use super::*;

/// One symbol row for name resolution: (id, qualname, path, line, kind).
type CandidateRow = (i64, String, String, i64, String);

fn candidate_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<CandidateRow> {
    Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?))
}

/// SELECT shared by `target_ids` statements; the column order is fixed by
/// `candidate_row`.
const CANDIDATE_SELECT: &str = "SELECT s.id, s.qualname, s.file_path, s.line_start, s.kind
     FROM symbols s";

/// Exact-identity predicate shared by the resolver (`target_ids`) and the
/// search pages: a symbol matches the query by bare name or full qualname,
/// bound as parameter ?1. Parenthesized so the `OR` cannot leak into a wider
/// `AND`.
pub(super) const EXACT_IDENTITY_PREDICATE: &str = "(s.name = ?1 OR s.qualname = ?1)";

/// Resolve the query name to target symbol ids. Multiple distinct symbols ->
/// exit 2 with a `path:line qualname` candidate list on stdout (CUJ4).
pub(super) fn target_ids(
    conn: &Connection,
    root: &Path,
    name: &str,
) -> Result<(Vec<i64>, Vec<NameCandidate>)> {
    // Agents paste the `path:line qualname` pointer strings this CLI prints.
    // The locator disambiguates conditional definitions that share one
    // qualname (`#[cfg(...)]` twins), so it must outrank the bare qualname
    // lookup. A bare `path:line` resolves to the innermost symbol spanning
    // that line.
    if let Some((path, line, qualname)) = pointer_parts(name) {
        let rows = name_rows(conn, qualname)?;
        return Ok(disambiguate(
            narrow_by_locator(root, &rows, path, line).unwrap_or(rows),
        ));
    }
    if let Some(rows) = pointer_span_ids(conn, root, name)? {
        return Ok(disambiguate(rows));
    }
    Ok(disambiguate(name_rows(conn, name)?))
}

/// Exact identity first, then the `Class.method` suffix form. Raw candidate
/// rows stay available so a pointer locator can narrow an ambiguous qualname.
fn name_rows(conn: &Connection, name: &str) -> Result<Vec<CandidateRow>> {
    let mut stmt = conn.prepare(&format!(
        "{CANDIDATE_SELECT}
         WHERE {EXACT_IDENTITY_PREDICATE}
         ORDER BY s.qualname, s.file_path, s.line_start",
    ))?;
    let rows = stmt.query_map(rusqlite::params![name], candidate_row)?;
    let mut all: Vec<_> = rows.collect::<std::result::Result<_, _>>()?;
    if all.is_empty() && name.contains("::") {
        let dotted = name.replace("::", ".");
        let mut stmt2 = conn.prepare(&format!(
            "{CANDIDATE_SELECT}
             WHERE (s.name = ?1 OR s.qualname = ?1)
             ORDER BY s.qualname, s.file_path, s.line_start",
        ))?;
        all = stmt2
            .query_map(rusqlite::params![&dotted], candidate_row)?
            .collect::<std::result::Result<_, _>>()?;
        if all.is_empty() {
            all = suffix_candidates(conn, &dotted)?;
        }
    }
    if all.is_empty() && name.contains('.') {
        all = suffix_candidates(conn, name)?;
    }
    Ok(all)
}

/// Split a `path:line [kind] qualname` pointer into its locator and the name
/// to resolve. `None` for a plain name or a bare `path:line`.
fn pointer_parts(name: &str) -> Option<(&str, i64, &str)> {
    let qualname = pointer_qualname(name)?;
    let (locator, _) = name.trim().split_once(' ')?;
    let (path, line) = locator.rsplit_once(':')?;
    let line = line.trim().parse::<i64>().ok()?;
    Some((path, line, qualname))
}

/// Keep only candidates from the pointer's file. Conditional definitions
/// share one qualname, so the pointer line is the last discriminator: prefer
/// the candidate whose `line_start` equals it.
fn narrow_by_locator(
    root: &Path,
    rows: &[CandidateRow],
    path: &str,
    line: i64,
) -> Option<Vec<CandidateRow>> {
    let norm = normalize_repo_path(root, path);
    let mut narrowed: Vec<CandidateRow> = rows.iter().filter(|r| r.2 == norm).cloned().collect();
    if narrowed.len() > 1 {
        if let Some(pos) = narrowed.iter().position(|r| r.3 == line) {
            let exact = narrowed.remove(pos);
            narrowed = vec![exact];
        }
    }
    (!narrowed.is_empty()).then_some(narrowed)
}

/// `src/main.rs:11 src.main` and `src/main.rs:11 function src.main` -> `"src.main"`.
/// A plain name (no space) is not a pointer.
fn pointer_qualname(name: &str) -> Option<&str> {
    let (locator, rest) = name.trim().split_once(' ')?;
    let (_, line) = locator.rsplit_once(':')?;
    line.trim().parse::<u64>().ok()?;
    let rest = rest.trim();
    let qualname = match rest.split_once(' ') {
        Some((kind, tail)) if SymbolKind::parse(kind).is_some() => tail.trim(),
        _ => rest,
    };
    (!qualname.is_empty()).then_some(qualname)
}

/// `src/main.rs:11` -> the innermost symbol spanning that line. An indexed
/// repo-relative or workspace-contained path is checked against `files.path`;
/// `None` falls through to normal name resolution so the original error text
/// survives.
fn pointer_span_ids(
    conn: &Connection,
    root: &Path,
    name: &str,
) -> Result<Option<Vec<CandidateRow>>> {
    let Some((raw_path, line_text)) = name.rsplit_once(':') else {
        return Ok(None);
    };
    let Ok(line) = line_text.trim().parse::<i64>() else {
        return Ok(None);
    };
    let norm = normalize_repo_path(root, raw_path);
    if norm.is_empty() || indexed_file_opt(conn, &norm)?.is_none() {
        return Ok(None);
    }
    let mut stmt = conn.prepare(
        "SELECT id, qualname, file_path, line_start, kind
         FROM symbols
         WHERE file_path = ?1
           AND line_start <= ?2
           AND (line_end >= ?2 OR (kind = 'module' AND line_end = 1))
         ORDER BY CASE WHEN kind = 'module' THEN 1 ELSE 0 END,
                  (line_end - line_start) ASC,
                  line_start DESC,
                  qualname ASC
         LIMIT 1",
    )?;
    let rows = stmt
        .query_map(rusqlite::params![norm, line], candidate_row)?
        .collect::<std::result::Result<Vec<_>, _>>()?;
    Ok((!rows.is_empty()).then_some(rows))
}

/// `Class.method` suffix form: the full qualname is `pkg.Class.method`, so
/// an exact name/qualname match misses it. Narrow on `s.name = ?2` (using
/// `symbols_name`) and confirm the exact suffix in Rust (LIKE alone treats
/// `_` and `%` as wildcards). Multiple matches stay ambiguous through the
/// caller.
fn suffix_candidates(conn: &Connection, name: &str) -> Result<Vec<CandidateRow>> {
    let tail = name.rsplit_once('.').map(|(_, t)| t).unwrap_or(name);
    let pattern = format!("%.{name}");
    let mut stmt = conn.prepare(&format!(
        "{CANDIDATE_SELECT}
         WHERE s.qualname LIKE ?1 AND s.name = ?2
         ORDER BY s.qualname, s.file_path, s.line_start",
    ))?;
    let rows = stmt.query_map(rusqlite::params![&pattern, tail], candidate_row)?;
    let suffix = &pattern[1..];
    let exact_suffix: Vec<CandidateRow> = rows
        .collect::<std::result::Result<Vec<_>, _>>()?
        .into_iter()
        .filter(|r| r.1.ends_with(suffix))
        .collect();
    if !exact_suffix.is_empty() || !name.contains('.') {
        return Ok(exact_suffix);
    }
    // Rust crate-boundary suffix: `crate_name::mod::Item` -> `crate_name.src.mod.Item`.
    let mut stmt2 = conn.prepare(&format!(
        "{CANDIDATE_SELECT}
         WHERE s.name = ?1
         ORDER BY s.qualname, s.file_path, s.line_start",
    ))?;
    let rows2 = stmt2.query_map(rusqlite::params![tail], candidate_row)?;
    Ok(rows2
        .collect::<std::result::Result<Vec<_>, _>>()?
        .into_iter()
        .filter(|r| {
            let norm = r.1.replacen(".src.", ".", 1);
            norm == name || norm.ends_with(suffix)
        })
        .collect())
}

/// Module-filter and dedupe phase: a module shares the bare name of
/// classes/functions (`button` vs `Button`); when a callable candidate exists,
/// module symbols must not create a false ambiguity (R7 F1). Unknown kinds
/// stay non-module, as before the enum.
fn disambiguate(all: Vec<CandidateRow>) -> (Vec<i64>, Vec<NameCandidate>) {
    let parsed: Vec<_> = all
        .into_iter()
        .map(|(id, qualname, path, line, kind)| {
            let is_mod = SymbolKind::parse(&kind) == Some(SymbolKind::Module);
            (id, qualname, path, line, is_mod)
        })
        .collect();
    let has_callable = parsed.iter().any(|r| !r.4);
    let mut ids = Vec::new();
    let mut cands = Vec::new();
    let mut seen_ids: std::collections::HashSet<i64> = Default::default();
    for (id, qualname, path, line, is_mod) in parsed {
        if has_callable && is_mod {
            continue;
        }
        // Dedupe by id: a symbol whose bare name equals its qualname matches
        // both WHERE branches and must not create a false ambiguity. O(1)
        // membership (R6f: a Vec::contains scan was quadratic).
        if seen_ids.insert(id) {
            ids.push(id);
            // Render cap only (R6f): the error carries `total` separately and
            // the caller prints at most MAX_AMBIGUOUS_CANDIDATES lines.
            if cands.len() < MAX_AMBIGUOUS_CANDIDATES {
                cands.push((path, line, qualname));
            }
        }
    }
    (ids, cands)
}
