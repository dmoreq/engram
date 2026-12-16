//! Revision-row mechanics for the one-row-per-key memory store: current-row
//! probe, FNV collision confirmation, insert/update with `memory_refs` and FTS
//! synchronization.

use super::*;
use rusqlite::OptionalExtension;

pub(super) struct Revision {
    pub(super) id: i64,
    pub(super) rev: i64,
    pub(super) content_hash: i64,
}

pub(super) fn current_revision(
    tx: &rusqlite::Transaction<'_>,
    key: &str,
) -> Result<Option<Revision>> {
    tx.query_row(
        "SELECT id, rev, content_hash FROM memories WHERE key = ?1",
        rusqlite::params![key],
        |r| {
            Ok(Revision {
                id: r.get(0)?,
                rev: r.get(1)?,
                content_hash: r.get(2)?,
            })
        },
    )
    .optional()
    .map_err(map_memory_err)
}

/// Confirm a content-hash match against the stored fields before reporting a
/// duplicate: FNV-1a collisions must update the revision, not skip the write.
pub(super) fn stored_content_matches(
    tx: &rusqlite::Transaction<'_>,
    row_id: i64,
    note: &MemNoteInput<'_>,
) -> Result<bool> {
    let (kind, body, tags, refs) = tx
        .query_row(
            "SELECT kind, body, tags, refs FROM memories WHERE id = ?1",
            rusqlite::params![row_id],
            |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, String>(3)?,
                ))
            },
        )
        .map_err(map_memory_err)?;
    Ok(kind == note.kind && body == note.body && tags == note.tags && refs == note.refs)
}

pub(super) fn insert_memory_refs(
    tx: &rusqlite::Transaction<'_>,
    memory_id: i64,
    records: &[MemoryRefRecord],
) -> Result<()> {
    if records.is_empty() {
        return Ok(());
    }
    let mut stmt = tx
        .prepare_cached(
            "INSERT OR REPLACE INTO memory_refs(memory_id, ref_raw, file_path, symbol_name, anchor_hash)
             VALUES (?1, ?2, ?3, ?4, ?5)",
        )
        .map_err(map_memory_err)?;
    for rec in records {
        stmt.execute(rusqlite::params![
            memory_id,
            rec.ref_raw,
            rec.file_path,
            rec.symbol_name,
            rec.anchor_hash,
        ])
        .map_err(map_memory_err)?;
    }
    Ok(())
}

pub(super) fn replace_memory_refs(
    tx: &rusqlite::Transaction<'_>,
    memory_id: i64,
    records: &[MemoryRefRecord],
) -> Result<()> {
    tx.execute(
        "DELETE FROM memory_refs WHERE memory_id = ?1",
        rusqlite::params![memory_id],
    )
    .map_err(map_memory_err)?;
    insert_memory_refs(tx, memory_id, records)
}

pub(super) fn insert_new_memory(
    tx: &rusqlite::Transaction<'_>,
    note: &MemNoteInput<'_>,
    now: i64,
    hash: i64,
    fts_unicode: &str,
) -> Result<()> {
    let created_at = note.created_at.unwrap_or(now);
    let updated_at = note.updated_at.unwrap_or(created_at);
    let init_rev = note.initial_rev.unwrap_or(1).max(1);
    tx.execute(
        "INSERT INTO memories(key, rev, kind, session, body, tags, refs, content_hash, source, created_at, updated_at, anchored_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?11)",
        rusqlite::params![
            note.key,
            init_rev,
            note.kind,
            note.session,
            note.body,
            note.tags,
            note.refs,
            hash,
            note.source,
            created_at,
            updated_at,
        ],
    )
    .map_err(map_memory_err)?;
    let new_id = tx.last_insert_rowid();
    insert_memory_refs(tx, new_id, note.ref_records)?;
    tx.execute(
        "INSERT INTO memories_fts(rowid, text) VALUES (?1, ?2)",
        rusqlite::params![new_id, fts_unicode],
    )
    .map_err(map_memory_err)?;
    Ok(())
}

pub(super) fn update_existing_memory(
    tx: &rusqlite::Transaction<'_>,
    row: &Revision,
    note: &MemNoteInput<'_>,
    now: i64,
    hash: i64,
    fts_unicode: &str,
) -> Result<i64> {
    let new_rev = (row.rev + 1).max(note.initial_rev.unwrap_or(0));
    let updated_at = note.updated_at.unwrap_or(now);
    tx.execute(
        "UPDATE memories SET rev = ?1, kind = ?2, session = ?3, body = ?4, tags = ?5, refs = ?6,
         content_hash = ?7, source = ?8, updated_at = ?9, anchored_at = ?9 WHERE id = ?10",
        rusqlite::params![
            new_rev,
            note.kind,
            note.session,
            note.body,
            note.tags,
            note.refs,
            hash,
            note.source,
            updated_at,
            row.id,
        ],
    )
    .map_err(map_memory_err)?;
    replace_memory_refs(tx, row.id, note.ref_records)?;
    tx.execute(
        "DELETE FROM memories_fts WHERE rowid = ?1",
        rusqlite::params![row.id],
    )
    .map_err(map_memory_err)?;
    tx.execute(
        "INSERT INTO memories_fts(rowid, text) VALUES (?1, ?2)",
        rusqlite::params![row.id, fts_unicode],
    )
    .map_err(map_memory_err)?;
    Ok(new_rev)
}
