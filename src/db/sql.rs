//! SQL scaffolding shared by the db submodules: the chunked `IN (...)` bind
//! contract and the fixed-width integer row mappers used by counter queries.
//! No filesystem access lives here.

use std::collections::HashSet;
use std::fs;
use std::path::Path;

use rusqlite::Connection;

use crate::error::Result;

/// Batch size for every `IN (...)` bind list. SQLite's variable limit is 999;
/// 500 keeps headroom for the other bound parameters in the same statement.
pub(crate) const SQL_CHUNK: usize = 500;

/// `?,?,...` placeholders for an `IN (...)` list of `count` bound values.
pub(crate) fn sql_placeholders(count: usize) -> String {
    std::iter::repeat_n("?", count)
        .collect::<Vec<_>>()
        .join(",")
}

/// Chunked IN-query scaffold: slices `values` into `SQL_CHUNK` batches
/// (SQLite's variable limit) and runs `body` per batch with the connection,
/// the batch's placeholder list, and the batch's value slice. `&Transaction`
/// call sites deref to `Connection`.
pub(crate) fn for_each_chunk<T: rusqlite::ToSql, F>(
    conn: &Connection,
    values: &[T],
    mut body: F,
) -> Result<()>
where
    F: FnMut(&Connection, &str, &[T]) -> Result<()>,
{
    for chunk in values.chunks(SQL_CHUNK) {
        body(conn, &sql_placeholders(chunk.len()), chunk)?;
    }
    Ok(())
}

/// Row mappers for the fixed-width integer tuples used by counter queries.
pub(crate) fn ints3(r: &rusqlite::Row<'_>) -> rusqlite::Result<(i64, i64, i64)> {
    Ok((r.get(0)?, r.get(1)?, r.get(2)?))
}

pub(crate) fn ints4(r: &rusqlite::Row<'_>) -> rusqlite::Result<(i64, i64, i64, i64)> {
    Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))
}
/// Escape LIKE metacharacters so a ref containing `%` or `_` cannot match an
/// arbitrary path and report itself verified. Pair with `ESCAPE '\\'` on every
/// LIKE term built from caller-controlled text.
pub(crate) fn like_escape(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len() + 2);
    for ch in raw.chars() {
        if matches!(ch, '%' | '_' | '\\') {
            out.push('\\');
        }
        out.push(ch);
    }
    out
}

/// Create the secondary indexes after every bulk insert. The final schema is
/// identical to the historical schema.sql layout; only the creation order moves.
pub(crate) fn create_secondary_indexes(conn: &Connection) -> Result<()> {
    conn.execute_batch(include_str!("../../schema/indexes.sql"))?;
    Ok(())
}

/// First line's leading integer of the lock file, when it parses.
pub(crate) fn read_lock_pid(lock_path: &Path) -> Option<u32> {
    fs::read_to_string(lock_path)
        .ok()?
        .lines()
        .next()?
        .split_whitespace()
        .next()?
        .parse::<u32>()
        .ok()
}

/// Distinct unresolved call target names (both full `dst_name` and its trailing
/// leaf) used by YAGNI/slimming vetoes.
pub(crate) fn load_unresolved_call_names(conn: &Connection) -> Result<HashSet<String>> {
    let mut names = HashSet::new();
    let mut stmt =
        conn.prepare("SELECT DISTINCT dst_name FROM unresolved_calls WHERE kind = 'call'")?;
    let mut rows = stmt.query([])?;
    while let Some(r) = rows.next()? {
        let dst: String = r.get(0)?;
        if let Some(leaf) = dst.rsplit(['.', ':']).next().filter(|s| !s.is_empty()) {
            names.insert(leaf.to_string());
        }
        names.insert(dst);
    }
    Ok(names)
}
