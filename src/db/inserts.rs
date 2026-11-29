//! Build-phase inserts: files, symbols, edges, FTS population, and the carried
//! loaders' entry point under the caller-owned transaction.

use super::*;

/// Insert unresolved edge sites for the fresh rows (schema v6, Amendment 19).
pub fn insert_unresolved_calls(
    conn: &Connection,
    unresolved: &[crate::extract::UnresolvedSite],
    file_ids: &[i64],
) -> Result<()> {
    if unresolved.iter().any(|u| u.site_line == 0) {
        return Err(crate::error::EgError::Internal(
            "unresolved edge row has site_line 0".to_string(),
        ));
    }
    let mut stmt = conn.prepare(
        "INSERT INTO unresolved_calls(file_id, dst_name, kind, site_line) VALUES (?1, ?2, ?3, ?4)",
    )?;
    for u in unresolved {
        stmt.execute(rusqlite::params![
            file_ids[u.file_idx],
            u.name.as_str(),
            u.kind.as_str(),
            u.site_line as i64
        ])?;
    }
    Ok(())
}

/// Targeted version of `symbol_qualname_files` for incremental gap healing:
/// only queries the qualnames touched by fresh or changed files.
pub fn symbol_qualname_files_for(
    conn: &Connection,
    qualnames: &[String],
) -> Result<HashMap<String, HashSet<String>>> {
    let mut out: HashMap<String, HashSet<String>> = HashMap::new();
    if qualnames.is_empty() {
        return Ok(out);
    }
    for_each_chunk(conn, qualnames, |conn, placeholders, chunk| {
        let mut stmt = conn.prepare(&format!(
            "SELECT qualname, file_path FROM symbols WHERE qualname IN ({placeholders})"
        ))?;
        let mut rows = stmt.query(rusqlite::params_from_iter(chunk.iter()))?;
        while let Some(r) = rows.next()? {
            let qualname: String = r.get(0)?;
            let path: String = r.get(1)?;
            out.entry(qualname).or_default().insert(path);
        }
        Ok(())
    })?;
    Ok(out)
}

/// Largest primary keys in the previous index. New rows allocate above these so
/// a preserved id and a fresh id can never collide.
pub fn max_old_ids(old: &Connection) -> Result<(i64, i64)> {
    let file_max: i64 =
        old.query_row("SELECT COALESCE(MAX(id), 0) FROM files", [], |r| r.get(0))?;
    let sym_max: i64 =
        old.query_row("SELECT COALESCE(MAX(id), 0) FROM symbols", [], |r| r.get(0))?;
    Ok((file_max, sym_max))
}

mod carry;
pub use carry::{
    attach_old_index, carry_forward_edges_and_exports, carry_forward_prefix, load_carried, CarryRow,
};

#[derive(Debug, Clone)]
pub struct FilesRow {
    pub rel: String,
    pub size: i64,
    pub mtime: i64,
    pub content_hash: i64,
    pub parse_status: &'static str,
    pub error_nodes: usize,
    /// Per-file unresolved-callee count (filled after resolve()).
    pub unresolved: usize,
}

/// Insert one row per extracted file, reusing `preserved` ids where the file
/// kept its identity and allocating monotonically above `first_new` otherwise.
/// Amendment 11b: the caller holds the build transaction; 500-row prepared
/// batches remain (statement reuse), the per-chunk BEGIN/COMMIT fsyncs do not.
pub fn insert_files_with_ids(
    conn: &Connection,
    rows: &[FilesRow],
    preserved: &HashMap<String, i64>,
    first_new: i64,
) -> Result<Vec<i64>> {
    let mut ids = Vec::with_capacity(rows.len());
    let mut next = first_new;
    let mut stmt = conn.prepare(
        "INSERT INTO files(id, path, size, mtime, content_hash, parse_status, error_nodes, unresolved)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
    )?;
    for r in rows {
        let id = match preserved.get(&r.rel) {
            Some(&kept) => kept,
            None => {
                let allocated = next;
                next += 1;
                allocated
            }
        };
        stmt.execute(rusqlite::params![
            id,
            r.rel,
            r.size,
            r.mtime,
            r.content_hash,
            r.parse_status,
            r.error_nodes as i64,
            r.unresolved as i64
        ])?;
        ids.push(id);
    }
    Ok(ids)
}

/// Insert fresh symbols, reusing each entry's preserved id when one matched and
/// allocating above `first_new` otherwise. Returns ids in input order.
pub fn insert_symbols_with_ids(
    conn: &Connection,
    symbols: &[(&NewSymbol, Option<i64>)],
    file_ids: &[i64],
    file_paths: &[String],
    first_new: i64,
) -> Result<Vec<i64>> {
    let mut ids = Vec::with_capacity(symbols.len());
    let mut next = first_new;
    let mut stmt = conn.prepare(
        "INSERT INTO symbols(id, kind, name, qualname, file_id, file_path, line_start, line_end, signature, is_test, return_type)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
    )?;
    for (s, preserved) in symbols {
        let id = match preserved {
            Some(kept) => *kept,
            None => {
                let allocated = next;
                next += 1;
                allocated
            }
        };
        stmt.execute(rusqlite::params![
            id,
            s.kind.as_str(),
            s.name,
            s.qualname,
            file_ids[s.file_idx],
            file_paths[s.file_idx].as_str(),
            s.line_start as i64,
            s.line_end as i64,
            s.signature,
            i64::from(s.is_test),
            s.return_type
        ])?;
        ids.push(id);
    }
    Ok(ids)
}

/// Insert resolved class field types for fresh files (schema v11).
pub fn insert_class_fields(
    conn: &Connection,
    fields: &[crate::extract::ResolvedClassField],
    file_ids: &[i64],
) -> Result<()> {
    let mut stmt = conn.prepare(
        "INSERT INTO class_fields(file_id, class_qualname, field, target_qualname)
         VALUES (?1, ?2, ?3, ?4)",
    )?;
    for f in fields {
        stmt.execute(rusqlite::params![
            file_ids[f.file_idx],
            f.class_qualname.as_str(),
            f.field.as_str(),
            f.target_qualname.as_str()
        ])?;
    }
    Ok(())
}

/// Insert resolved module exports for fresh files (schema v12).
pub fn insert_module_exports(
    conn: &Connection,
    exports: &[(usize, &str, &str, i64)],
    file_ids: &[i64],
) -> Result<()> {
    let mut stmt = conn.prepare(
        "INSERT INTO module_exports(file_id, module_qualname, exported_name, target_sym_id)
         VALUES (?1, ?2, ?3, ?4)",
    )?;
    for &(file_idx, mod_qn, exported, target_id) in exports {
        stmt.execute(rusqlite::params![
            file_ids[file_idx],
            mod_qn,
            exported,
            target_id
        ])?;
    }
    Ok(())
}

/// Insert resolved module star re-exports for fresh files (schema v12).
pub fn insert_module_stars(
    conn: &Connection,
    stars: &[crate::extract::ResolvedModuleStar],
    file_ids: &[i64],
) -> Result<()> {
    let mut stmt = conn.prepare(
        "INSERT INTO module_stars(file_id, module_qualname, star_module)
         VALUES (?1, ?2, ?3)",
    )?;
    for s in stars {
        stmt.execute(rusqlite::params![
            file_ids[s.file_idx],
            s.module_qualname.as_str(),
            s.star_module.as_str()
        ])?;
    }
    Ok(())
}

/// Fully resolved edge row: endpoint ids already mapped (fresh -> inserted id,
/// carried -> previous row id).
#[derive(Debug)]
pub struct EdgeRow<'a> {
    pub src_id: i64,
    pub dst_id: Option<i64>,
    pub dst_name: &'a str,
    pub kind: &'static str,
    pub confidence: Confidence,
    pub site_line: usize,
}

pub fn insert_edge_rows(conn: &Connection, rows: &[EdgeRow<'_>]) -> Result<()> {
    let mut stmt = conn.prepare(
        "INSERT INTO edges(src_id, dst_id, dst_name, kind, confidence, site_line)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
    )?;
    for e in rows {
        stmt.execute(rusqlite::params![
            e.src_id,
            e.dst_id,
            e.dst_name,
            e.kind,
            e.confidence.as_str(),
            e.site_line as i64
        ])?;
    }
    Ok(())
}

/// FTS text for one symbol (Amendment 12b/14/R7): qualname and name repeat so
/// bm25 ranks identity matches above signature-only matches now that signatures
/// carry full parameter lists. Shared by the SELECT and in-memory paths so the
/// indexed bytes cannot drift, and by the delta writer.
pub(crate) fn write_fts_text(
    buf: &mut String,
    qualname: &str,
    name: &str,
    path: &str,
    signature: &str,
) {
    use std::fmt::Write;
    buf.clear();
    let q = crate::extract::split_ident(qualname);
    let n = crate::extract::split_ident(name);
    let p = crate::extract::split_ident(path);
    let s = crate::extract::split_ident(signature);
    let _ = write!(buf, "{q} {q} {n} {n} {p} {s}");
}

/// Populate the FTS5 symbol-search index for every symbol that has no row yet.
///
/// Carried rows were copied by `carry_forward_prefix`. An edited symbol now
/// keeps its previous `symbols.id`, which can be *below* the carried maximum, so
/// an id-range predicate would silently skip it: the anti-join is the only
/// correct shape.
pub fn populate_symbols_fts(conn: &Connection) -> Result<()> {
    let mut ins = conn.prepare("INSERT INTO symbols_fts(rowid, text) VALUES (?1, ?2)")?;
    let mut stmt = conn.prepare(
        "SELECT id, qualname, name, file_path, signature
         FROM symbols
         WHERE NOT EXISTS (SELECT 1 FROM symbols_fts WHERE rowid = symbols.id)
         ORDER BY id",
    )?;
    let mut buf = String::new();
    let mut rows = stmt.query([])?;
    while let Some(r) = rows.next()? {
        let id: i64 = r.get(0)?;
        let qualname = r.get_ref(1)?.as_str().map_err(rusqlite::Error::from)?;
        let name = r.get_ref(2)?.as_str().map_err(rusqlite::Error::from)?;
        let path = r.get_ref(3)?.as_str().map_err(rusqlite::Error::from)?;
        let signature = r.get_ref(4)?.as_str().map_err(rusqlite::Error::from)?;
        write_fts_text(&mut buf, qualname, name, path, signature);
        ins.execute(rusqlite::params![id, buf.as_str()])?;
    }
    Ok(())
}

/// Insert mined git co-change pairs inside the caller's transaction.
pub fn insert_co_changes<'a>(
    conn: &Connection,
    rows: impl IntoIterator<Item = (&'a str, &'a str, i64, i64, f64)>,
) -> Result<()> {
    let mut stmt = conn.prepare(
        "INSERT INTO co_changes(src_path, dst_path, co_count, src_commits, prob)
         VALUES (?1, ?2, ?3, ?4, ?5)",
    )?;
    for (src, dst, co_count, src_commits, prob) in rows {
        stmt.execute(rusqlite::params![src, dst, co_count, src_commits, prob])?;
    }
    Ok(())
}

/// Carry forward `co_changes` rows from the attached `old_db` when `HEAD` is unchanged.
pub fn carry_forward_co_changes(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "INSERT INTO co_changes(src_path, dst_path, co_count, src_commits, prob)
         SELECT src_path, dst_path, co_count, src_commits, prob FROM old_db.co_changes;",
    )?;
    Ok(())
}
