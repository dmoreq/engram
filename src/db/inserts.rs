//! Build-phase inserts: files, symbols, edges, and FTS population under the caller-owned transaction.

use super::*;

const INSERT_BATCH: usize = 64;

pub(super) fn batch_insert_sql(prefix: &str, cols: usize, rows: usize) -> String {
    use std::fmt::Write;
    let mut sql = String::with_capacity(prefix.len() + rows * (cols * 4 + 4));
    sql.push_str(prefix);
    let mut param = 1usize;
    for r in 0..rows {
        if r > 0 {
            sql.push(',');
        }
        sql.push('(');
        for c in 0..cols {
            if c > 0 {
                sql.push(',');
            }
            let _ = write!(sql, "?{param}");
            param += 1;
        }
        sql.push(')');
    }
    sql
}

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
    if unresolved.is_empty() {
        return Ok(());
    }
    let prefix = "INSERT INTO unresolved_calls(file_id, dst_name, kind, site_line) VALUES ";
    let mut batch_stmt = (unresolved.len() >= INSERT_BATCH)
        .then(|| conn.prepare(&batch_insert_sql(prefix, 4, INSERT_BATCH)))
        .transpose()?;
    let mut single_stmt = conn.prepare(
        "INSERT INTO unresolved_calls(file_id, dst_name, kind, site_line) VALUES (?1, ?2, ?3, ?4)",
    )?;
    let mut vals: Vec<(i64, &str, &str, i64)> = Vec::with_capacity(INSERT_BATCH);
    for chunk in unresolved.chunks(INSERT_BATCH) {
        if chunk.len() == INSERT_BATCH {
            if let Some(stmt) = batch_stmt.as_mut() {
                vals.clear();
                for u in chunk {
                    vals.push((
                        file_ids[u.file_idx],
                        u.name.as_str(),
                        u.kind.as_str(),
                        u.site_line as i64,
                    ));
                }
                let mut refs: Vec<&dyn rusqlite::ToSql> = Vec::with_capacity(INSERT_BATCH * 4);
                for (fid, name, kind, line) in &vals {
                    refs.push(fid);
                    refs.push(name);
                    refs.push(kind);
                    refs.push(line);
                }
                stmt.execute(rusqlite::params_from_iter(refs.iter().copied()))?;
                continue;
            }
        }
        for u in chunk {
            single_stmt.execute(rusqlite::params![
                file_ids[u.file_idx],
                u.name.as_str(),
                u.kind.as_str(),
                u.site_line as i64
            ])?;
        }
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
    if rows.is_empty() {
        return Ok(());
    }
    let prefix = "INSERT INTO edges(src_id, dst_id, dst_name, kind, confidence, site_line) VALUES ";
    let mut batch_stmt = (rows.len() >= INSERT_BATCH)
        .then(|| conn.prepare(&batch_insert_sql(prefix, 6, INSERT_BATCH)))
        .transpose()?;
    let mut single_stmt = conn.prepare(
        "INSERT INTO edges(src_id, dst_id, dst_name, kind, confidence, site_line)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
    )?;
    let mut scalars: Vec<(&'static str, i64)> = Vec::with_capacity(INSERT_BATCH);
    for chunk in rows.chunks(INSERT_BATCH) {
        if chunk.len() == INSERT_BATCH {
            if let Some(stmt) = batch_stmt.as_mut() {
                scalars.clear();
                for e in chunk {
                    scalars.push((e.confidence.as_str(), e.site_line as i64));
                }
                let mut refs: Vec<&dyn rusqlite::ToSql> = Vec::with_capacity(INSERT_BATCH * 6);
                for (e, (conf, line)) in chunk.iter().zip(scalars.iter()) {
                    refs.push(&e.src_id);
                    refs.push(&e.dst_id);
                    refs.push(&e.dst_name);
                    refs.push(&e.kind);
                    refs.push(conf);
                    refs.push(line);
                }
                stmt.execute(rusqlite::params_from_iter(refs.iter().copied()))?;
                continue;
            }
        }
        for e in chunk {
            single_stmt.execute(rusqlite::params![
                e.src_id,
                e.dst_id,
                e.dst_name,
                e.kind,
                e.confidence.as_str(),
                e.site_line as i64
            ])?;
        }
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
    use crate::extract::split_ident_into;
    buf.clear();
    split_ident_into(buf, qualname);
    buf.push(' ');
    split_ident_into(buf, qualname);
    buf.push(' ');
    split_ident_into(buf, name);
    buf.push(' ');
    split_ident_into(buf, name);
    buf.push(' ');
    split_ident_into(buf, path);
    buf.push(' ');
    split_ident_into(buf, signature);
    buf.push(' ');
    split_ident_into(buf, doc_summary);
}

/// Populate the FTS5 symbol-search index directly from in-memory symbols
/// and file paths without re-reading the freshly written `symbols` table.
pub fn populate_symbols_fts_direct(
    conn: &Connection,
    symbols: &[NewSymbol],
    file_paths: &[String],
) -> Result<()> {
    let mut ins = conn.prepare("INSERT INTO symbols_fts(rowid, text) VALUES (?1, ?2)")?;
    let mut buf = String::new();
    for (idx, s) in symbols.iter().enumerate() {
        let id = (idx + 1) as i64;
        write_fts_text(
            &mut buf,
            &s.qualname,
            &s.name,
            file_paths[s.file_idx].as_str(),
            &s.signature,
            &s.doc_summary,
        );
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
         WHERE se.dim > 0 AND se.dim <= 4096 AND length(se.vec) = se.dim * 2
         ORDER BY s.file_path, s.qualname, s.line_start, s.id",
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
