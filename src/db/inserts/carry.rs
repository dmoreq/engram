//! Carried-row loading and carry-forward: everything the fast path reads from
//! or copies out of the previous index.
//!
//! Two shapes, one implementation. Carried paths are either bound as an
//! explicit `IN (...)` list (a small delta over a large corpus) or excluded
//! through a TEMP table of the *not*-carried paths (a small delta over a small
//! corpus, where binding tens of thousands of carried paths would cost more
//! than listing the handful of excluded ones).

use std::collections::{HashMap, HashSet};

use super::*;

/// One hash-carry row for `carry_forward_prefix`: the SELECT locates the old
/// row by `(rel, old_mtime, size)` and refreshes its stored `mtime` to
/// `current_mtime` (hash-carried rows, the CI cache-restore case).
#[derive(Debug, Clone)]
pub struct CarryRow {
    pub rel: String,
    pub old_mtime: i64,
    pub size: i64,
    pub current_mtime: i64,
}

/// Path predicate shape for the five carried loaders.
enum PathFilter<'a> {
    /// `temp._excluded_files` already lists every path that is NOT carried.
    Excluded,
    /// Explicit chunked `IN (...)` list of the carried paths.
    Chunks(&'a [&'a str]),
}

/// Load the previous index's state for the carried files.
///
/// `old_map` is the full previous `files` row set: the filter shape is chosen
/// from the carried/total ratio, so callers cannot pick a shape that contradicts
/// the corpus size.
pub fn load_carried(
    old: &Connection,
    carried_rels: &HashSet<String>,
    old_map: &HashMap<String, FileStat>,
) -> Result<CarriedIndex> {
    if carried_rels.is_empty() {
        return Ok(CarriedIndex::default());
    }
    let mut rel_params: Vec<&str> = carried_rels.iter().map(String::as_str).collect();
    rel_params.sort_unstable();
    let filter = if carried_rels.len() * 2 > old_map.len() {
        seed_excluded_files(old, old_map, carried_rels)?;
        PathFilter::Excluded
    } else {
        PathFilter::Chunks(&rel_params)
    };
    Ok(CarriedIndex {
        symbols: load_carried_symbols(old, &filter)?,
        inherits: load_carried_inherits(old, &filter)?,
        class_fields: load_carried_class_fields(old, &filter)?,
        reexports: load_carried_reexports(old, &filter)?,
        module_stars: load_carried_stars(old, &filter)?,
    })
}

/// Populate `temp._excluded_files` with `old_map` paths outside `carried`.
/// TEMP storage lives outside the read-only main database, so this works on the
/// read-only connection the fast path opens.
fn seed_excluded_files(
    old: &Connection,
    old_map: &HashMap<String, FileStat>,
    carried: &HashSet<String>,
) -> Result<()> {
    old.execute_batch(
        "CREATE TEMP TABLE IF NOT EXISTS _excluded_files (path TEXT PRIMARY KEY);
         DELETE FROM temp._excluded_files;",
    )?;
    let mut excluded: Vec<&str> = old_map
        .keys()
        .filter(|path| !carried.contains(*path))
        .map(String::as_str)
        .collect();
    excluded.sort_unstable();
    let mut stmt = old.prepare("INSERT INTO temp._excluded_files(path) VALUES (?1)")?;
    for path in excluded {
        stmt.execute([path])?;
    }
    Ok(())
}

/// Run one carried query under the filter's shape. `sql_for_predicate` receives
/// the predicate text for the path column (for example
/// `f.path IN (?,?,?)`) so each loader keeps its joins in one literal.
fn load_carried_rows<T>(
    old: &Connection,
    filter: &PathFilter<'_>,
    sql_for_predicate: impl Fn(&str) -> String,
    map: impl Fn(&rusqlite::Row<'_>) -> rusqlite::Result<T>,
) -> Result<Vec<T>> {
    let mut out = Vec::new();
    let mut run = |predicate: &str, params: &[&str]| -> Result<()> {
        let mut stmt = old.prepare(&sql_for_predicate(predicate))?;
        let mut rows = stmt.query(rusqlite::params_from_iter(params.iter()))?;
        while let Some(row) = rows.next()? {
            out.push(map(row)?);
        }
        Ok(())
    };
    match filter {
        PathFilter::Excluded => run("NOT IN (SELECT path FROM temp._excluded_files)", &[])?,
        PathFilter::Chunks(rels) => {
            for chunk in rels.chunks(SQL_CHUNK) {
                let predicate = format!("IN ({})", sql_placeholders(chunk.len()));
                run(&predicate, chunk)?;
            }
        }
    }
    Ok(out)
}

fn load_carried_symbols(old: &Connection, filter: &PathFilter<'_>) -> Result<Vec<CarriedSymbol>> {
    let raw = load_carried_rows(
        old,
        filter,
        |predicate| {
            format!(
                "SELECT s.id, s.kind, s.name, s.qualname, s.file_path, s.return_type
                 FROM symbols s WHERE s.file_path {predicate}"
            )
        },
        |r| {
            Ok((
                r.get::<_, i64>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, String>(3)?,
                r.get::<_, String>(4)?,
                r.get::<_, String>(5)?,
            ))
        },
    )?;
    let mut mod_cache: HashMap<String, String> = HashMap::new();
    let mut symbols = Vec::with_capacity(raw.len());
    for (row_id, kind_str, name, qualname, path, return_type) in raw {
        let Some(kind) = SymbolKind::parse(&kind_str) else {
            continue;
        };
        let module = mod_cache
            .entry(path)
            .or_insert_with_key(|p| crate::extract::module_path_for(p).0)
            .clone();
        symbols.push(CarriedSymbol {
            row_id,
            kind,
            name,
            qualname,
            module,
            return_type,
        });
    }
    symbols.sort_by_key(|s| s.row_id);
    Ok(symbols)
}

fn load_carried_class_fields(
    old: &Connection,
    filter: &PathFilter<'_>,
) -> Result<Vec<(String, String, String)>> {
    load_carried_rows(
        old,
        filter,
        |predicate| {
            format!(
                "SELECT cf.class_qualname, cf.field, cf.target_qualname
                 FROM class_fields cf JOIN files f ON f.id = cf.file_id
                 WHERE f.path {predicate}"
            )
        },
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
    )
}

fn load_carried_reexports(
    old: &Connection,
    filter: &PathFilter<'_>,
) -> Result<Vec<(String, String, i64)>> {
    load_carried_rows(
        old,
        filter,
        |predicate| {
            format!(
                "SELECT me.module_qualname, me.exported_name, me.target_sym_id
                 FROM module_exports me JOIN files f ON f.id = me.file_id
                 WHERE f.path {predicate} ORDER BY me.rowid"
            )
        },
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
    )
}

fn load_carried_stars(old: &Connection, filter: &PathFilter<'_>) -> Result<Vec<(String, String)>> {
    load_carried_rows(
        old,
        filter,
        |predicate| {
            format!(
                "SELECT ms.module_qualname, ms.star_module
                 FROM module_stars ms JOIN files f ON f.id = ms.file_id
                 WHERE f.path {predicate} ORDER BY ms.rowid"
            )
        },
        |r| Ok((r.get(0)?, r.get(1)?)),
    )
}

fn load_carried_inherits(
    old: &Connection,
    filter: &PathFilter<'_>,
) -> Result<Vec<(String, String)>> {
    // e.id is the insertion-order anchor: sorting on it makes the carried MRO
    // edge order identical between fresh and incremental builds, so
    // multi-inheritance dispatch stays deterministic.
    let mut inherits: Vec<(i64, String, String)> = load_carried_rows(
        old,
        filter,
        |predicate| {
            format!(
                "SELECT e.id, s.qualname, e.dst_name
                 FROM edges e
                 JOIN symbols s ON s.id = e.src_id
                 JOIN symbols ds ON ds.id = e.dst_id
                 JOIN files f ON f.id = s.file_id
                 WHERE e.kind = '{}'
                   AND e.dst_id IS NOT NULL
                   AND e.confidence = '{}'
                   AND NOT (s.kind = '{}' AND ds.kind IN ('{}', '{}'))
                   AND f.path {predicate}
                 ORDER BY e.id",
                EdgeKind::Inherits.as_str(),
                Confidence::Extracted.as_str(),
                SymbolKind::Class.as_str(),
                SymbolKind::Trait.as_str(),
                SymbolKind::Interface.as_str(),
            )
        },
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
    )?;
    inherits.sort_by_key(|row| row.0);
    Ok(inherits
        .into_iter()
        .map(|(_, qualname, dst)| (qualname, dst))
        .collect())
}

/// Attach the previous index as `olddb`. Must run before `BEGIN`: SQLite refuses
/// a new ATTACH inside a transaction that has already read the attached file,
/// and DETACH cannot be issued from inside the write transaction at all.
pub fn attach_old_index(new: &Connection, root: &Path) -> Result<()> {
    // The attached database is repository-controlled bytes: refuse redirected
    // state before any read, then harden the connection so schema-derived SQL
    // in the attached file cannot run. Settings follow the connection, so the
    // attached file is covered.
    reject_symlink(&eg_dir(root), ".engram directory")?;
    let old_path = db_path(root);
    reject_symlink(&old_path, "index.db")?;
    crate::db::harden_connection(new)?;
    // Bound parameters, not string interpolation: a path cannot close the
    // quoted filename early.
    let target = old_path.to_string_lossy().into_owned();
    new.execute("ATTACH DATABASE ?1 AS olddb", [target])?;
    Ok(())
}

/// Copy carried `files`, `symbols`, `class_fields`, `unresolved_calls`,
/// `module_stars`, and their FTS rows FIRST, recording the carried ids in
/// `temp._carried_files` / `temp._carried_syms` for the later edge/export pass.
/// The caller owns the build transaction.
pub fn carry_forward_prefix(new: &Connection, unchanged: &[CarryRow]) -> Result<()> {
    if unchanged.is_empty() {
        return Ok(());
    }
    new.execute_batch(
        "CREATE TEMP TABLE IF NOT EXISTS _carried_files (id INTEGER PRIMARY KEY);
         DELETE FROM temp._carried_files;
         CREATE TEMP TABLE IF NOT EXISTS _carried_syms (id INTEGER PRIMARY KEY);
         DELETE FROM temp._carried_syms;",
    )?;
    for chunk in unchanged.chunks(200) {
        let values_sql: String = (0..chunk.len())
            .map(|i| {
                let b = i * 4 + 1;
                format!("(?{b},?{},?{},?{})", b + 1, b + 2, b + 3)
            })
            .collect::<Vec<_>>()
            .join(",");
        let mut params: Vec<rusqlite::types::Value> = Vec::with_capacity(chunk.len() * 4);
        for row in chunk {
            params.extend([
                row.rel.clone().into(),
                row.old_mtime.into(),
                row.size.into(),
                row.current_mtime.into(),
            ]);
        }
        let sql = format!(
            "WITH carried(rel, old_mtime, sz, cur_mtime) AS (VALUES {values_sql})
             INSERT INTO files(id, path, size, mtime, content_hash, parse_status, error_nodes, unresolved)
             SELECT f.id, f.path, f.size, c.cur_mtime, f.content_hash, f.parse_status, f.error_nodes, f.unresolved
             FROM olddb.files f
             JOIN carried c ON f.path = c.rel AND f.mtime = c.old_mtime AND f.size = c.sz"
        );
        new.execute(&sql, rusqlite::params_from_iter(params.iter()))?;
    }
    // The files table holds exactly the carried rows here; record their ids
    // before any delta file is inserted with a preserved id.
    new.execute_batch(
        "INSERT INTO temp._carried_files(id) SELECT id FROM files;
         INSERT INTO symbols(id, kind, name, qualname, file_id, file_path, line_start, line_end, signature, is_test, return_type)
         SELECT id, kind, name, qualname, file_id, file_path, line_start, line_end, signature, is_test, return_type
         FROM olddb.symbols WHERE file_id IN (SELECT id FROM temp._carried_files);
         INSERT INTO temp._carried_syms(id) SELECT id FROM symbols;
         INSERT INTO class_fields(file_id, class_qualname, field, target_qualname)
         SELECT file_id, class_qualname, field, target_qualname
         FROM olddb.class_fields WHERE file_id IN (SELECT id FROM temp._carried_files);
         INSERT INTO unresolved_calls(file_id, dst_name, kind, site_line)
         SELECT file_id, dst_name, kind, site_line FROM olddb.unresolved_calls
         WHERE file_id IN (SELECT id FROM temp._carried_files);
         INSERT INTO module_stars(file_id, module_qualname, star_module)
         SELECT file_id, module_qualname, star_module FROM olddb.module_stars
         WHERE file_id IN (SELECT id FROM temp._carried_files);
         INSERT INTO symbols_fts(rowid, text)
         SELECT fts.rowid, fts.text FROM olddb.symbols_fts fts
         WHERE fts.rowid IN (SELECT id FROM temp._carried_syms);",
    )?;
    Ok(())
}

/// Carried edge/export rows whose destination no longer exists. A non-zero count
/// means the delta removed a symbol that a carried file still references: the
/// caller must fall back to a full rebuild.
#[derive(Debug, Default, Clone, Copy)]
pub struct CarryDropCounts {
    pub edges: i64,
    pub exports: i64,
}

impl CarryDropCounts {
    pub fn any(self) -> bool {
        self.edges > 0 || self.exports > 0
    }
}

/// Copy carried `edges` and `module_exports` that still point at existing
/// symbols. Runs after every fresh symbol is inserted, so the anti-join sees the
/// complete symbol set.
pub fn carry_forward_edges_and_exports(new: &Connection) -> Result<CarryDropCounts> {
    let dropped_edges: i64 = new.query_row(
        "SELECT COUNT(*) FROM olddb.edges e
         WHERE e.src_id IN (SELECT id FROM temp._carried_syms)
           AND e.dst_id IS NOT NULL
           AND e.dst_id NOT IN (SELECT id FROM main.symbols)",
        [],
        |r| r.get(0),
    )?;
    let dropped_exports: i64 = new.query_row(
        "SELECT COUNT(*) FROM olddb.module_exports me
         WHERE me.file_id IN (SELECT id FROM temp._carried_files)
           AND me.target_sym_id NOT IN (SELECT id FROM main.symbols)",
        [],
        |r| r.get(0),
    )?;
    let counts = CarryDropCounts {
        edges: dropped_edges,
        exports: dropped_exports,
    };
    if counts.any() {
        return Ok(counts);
    }
    new.execute_batch(
        "INSERT INTO edges(id, src_id, dst_id, dst_name, kind, confidence, site_line)
         SELECT id, src_id, dst_id, dst_name, kind, confidence, site_line
         FROM olddb.edges
         WHERE src_id IN (SELECT id FROM temp._carried_syms)
           AND (dst_id IS NULL OR dst_id IN (SELECT id FROM main.symbols));
         INSERT INTO module_exports(file_id, module_qualname, exported_name, target_sym_id)
         SELECT file_id, module_qualname, exported_name, target_sym_id
         FROM olddb.module_exports
         WHERE file_id IN (SELECT id FROM temp._carried_files)
           AND target_sym_id IN (SELECT id FROM main.symbols);",
    )?;
    Ok(counts)
}
