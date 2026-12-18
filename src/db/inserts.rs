//! Build-phase inserts: files, symbols, edges, and FTS population under the caller-owned transaction.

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
    /// Test file classification (schema v22).
    pub is_test: bool,
    /// Commit touch count in the git co-change window (schema v22).
    pub churn: i64,
}

/// Insert one row per extracted file, returning assigned IDs in input order.
pub fn insert_files(conn: &Connection, rows: &[FilesRow]) -> Result<Vec<i64>> {
    let mut ids = Vec::with_capacity(rows.len());
    let mut stmt = conn.prepare(
        "INSERT INTO files(id, path, size, mtime, content_hash, parse_status, error_nodes, unresolved, is_test, churn)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
    )?;
    for (idx, r) in rows.iter().enumerate() {
        let id = (idx + 1) as i64;
        stmt.execute(rusqlite::params![
            id,
            r.rel,
            r.size,
            r.mtime,
            r.content_hash,
            r.parse_status,
            r.error_nodes as i64,
            r.unresolved as i64,
            i64::from(r.is_test),
            r.churn
        ])?;
        ids.push(id);
    }
    Ok(ids)
}

/// Insert extracted symbols, returning assigned IDs in input order.
pub fn insert_symbols(
    conn: &Connection,
    symbols: &[NewSymbol],
    file_ids: &[i64],
    file_paths: &[String],
) -> Result<Vec<i64>> {
    let mut ids = Vec::with_capacity(symbols.len());
    let mut stmt = conn.prepare(
        "INSERT INTO symbols(id, kind, name, qualname, file_id, file_path, line_start, line_end, signature, doc_summary, is_test, return_type, ast_minhash, stmt_hashes, ast_nodes, ast_flags, pagerank, cyclomatic)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18)",
    )?;
    for (idx, s) in symbols.iter().enumerate() {
        let id = (idx + 1) as i64;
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
            s.doc_summary,
            i64::from(s.is_test),
            s.return_type,
            s.ast_minhash.as_slice(),
            s.stmt_hashes.as_slice(),
            i64::from(s.ast_nodes),
            i64::from(s.ast_flags),
            s.pagerank,
            i64::from(s.cyclomatic),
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
    doc_summary: &str,
) {
    use std::fmt::Write;
    buf.clear();
    let q = crate::extract::split_ident(qualname);
    let n = crate::extract::split_ident(name);
    let p = crate::extract::split_ident(path);
    let s = crate::extract::split_ident(signature);
    let d = crate::extract::split_ident(doc_summary);
    let _ = write!(buf, "{q} {q} {n} {n} {p} {s} {d}");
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
        "SELECT id, qualname, name, file_path, signature, doc_summary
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
        let doc_summary = r.get_ref(5)?.as_str().map_err(rusqlite::Error::from)?;
        write_fts_text(&mut buf, qualname, name, path, signature, doc_summary);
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

#[derive(Debug, Clone)]
pub struct CarriedEmbedding {
    pub file_path: String,
    pub qualname: String,
    pub lang: String,
    pub model_stamp: String,
    pub body_hash: i64,
    pub dim: i64,
    pub vec: Vec<u8>,
    pub search_vec: Vec<u8>,
}

#[derive(Debug, Clone)]
pub struct SymbolEmbeddingRow {
    pub symbol_id: i64,
    pub lang: String,
    pub model_stamp: String,
    pub body_hash: i64,
    pub dim: i64,
    pub vec: Vec<u8>,
    pub search_vec: Vec<u8>,
}

pub fn load_carried_embeddings(conn: &Connection) -> Result<Vec<CarriedEmbedding>> {
    let mut stmt = conn.prepare(
        "SELECT s.file_path, s.qualname, se.lang, se.model_stamp, se.body_hash, se.dim, se.vec, se.search_vec
         FROM symbol_embeddings se
         JOIN symbols s ON s.id = se.symbol_id
         WHERE se.dim > 0 AND se.dim <= 4096 AND length(se.vec) = se.dim * 2",
    )?;
    let rows = stmt.query_map([], |r| {
        Ok(CarriedEmbedding {
            file_path: r.get(0)?,
            qualname: r.get(1)?,
            lang: r.get(2)?,
            model_stamp: r.get(3)?,
            body_hash: r.get(4)?,
            dim: r.get(5)?,
            vec: r.get(6)?,
            search_vec: r.get(7)?,
        })
    })?;
    Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
}

pub fn insert_symbol_embeddings(conn: &Connection, rows: &[SymbolEmbeddingRow]) -> Result<()> {
    if rows.is_empty() {
        return Ok(());
    }
    let mut stmt = conn.prepare(
        "INSERT OR REPLACE INTO symbol_embeddings(symbol_id, lang, model_stamp, body_hash, dim, vec, search_vec)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
    )?;
    for r in rows {
        stmt.execute(rusqlite::params![
            r.symbol_id,
            r.lang,
            r.model_stamp,
            r.body_hash,
            r.dim,
            r.vec,
            r.search_vec
        ])?;
    }
    Ok(())
}

pub(super) fn filter_matching_symbol_rows(
    tx: &rusqlite::Transaction<'_>,
    rows: &[super::VerifiedEmbeddingRow],
) -> Result<Vec<SymbolEmbeddingRow>> {
    let mut check = tx.prepare_cached(
        "SELECT 1 FROM symbols WHERE id = ?1 AND file_path = ?2 AND line_start = ?3 AND line_end = ?4",
    )?;
    let mut valid = Vec::with_capacity(rows.len());
    for item in rows {
        let ok = check
            .query_row(
                rusqlite::params![
                    item.row.symbol_id,
                    item.file_path,
                    item.line_start,
                    item.line_end
                ],
                |_| Ok(()),
            )
            .is_ok();
        if ok {
            valid.push(item.row.clone());
        }
    }
    Ok(valid)
}
