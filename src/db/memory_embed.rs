//! SQLite storage helpers for `memory_embeddings` (schema v7).

use rusqlite::{params, Connection, Result};

pub fn upsert_memory_embedding(
    conn: &Connection,
    memory_id: i64,
    model_stamp: &str,
    content_hash: i64,
    dim: i64,
    vec: &[u8],
) -> Result<()> {
    conn.execute(
        "INSERT OR REPLACE INTO memory_embeddings(memory_id, model_stamp, content_hash, dim, vec)
         VALUES (?1, ?2, ?3, ?4, ?5)",
        params![memory_id, model_stamp, content_hash, dim, vec],
    )?;
    Ok(())
}

#[cfg(feature = "judge")]
pub fn load_memory_embeddings(conn: &Connection, model_stamp: &str) -> Result<Vec<(i64, Vec<u8>)>> {
    let mut stmt =
        conn.prepare("SELECT memory_id, vec FROM memory_embeddings WHERE model_stamp = ?1")?;
    let rows = stmt
        .query_map([model_stamp], |r| {
            Ok((r.get::<_, i64>(0)?, r.get::<_, Vec<u8>>(1)?))
        })?
        .collect::<Result<Vec<_>>>()?;
    Ok(rows)
}

#[cfg(feature = "judge")]
pub fn load_unembedded_memory_rows(
    conn: &Connection,
    model_stamp: &str,
) -> Result<Vec<(i64, i64, String)>> {
    let mut stmt = conn.prepare(
        "SELECT m.id, m.content_hash, m.key, m.tags, m.body
         FROM memories m
         LEFT JOIN memory_embeddings me ON me.memory_id = m.id
         WHERE me.memory_id IS NULL OR me.model_stamp != ?1 OR me.content_hash != m.content_hash",
    )?;
    let rows = stmt
        .query_map([model_stamp], |r| {
            let id: i64 = r.get(0)?;
            let hash: i64 = r.get(1)?;
            let key: String = r.get(2)?;
            let tags: String = r.get(3)?;
            let body: String = r.get(4)?;
            let text = if tags.is_empty() {
                format!("key={key}\n{body}")
            } else {
                format!("key={key} tags={tags}\n{body}")
            };
            Ok((id, hash, text))
        })?
        .collect::<Result<Vec<_>>>()?;
    Ok(rows)
}
