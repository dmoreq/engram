//! Memory rows and one-row-per-key writes: content dedup, in-place revision
//! updates, `memory_refs` synchronization, touch, and overlap queries.

use super::*;
use revision::{
    current_revision, insert_new_memory, replace_memory_refs, stored_content_matches,
    update_existing_memory, Revision,
};
use rusqlite::OptionalExtension;

/// Unix seconds (writes stamp created_at/updated_at/anchored_at).
pub fn unix_now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

/// One memory note row as returned to the presentation layer.
#[derive(Debug, Clone)]
pub struct MemRow {
    pub id: i64,
    pub key: String,
    pub rev: i64,
    pub kind: String,
    pub session: String,
    pub body: String,
    pub tags: String,
    pub refs: String,
    pub source: String,
    pub created_at: i64,
    pub updated_at: i64,
    pub anchored_at: i64,
}

pub(super) const MEM_ROW_SQL: &str =
    "id, key, rev, kind, session, body, tags, refs, source, created_at, updated_at, anchored_at";

impl MemRow {
    /// The freshness anchor: `max(anchored_at, updated_at, created_at)`.
    pub fn anchor(&self) -> i64 {
        self.anchored_at.max(self.updated_at).max(self.created_at)
    }
}

pub(super) fn mem_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<MemRow> {
    Ok(MemRow {
        id: r.get(0)?,
        key: r.get(1)?,
        rev: r.get(2)?,
        kind: r.get(3)?,
        session: r.get(4)?,
        body: r.get(5)?,
        tags: r.get(6)?,
        refs: r.get(7)?,
        source: r.get(8)?,
        created_at: r.get(9)?,
        updated_at: r.get(10)?,
        anchored_at: r.get(11)?,
    })
}

/// One normalized citation-lock ref record persisted in `memory_refs`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MemoryRefRecord {
    pub ref_raw: String,
    pub file_path: String,
    pub symbol_name: String,
    pub anchor_hash: i64,
}

/// Validated note ready for the write transaction.
pub struct MemNoteInput<'a> {
    pub key: &'a str,
    pub kind: &'a str,
    pub tags: &'a str,
    pub refs: &'a str,
    pub ref_records: &'a [MemoryRefRecord],
    pub session: &'a str,
    pub body: &'a str,
    pub source: &'a str,
    pub created_at: Option<i64>,
    pub updated_at: Option<i64>,
    pub initial_rev: Option<i64>,
}

/// Write outcome: a new revision or an idempotent duplicate.
#[derive(Debug, PartialEq, Eq)]
pub enum MemWriteOutcome {
    Written {
        rev: i64,
        superseded_rev: Option<i64>,
    },
    Duplicate {
        rev: i64,
    },
}

/// `execute_batch` reports statement failures as `SqlInputError`; `execute`
/// reports them as `SqliteFailure`. Both shapes must classify "already
/// exists" so a concurrent creator can fall through to the version gate.
pub(super) fn is_already_exists(e: &rusqlite::Error) -> bool {
    matches!(
        e,
        rusqlite::Error::SqliteFailure(_, Some(msg)) | rusqlite::Error::SqlInputError { msg, .. }
            if msg.contains("already exists")
    )
}

pub fn memory_write(
    conn: &mut Connection,
    note: &MemNoteInput<'_>,
    now: i64,
) -> Result<MemWriteOutcome> {
    let (hash, fts_unicode) = note_digest(note);
    let tx = conn
        .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
        .map_err(map_memory_err)?;
    let current = current_revision(&tx, note.key)?;
    let outcome = match &current {
        Some(row) if row.content_hash == hash && stored_content_matches(&tx, row.id, note)? => {
            MemWriteOutcome::Duplicate { rev: row.rev }
        }
        _ => apply_note_revision(&tx, current.as_ref(), note, now, hash, &fts_unicode)?,
    };
    tx.commit().map_err(map_memory_err)?;
    Ok(outcome)
}

/// Aggregate outcome of one import batch.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct BatchImportStats {
    pub imported: usize,
    pub skipped: usize,
    pub conflicts: usize,
    pub expired: usize,
}

/// Write many imported notes under ONE `BEGIN IMMEDIATE` and one commit.
pub fn memory_write_batch(
    conn: &mut Connection,
    notes: &[MemNoteInput<'_>],
    now: i64,
    force: bool,
) -> Result<BatchImportStats> {
    let tx = conn
        .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
        .map_err(map_memory_err)?;
    let mut stats = BatchImportStats::default();
    for note in notes {
        let (hash, fts_unicode) = note_digest(note);
        let current = current_revision(&tx, note.key)?;
        if let Some(row) = &current {
            if row.content_hash == hash && stored_content_matches(&tx, row.id, note)? {
                stats.skipped += 1;
                continue;
            }
            if !force {
                stats.conflicts += 1;
                continue;
            }
        }
        apply_note_revision(&tx, current.as_ref(), note, now, hash, &fts_unicode)?;
        stats.imported += 1;
    }
    tx.commit().map_err(map_memory_err)?;
    Ok(stats)
}

fn note_digest(note: &MemNoteInput<'_>) -> (i64, String) {
    let hash = crate::memory::mem_content_hash(note.kind, note.body, note.tags, note.refs) as i64;
    let fts = crate::memory::mem_fts_text(note.key, note.tags, note.body);
    (hash, fts)
}

/// Update the current revision in place, or insert revision 1 when the key is new.
fn apply_note_revision(
    tx: &rusqlite::Transaction<'_>,
    current: Option<&Revision>,
    note: &MemNoteInput<'_>,
    now: i64,
    hash: i64,
    fts_unicode: &str,
) -> Result<MemWriteOutcome> {
    match current {
        Some(row) => Ok(MemWriteOutcome::Written {
            rev: update_existing_memory(tx, row, note, now, hash, fts_unicode)?,
            superseded_rev: Some(row.rev),
        }),
        None => {
            insert_new_memory(tx, note, now, hash, fts_unicode)?;
            Ok(MemWriteOutcome::Written {
                rev: 1,
                superseded_rev: None,
            })
        }
    }
}

/// Refresh `anchored_at = now` and re-compute `memory_refs` anchor hashes
/// without bumping `rev` or `updated_at`. Returns `Ok(None)` if missing.
pub fn memory_touch_with_refs(
    conn: &mut Connection,
    key: &str,
    now: i64,
    build_refs: impl FnOnce(&str) -> Vec<MemoryRefRecord>,
) -> Result<Option<i64>> {
    let tx = conn
        .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
        .map_err(map_memory_err)?;
    let found: Option<(i64, i64, String)> = tx
        .query_row(
            "SELECT id, rev, refs FROM memories WHERE key = ?1",
            rusqlite::params![key],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .optional()
        .map_err(map_memory_err)?;
    let Some((id, rev, refs)) = found else {
        return Ok(None);
    };
    tx.execute(
        "UPDATE memories SET anchored_at = ?1 WHERE id = ?2",
        rusqlite::params![now, id],
    )
    .map_err(map_memory_err)?;
    let records = build_refs(&refs);
    replace_memory_refs(&tx, id, &records)?;
    tx.commit().map_err(map_memory_err)?;
    Ok(Some(rev))
}

/// Total count and up to `limit` distinct keys `!= exclude_key` referencing `file_path`.
pub fn overlapping_ref_keys(
    conn: &Connection,
    exclude_key: &str,
    file_path: &str,
    limit: usize,
) -> Result<(usize, Vec<String>)> {
    let total: i64 = conn
        .query_row(
            "SELECT COUNT(DISTINCT m.key)
             FROM memories m
             JOIN memory_refs r ON m.id = r.memory_id
             WHERE r.file_path = ?1 AND m.key != ?2",
            rusqlite::params![file_path, exclude_key],
            |r| r.get(0),
        )
        .map_err(map_memory_err)?;
    let mut stmt = conn
        .prepare_cached(
            "SELECT DISTINCT m.key
             FROM memories m
             JOIN memory_refs r ON m.id = r.memory_id
             WHERE r.file_path = ?1 AND m.key != ?2
             ORDER BY m.updated_at DESC, m.key ASC
             LIMIT ?3",
        )
        .map_err(map_memory_err)?;
    let rows = stmt
        .query_map(
            rusqlite::params![file_path, exclude_key, limit as i64],
            |r| r.get::<_, String>(0),
        )
        .map_err(map_memory_err)?;
    let mut keys = Vec::new();
    for row in rows {
        keys.push(row.map_err(map_memory_err)?);
    }
    Ok((total as usize, keys))
}

/// Up to `limit` keys `!= exclude_key` where `kind = 'directive'` and whitespace-split `tags` contains `tag`.
pub fn overlapping_directive_keys(
    conn: &Connection,
    exclude_key: &str,
    tag: &str,
    limit: usize,
) -> Result<Vec<String>> {
    if limit == 0 || tag.is_empty() {
        return Ok(Vec::new());
    }
    let mut stmt = conn
        .prepare_cached(
            "SELECT key, tags FROM memories
             WHERE kind = 'directive' AND key != ?1
             ORDER BY updated_at DESC, key ASC",
        )
        .map_err(map_memory_err)?;
    let rows = stmt
        .query_map(rusqlite::params![exclude_key], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
        })
        .map_err(map_memory_err)?;
    let mut keys = Vec::new();
    for row in rows {
        let (key, tags) = row.map_err(map_memory_err)?;
        if tags.split_whitespace().any(|t| t == tag) {
            keys.push(key);
            if keys.len() >= limit {
                break;
            }
        }
    }
    Ok(keys)
}

mod revision;
