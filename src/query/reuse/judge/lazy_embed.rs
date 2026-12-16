//! Streaming lazy embedding for `eg reuse --deep` and the main-repo MCP worker.

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};

use super::f16::encode_f16_le;
use super::{is_embeddable_span, read_safe_lines, slice_lines, JudgeSession};
use crate::db::{
    meta_get, meta_keys, upsert_symbol_embeddings, SymbolEmbeddingRow, UpsertEmbeddingsOutcome,
    VerifiedEmbeddingRow,
};
use crate::query::reuse::{language_family_for, QueryCtx};

pub(crate) const EMBED_BATCH_SIZE: usize = 32;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum LazyEmbedStatus {
    Completed,
    StoppedOrPaused,
    LockBusy,
    StaleSnapshot,
}

struct PendingEmbed {
    symbol_id: i64,
    file_path: String,
    line_start: i64,
    line_end: i64,
    lang: String,
    model_stamp: String,
    body: String,
    body_hash: i64,
}

struct DbSymbolRow {
    id: i64,
    file_path: String,
    line_start: i64,
    line_end: i64,
    ast_flags: u32,
    se_lang: Option<String>,
    se_stamp: Option<String>,
    se_hash: Option<i64>,
}

/// Foreground entry point for `eg reuse --deep`.
pub(super) fn populate_missing_embeddings(ctx: &QueryCtx<'_>, sess: &mut JudgeSession) {
    let _ = populate_missing_embeddings_with_control(ctx, sess, None, None);
}

/// Streaming batch lazy-embed with cooperative `stop`/`pause` and `BUILT_AT` guard.
pub(crate) fn populate_missing_embeddings_with_control(
    ctx: &QueryCtx<'_>,
    sess: &mut JudgeSession,
    stop: Option<&AtomicBool>,
    pause: Option<&AtomicBool>,
) -> LazyEmbedStatus {
    let Ok(canon_root) = std::fs::canonicalize(ctx.root) else {
        return LazyEmbedStatus::Completed;
    };
    let built_at = meta_get(ctx.conn, meta_keys::BUILT_AT);
    // Collect lightweight row metadata and drop the SQLite statement before
    // streaming batches so `ctx.conn` holds no SHARED lock when
    // `upsert_symbol_embeddings` upgrades to an IMMEDIATE write transaction.
    let db_rows = load_candidate_rows(ctx.conn);

    let mut current_file: Option<(String, Option<Vec<String>>)> = None;
    let mut buffers: BTreeMap<String, Vec<PendingEmbed>> = BTreeMap::new();
    for row in db_rows {
        if should_yield(stop, pause) {
            return LazyEmbedStatus::StoppedOrPaused;
        }
        let Some(item) = prepare_pending(ctx.root, &canon_root, sess, &mut current_file, row)
        else {
            continue;
        };
        let lang = item.lang.clone();
        let buf = buffers.entry(lang.clone()).or_default();
        buf.push(item);
        if buf.len() >= EMBED_BATCH_SIZE {
            let batch = std::mem::take(buf);
            let status = flush_batch(ctx.root, built_at.as_deref(), sess, &lang, &batch);
            if status != LazyEmbedStatus::Completed {
                return status;
            }
        }
    }

    for (lang, batch) in buffers {
        if batch.is_empty() {
            continue;
        }
        if should_yield(stop, pause) {
            return LazyEmbedStatus::StoppedOrPaused;
        }
        let status = flush_batch(ctx.root, built_at.as_deref(), sess, &lang, &batch);
        if status != LazyEmbedStatus::Completed {
            return status;
        }
    }
    LazyEmbedStatus::Completed
}

fn load_candidate_rows(conn: &rusqlite::Connection) -> Vec<DbSymbolRow> {
    let Ok(mut stmt) = conn.prepare(
        "SELECT s.id, s.file_path, s.line_start, s.line_end, s.ast_flags,
                se.lang, se.model_stamp, se.body_hash
         FROM symbols s
         LEFT JOIN symbol_embeddings se ON se.symbol_id = s.id
         WHERE s.is_test = 0 AND s.kind IN ('function', 'method')
         ORDER BY s.file_path, s.line_start, s.id",
    ) else {
        return Vec::new();
    };
    let Ok(rows) = stmt.query_map([], map_db_row) else {
        return Vec::new();
    };
    rows.flatten().collect()
}

fn map_db_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<DbSymbolRow> {
    Ok(DbSymbolRow {
        id: r.get(0)?,
        file_path: r.get(1)?,
        line_start: r.get(2)?,
        line_end: r.get(3)?,
        ast_flags: r.get::<_, i64>(4)?.max(0) as u32,
        se_lang: r.get(5)?,
        se_stamp: r.get(6)?,
        se_hash: r.get(7)?,
    })
}

fn should_yield(stop: Option<&AtomicBool>, pause: Option<&AtomicBool>) -> bool {
    stop.is_some_and(|f| f.load(Ordering::Acquire))
        || pause.is_some_and(|f| f.load(Ordering::Acquire))
}

fn prepare_pending(
    root: &Path,
    canon_root: &Path,
    sess: &JudgeSession,
    current_file: &mut Option<(String, Option<Vec<String>>)>,
    row: DbSymbolRow,
) -> Option<PendingEmbed> {
    if !is_embeddable_span(row.line_start, row.line_end) {
        return None;
    }
    let spec = sess
        .registry()
        .get(language_family_for(&row.file_path, row.ast_flags))?;
    let lines = load_current_file_lines(root, canon_root, current_file, &row.file_path)?;
    let body = slice_lines(lines, row.line_start as usize, row.line_end as usize)?;
    let body_hash = crate::hash::fnv1a64(body.as_bytes()) as i64;
    let up_to_date = row.se_lang.as_deref() == Some(spec.name.as_str())
        && row.se_stamp.as_deref() == Some(spec.model_stamp.as_str())
        && row.se_hash == Some(body_hash);
    (!up_to_date).then(|| PendingEmbed {
        symbol_id: row.id,
        file_path: row.file_path,
        line_start: row.line_start,
        line_end: row.line_end,
        lang: spec.name.clone(),
        model_stamp: spec.model_stamp.clone(),
        body,
        body_hash,
    })
}

fn load_current_file_lines<'a>(
    root: &Path,
    canon_root: &Path,
    current_file: &'a mut Option<(String, Option<Vec<String>>)>,
    file_path: &str,
) -> Option<&'a [String]> {
    let needs_load = current_file
        .as_ref()
        .is_none_or(|(cached, _)| cached != file_path);
    if needs_load {
        let lines = read_safe_lines(root, canon_root, file_path);
        *current_file = Some((file_path.to_string(), lines));
    }
    current_file.as_ref()?.1.as_deref()
}

fn flush_batch(
    root: &Path,
    built_at: Option<&str>,
    sess: &mut JudgeSession,
    lang: &str,
    batch: &[PendingEmbed],
) -> LazyEmbedStatus {
    let refs: Vec<&str> = batch.iter().map(|p| p.body.as_str()).collect();
    let mut rows = Vec::with_capacity(batch.len());
    if let Some(vecs) = sess.embed_batch(lang, &refs) {
        for (item, vec) in batch.iter().zip(vecs) {
            rows.push(build_verified_row(item, &vec));
        }
    } else {
        for item in batch {
            if let Some(vec) = sess.embed(lang, &item.body) {
                rows.push(build_verified_row(item, &vec));
            }
        }
    }
    if rows.is_empty() {
        return LazyEmbedStatus::Completed;
    }
    match upsert_symbol_embeddings(root, built_at, &rows) {
        Ok(UpsertEmbeddingsOutcome::Written(_)) => LazyEmbedStatus::Completed,
        Ok(UpsertEmbeddingsOutcome::LockBusy) => LazyEmbedStatus::LockBusy,
        Ok(UpsertEmbeddingsOutcome::StaleSnapshot) | Err(_) => LazyEmbedStatus::StaleSnapshot,
    }
}

fn build_verified_row(item: &PendingEmbed, vec: &[f32]) -> VerifiedEmbeddingRow {
    VerifiedEmbeddingRow {
        row: SymbolEmbeddingRow {
            symbol_id: item.symbol_id,
            lang: item.lang.clone(),
            model_stamp: item.model_stamp.clone(),
            body_hash: item.body_hash,
            dim: vec.len() as i64,
            vec: encode_f16_le(vec),
        },
        file_path: item.file_path.clone(),
        line_start: item.line_start,
        line_end: item.line_end,
    }
}
