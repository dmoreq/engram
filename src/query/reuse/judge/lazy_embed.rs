//! Streaming lazy embedding for `eg reuse --deep` and the main-repo MCP worker.

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};

use super::client::EmbedTaskKind;
use super::f16::encode_f16_le;
use super::{is_embeddable_span, read_safe_lines, slice_lines, JudgeSession};
use crate::db::{
    meta_get, meta_keys, upsert_symbol_embeddings, SymbolEmbeddingRow, UpsertEmbeddingsOutcome,
    VerifiedEmbeddingRow,
};
use crate::query::reuse::{language_family_for, QueryCtx};

pub(crate) const EMBED_BATCH_SIZE: usize = 32;
const MAX_CLI_LAZY_EMBED: usize = 64;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum LazyEmbedStatus {
    Completed,
    StoppedOrPaused,
    LockBusy,
    StaleSnapshot,
    JudgeFailed,
}

const SEARCH_VEC_DIM: usize = 128;

struct PendingEmbed {
    symbol_id: i64,
    file_path: String,
    line_start: i64,
    line_end: i64,
    lang: String,
    model_stamp: String,
    body: String,
    card: String,
    body_hash: i64,
}

pub(crate) struct DbSymbolRow {
    id: i64,
    file_path: String,
    line_start: i64,
    line_end: i64,
    ast_flags: u32,
    qualname: String,
    signature: String,
    se_lang: Option<String>,
    se_stamp: Option<String>,
    se_hash: Option<i64>,
}

pub(crate) struct CandidateSnapshot {
    pub(crate) built_at: Option<String>,
    pub(crate) rows: Vec<DbSymbolRow>,
}

/// Read only `BUILT_AT` and drop the read connection immediately.
pub(crate) fn read_built_at(root: &Path) -> Option<Option<String>> {
    let conn = crate::db::open_for_query(root).ok()?;
    let built_at = meta_get(&conn, meta_keys::BUILT_AT);
    drop(conn);
    Some(built_at)
}

pub(crate) fn registry_stamp(reg: &super::registry::Registry) -> String {
    reg.languages
        .values()
        .map(|l| l.model_stamp.as_str())
        .collect::<Vec<_>>()
        .join(";")
}

/// Open `index.db`, read `BUILT_AT` and candidate symbol rows, and drop `conn`
/// immediately before any `embed_batch` work runs.
pub(crate) fn load_snapshot_and_candidates(root: &Path) -> Option<CandidateSnapshot> {
    let conn = crate::db::open_for_query(root).ok()?;
    let built_at = meta_get(&conn, meta_keys::BUILT_AT);
    let rows = load_candidate_rows(&conn);
    drop(conn);
    Some(CandidateSnapshot { built_at, rows })
}

/// Foreground entry point for `eg reuse --deep` (bounded to 64 symbols).
pub(super) fn populate_missing_embeddings(ctx: &QueryCtx<'_>, sess: &mut JudgeSession) {
    let built_at = meta_get(ctx.conn, meta_keys::BUILT_AT);
    // Collect lightweight row metadata and drop the SQLite statement before
    // streaming batches so `ctx.conn` holds no SHARED lock during writes.
    let mut db_rows = load_candidate_rows(ctx.conn);
    let total = db_rows.len();
    if total > MAX_CLI_LAZY_EMBED {
        db_rows.truncate(MAX_CLI_LAZY_EMBED);
        eprintln!(
            "[eg] embedded up to {MAX_CLI_LAZY_EMBED}/{total} symbols; run `eg build --embed` for full repo vector coverage"
        );
    }
    let _ = run_embed_batches(ctx.root, built_at.as_deref(), db_rows, sess, None, None);
}

pub(crate) struct EmbedPassResult {
    pub(crate) status: LazyEmbedStatus,
    pub(crate) built_at: Option<Option<String>>,
    pub(crate) reg_stamp: String,
    pub(crate) done: usize,
    pub(crate) total: usize,
    pub(crate) lang: Option<String>,
    pub(crate) last_error: Option<String>,
}

/// Background worker entry point: opens and closes `index.db` before embedding.
pub(crate) fn populate_missing_embeddings_from_root(
    root: &Path,
    sess: &mut JudgeSession,
    stop: Option<&AtomicBool>,
    pause: Option<&AtomicBool>,
) -> EmbedPassResult {
    let reg_stamp = registry_stamp(sess.registry());
    if should_yield(stop, pause) {
        return EmbedPassResult {
            status: LazyEmbedStatus::StoppedOrPaused,
            built_at: None,
            reg_stamp,
            done: 0,
            total: 0,
            lang: None,
            last_error: None,
        };
    }
    let Some(snap) = load_snapshot_and_candidates(root) else {
        return EmbedPassResult {
            status: LazyEmbedStatus::Completed,
            built_at: None,
            reg_stamp,
            done: 0,
            total: 0,
            lang: None,
            last_error: None,
        };
    };
    let total = snap.rows.len();
    let (status, done, last_lang, last_error) =
        run_embed_batches(root, snap.built_at.as_deref(), snap.rows, sess, stop, pause);
    EmbedPassResult {
        status,
        built_at: Some(snap.built_at),
        reg_stamp,
        done,
        total,
        lang: last_lang,
        last_error,
    }
}

fn run_embed_batches(
    root: &Path,
    built_at: Option<&str>,
    db_rows: Vec<DbSymbolRow>,
    sess: &mut JudgeSession,
    stop: Option<&AtomicBool>,
    pause: Option<&AtomicBool>,
) -> (LazyEmbedStatus, usize, Option<String>, Option<String>) {
    let Ok(canon_root) = std::fs::canonicalize(root) else {
        return (LazyEmbedStatus::Completed, 0, None, None);
    };
    let mut current_file: Option<(String, Option<Vec<String>>)> = None;
    let mut buffers: BTreeMap<String, Vec<PendingEmbed>> = BTreeMap::new();
    let mut done = 0usize;
    let mut last_lang: Option<String> = None;
    let mut consecutive_failures = 0usize;
    let mut had_failure = false;
    for row in db_rows {
        if should_yield(stop, pause) {
            return (LazyEmbedStatus::StoppedOrPaused, done, last_lang, None);
        }
        let Some(item) = prepare_pending(root, &canon_root, sess, &mut current_file, row) else {
            continue;
        };
        let lang = item.lang.clone();
        last_lang = Some(lang.clone());
        let buf = buffers.entry(lang.clone()).or_default();
        buf.push(item);
        if buf.len() >= EMBED_BATCH_SIZE {
            let batch = std::mem::take(buf);
            let batch_len = batch.len();
            let status = flush_batch(root, built_at, sess, &lang, &batch, stop, pause);
            match status {
                LazyEmbedStatus::Completed => {
                    done += batch_len;
                    consecutive_failures = 0;
                }
                LazyEmbedStatus::JudgeFailed => {
                    had_failure = true;
                    consecutive_failures += 1;
                    if consecutive_failures >= 2 {
                        return (
                            LazyEmbedStatus::JudgeFailed,
                            done,
                            last_lang,
                            Some("consecutive embed_batch transport failures".to_string()),
                        );
                    }
                }
                other => return (other, done, last_lang, None),
            }
        }
    }

    flush_remaining_batches(
        root,
        built_at,
        sess,
        buffers,
        stop,
        pause,
        done,
        last_lang,
        consecutive_failures,
        had_failure,
    )
}

#[allow(clippy::too_many_arguments)]
fn flush_remaining_batches(
    root: &Path,
    built_at: Option<&str>,
    sess: &mut JudgeSession,
    buffers: BTreeMap<String, Vec<PendingEmbed>>,
    stop: Option<&AtomicBool>,
    pause: Option<&AtomicBool>,
    mut done: usize,
    mut last_lang: Option<String>,
    mut consecutive_failures: usize,
    mut had_failure: bool,
) -> (LazyEmbedStatus, usize, Option<String>, Option<String>) {
    for (lang, batch) in buffers {
        if batch.is_empty() {
            continue;
        }
        if should_yield(stop, pause) {
            return (LazyEmbedStatus::StoppedOrPaused, done, last_lang, None);
        }
        last_lang = Some(lang.clone());
        let batch_len = batch.len();
        let status = flush_batch(root, built_at, sess, &lang, &batch, stop, pause);
        match status {
            LazyEmbedStatus::Completed => {
                done += batch_len;
                consecutive_failures = 0;
            }
            LazyEmbedStatus::JudgeFailed => {
                had_failure = true;
                consecutive_failures += 1;
                if consecutive_failures >= 2 {
                    return (
                        LazyEmbedStatus::JudgeFailed,
                        done,
                        last_lang,
                        Some("consecutive embed_batch transport failures".to_string()),
                    );
                }
            }
            other => return (other, done, last_lang, None),
        }
    }
    if had_failure {
        (
            LazyEmbedStatus::JudgeFailed,
            done,
            last_lang,
            Some("embed_batch transport failure".to_string()),
        )
    } else {
        (LazyEmbedStatus::Completed, done, last_lang, None)
    }
}

fn load_candidate_rows(conn: &rusqlite::Connection) -> Vec<DbSymbolRow> {
    let min_lines = crate::query::reuse::judge::MIN_EMBED_LINES as i64;
    let Ok(mut stmt) = conn.prepare(
        "SELECT s.id, s.file_path, s.line_start, s.line_end, s.ast_flags,
                s.qualname, s.signature, se.lang, se.model_stamp, se.body_hash
         FROM symbols s
         LEFT JOIN symbol_embeddings se ON se.symbol_id = s.id
         WHERE s.is_test = 0 AND s.kind IN ('function', 'method')
           AND (s.line_end - s.line_start + 1) >= ?1
         ORDER BY se.lang, s.file_path, s.line_start, s.id",
    ) else {
        return Vec::new();
    };
    let Ok(rows) = stmt.query_map([min_lines], map_db_row) else {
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
        qualname: r.get(5)?,
        signature: r.get(6)?,
        se_lang: r.get(7)?,
        se_stamp: r.get(8)?,
        se_hash: r.get(9)?,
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
    if up_to_date {
        return None;
    }
    let card = if row.signature.is_empty() {
        format!("{}\n{}", row.qualname, body)
    } else {
        format!("{} {}\n{}", row.qualname, row.signature, body)
    };
    Some(PendingEmbed {
        symbol_id: row.id,
        file_path: row.file_path,
        line_start: row.line_start,
        line_end: row.line_end,
        lang: spec.name.clone(),
        model_stamp: spec.model_stamp.clone(),
        body,
        card,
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
    stop: Option<&AtomicBool>,
    pause: Option<&AtomicBool>,
) -> LazyEmbedStatus {
    if batch.is_empty() {
        return LazyEmbedStatus::Completed;
    }
    let body_refs: Vec<&str> = batch.iter().map(|p| p.body.as_str()).collect();
    let card_refs: Vec<&str> = batch.iter().map(|p| p.card.as_str()).collect();
    let mut rows = Vec::with_capacity(batch.len());
    if let Some(vecs) = sess.embed_batch(lang, &body_refs) {
        let card_vecs = sess.embed_batch_with_task(lang, EmbedTaskKind::Code, &card_refs);
        for (idx, (item, vec)) in batch.iter().zip(vecs).enumerate() {
            let card_vec = card_vecs
                .as_ref()
                .and_then(|all| all.get(idx))
                .map(Vec::as_slice);
            rows.push(build_verified_row(item, &vec, card_vec));
        }
    } else {
        for item in batch {
            if should_yield(stop, pause) {
                return LazyEmbedStatus::StoppedOrPaused;
            }
            if let Some(vec) = sess.embed(lang, &item.body) {
                let card_vec = sess.embed_with_task(lang, EmbedTaskKind::Code, &item.card);
                rows.push(build_verified_row(item, &vec, card_vec.as_deref()));
            }
        }
    }
    let all_embedded = rows.len() == batch.len();
    if rows.is_empty() {
        return if batch.is_empty() {
            LazyEmbedStatus::Completed
        } else {
            LazyEmbedStatus::JudgeFailed
        };
    }
    match upsert_symbol_embeddings(root, built_at, &rows) {
        Ok(UpsertEmbeddingsOutcome::Written(written)) => {
            // A pass may embed every body yet persist fewer rows when a symbol
            // moved between the snapshot and the write; caching that pass would
            // strand the missing symbol forever, so treat it as a failed pass.
            if all_embedded && written == batch.len() {
                LazyEmbedStatus::Completed
            } else {
                LazyEmbedStatus::JudgeFailed
            }
        }
        Ok(UpsertEmbeddingsOutcome::LockBusy) => LazyEmbedStatus::LockBusy,
        Ok(UpsertEmbeddingsOutcome::StaleSnapshot) | Err(_) => LazyEmbedStatus::StaleSnapshot,
    }
}

fn build_verified_row(
    item: &PendingEmbed,
    vec: &[f32],
    card_vec: Option<&[f32]>,
) -> VerifiedEmbeddingRow {
    let search_vec = card_vec
        .and_then(|v| engram_judge_core::f16::truncate_and_renorm(v, SEARCH_VEC_DIM.min(v.len())))
        .map(|v| encode_f16_le(&v))
        .unwrap_or_default();
    VerifiedEmbeddingRow {
        row: SymbolEmbeddingRow {
            symbol_id: item.symbol_id,
            lang: item.lang.clone(),
            model_stamp: item.model_stamp.clone(),
            body_hash: item.body_hash,
            dim: vec.len() as i64,
            vec: encode_f16_le(vec),
            search_vec,
        },
        file_path: item.file_path.clone(),
        line_start: item.line_start,
        line_end: item.line_end,
    }
}
