//! Batched symbol inserts (`32` rows per SQL statement, `576` parameters).

use super::inserts::batch_insert_sql;
use super::*;

const SYM_BATCH: usize = 32;

struct SymScalars(i64, &'static str, i64, i64, i64, i64, i64, i64);

/// Insert extracted symbols, returning assigned IDs in input order.
pub fn insert_symbols(
    conn: &Connection,
    symbols: &[NewSymbol],
    file_ids: &[i64],
    file_paths: &[String],
) -> Result<Vec<i64>> {
    let mut ids = Vec::with_capacity(symbols.len());
    if symbols.is_empty() {
        return Ok(ids);
    }
    let prefix = "INSERT INTO symbols(id, kind, name, qualname, file_id, file_path, line_start, line_end, signature, doc_summary, is_test, return_type, ast_minhash, stmt_hashes, ast_nodes, ast_flags, pagerank, cyclomatic) VALUES ";
    let mut batch_stmt = (symbols.len() >= SYM_BATCH)
        .then(|| conn.prepare(&batch_insert_sql(prefix, 18, SYM_BATCH)))
        .transpose()?;
    let mut single_stmt = conn.prepare(
        "INSERT INTO symbols(id, kind, name, qualname, file_id, file_path, line_start, line_end, signature, doc_summary, is_test, return_type, ast_minhash, stmt_hashes, ast_nodes, ast_flags, pagerank, cyclomatic)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18)",
    )?;
    let mut scalars: Vec<SymScalars> = Vec::with_capacity(SYM_BATCH);
    let mut base_id = 1i64;
    for chunk in symbols.chunks(SYM_BATCH) {
        if chunk.len() == SYM_BATCH {
            if let Some(stmt) = batch_stmt.as_mut() {
                scalars.clear();
                for (off, s) in chunk.iter().enumerate() {
                    let id = base_id + off as i64;
                    scalars.push(SymScalars(
                        id,
                        s.kind.as_str(),
                        s.line_start as i64,
                        s.line_end as i64,
                        i64::from(s.is_test),
                        i64::from(s.ast_nodes),
                        i64::from(s.ast_flags),
                        i64::from(s.cyclomatic),
                    ));
                    ids.push(id);
                }
                let mut refs: Vec<&dyn rusqlite::ToSql> = Vec::with_capacity(SYM_BATCH * 18);
                for (s, sc) in chunk.iter().zip(scalars.iter()) {
                    refs.push(&sc.0);
                    refs.push(&sc.1);
                    refs.push(&s.name);
                    refs.push(&s.qualname);
                    refs.push(&file_ids[s.file_idx]);
                    refs.push(&file_paths[s.file_idx]);
                    refs.push(&sc.2);
                    refs.push(&sc.3);
                    refs.push(&s.signature);
                    refs.push(&s.doc_summary);
                    refs.push(&sc.4);
                    refs.push(&s.return_type);
                    refs.push(&s.ast_minhash);
                    refs.push(&s.stmt_hashes);
                    refs.push(&sc.5);
                    refs.push(&sc.6);
                    refs.push(&s.pagerank);
                    refs.push(&sc.7);
                }
                stmt.execute(rusqlite::params_from_iter(refs.iter().copied()))?;
                base_id += SYM_BATCH as i64;
                continue;
            }
        }
        for s in chunk {
            let id = base_id;
            base_id += 1;
            single_stmt.execute(rusqlite::params![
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
    }
    Ok(ids)
}
