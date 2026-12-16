//! Hybrid dense + FTS5 RRF + 1-hop call-graph boost for `eg search`.
//!
//! Activates only when `symbol_embeddings` is populated and `eg-judge` is
//! available. Exact-identity matches always stay ahead of hybrid results.

use std::collections::{HashMap, HashSet};

use rusqlite::Connection;

use super::super::reuse::judge::ensure_session;
use super::super::reuse::judge::f16::dot_f32_f16_le;
use super::super::{db, Pointer};

const RRF_K: f64 = 60.0;
const GRAPH_BOOST: f64 = 0.005;
const MIN_DENSE_COSINE: f32 = 0.25;

fn clone_ptr(p: &Pointer) -> Pointer {
    Pointer {
        file: p.file.clone(),
        line: p.line,
        tag: p.tag,
        detail: p.detail.clone(),
        section: p.section,
    }
}

struct DenseHit {
    id: i64,
    cos: f32,
    pointer: Pointer,
}

type FusionKey = (String, i64, String);
type FusionEntry = (Pointer, f64, Option<i64>);

/// Fuse FTS5 pointers with dense cosine hits from `symbol_embeddings` via RRF
/// and a 1-hop call-graph boost. Returns `None` if embeddings are absent or
/// `eg-judge` is unavailable.
pub(super) fn hybrid_fuse(
    conn: &Connection,
    terms: &str,
    fts_ptrs: &[Pointer],
    limit: usize,
    judge_session: &mut Option<super::super::reuse::judge::JudgeSession>,
) -> Option<Vec<Pointer>> {
    let has_emb: bool = conn
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM symbol_embeddings LIMIT 1)",
            [],
            |r| r.get(0),
        )
        .unwrap_or(false);
    if !has_emb {
        return None;
    }
    let judge = ensure_session(judge_session).ok()?;

    let langs = installed_embed_langs(conn);
    if langs.is_empty() {
        return None;
    }
    let mut query_vecs: HashMap<String, Vec<f32>> = HashMap::new();
    for lang in langs {
        if let Some(vec) = judge.embed(&lang, terms) {
            query_vecs.insert(lang, vec);
        }
    }
    if query_vecs.is_empty() {
        return None;
    }

    let dense_hits = score_symbol_embeddings(conn, &query_vecs, (limit * 2).max(20))?;
    if dense_hits.is_empty() {
        return None;
    }

    let mut by_key: HashMap<FusionKey, FusionEntry> = HashMap::new();
    for (rank, ptr) in fts_ptrs.iter().enumerate() {
        let key = (ptr.file.clone(), ptr.line, ptr.detail.clone());
        let rrf = 1.0 / (RRF_K + (rank + 1) as f64);
        by_key.insert(key, (clone_ptr(ptr), rrf, None));
    }
    for (rank, hit) in dense_hits.iter().enumerate() {
        let key = (
            hit.pointer.file.clone(),
            hit.pointer.line,
            hit.pointer.detail.clone(),
        );
        let rrf = 1.0 / (RRF_K + (rank + 1) as f64);
        by_key
            .entry(key)
            .and_modify(|e| {
                e.1 += rrf;
                e.2 = Some(hit.id);
            })
            .or_insert_with(|| (clone_ptr(&hit.pointer), rrf, Some(hit.id)));
    }

    let seed_ids: Vec<i64> = dense_hits.iter().take(3).map(|h| h.id).collect();
    let neighbors = one_hop_neighbors(conn, &seed_ids);
    for (_, score, id_opt) in by_key.values_mut() {
        if let Some(id) = id_opt {
            if neighbors.contains(id) {
                *score += GRAPH_BOOST;
            }
        }
    }

    let mut ranked: Vec<(Pointer, f64)> = by_key
        .into_values()
        .map(|(ptr, score, _)| (ptr, score))
        .collect();
    ranked.sort_by(|a, b| {
        b.1.partial_cmp(&a.1)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| a.0.file.cmp(&b.0.file))
            .then_with(|| a.0.line.cmp(&b.0.line))
            .then_with(|| a.0.detail.cmp(&b.0.detail))
    });
    ranked.truncate(limit);
    Some(ranked.into_iter().map(|(p, _)| p).collect())
}

fn installed_embed_langs(conn: &Connection) -> Vec<String> {
    let Ok(mut stmt) = conn.prepare("SELECT DISTINCT lang FROM symbol_embeddings") else {
        return Vec::new();
    };
    let Ok(rows) = stmt.query_map([], |r| r.get::<_, String>(0)) else {
        return Vec::new();
    };
    rows.flatten().collect()
}

fn score_symbol_embeddings(
    conn: &Connection,
    query_vecs: &HashMap<String, Vec<f32>>,
    top_k: usize,
) -> Option<Vec<DenseHit>> {
    let sql = format!(
        "SELECT s.id, s.file_path, s.line_start, s.line_end, s.kind, s.qualname, s.signature,
                {} AS callers, se.lang, se.vec
         FROM symbol_embeddings se
         JOIN symbols s ON s.id = se.symbol_id",
        db::CALLER_COUNT_SQL
    );
    let mut stmt = conn.prepare(&sql).ok()?;
    let rows = stmt
        .query_map([], |r| {
            Ok((
                r.get::<_, i64>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, i64>(2)?,
                r.get::<_, i64>(3)?,
                r.get::<_, String>(4)?,
                r.get::<_, String>(5)?,
                r.get::<_, String>(6)?,
                r.get::<_, i64>(7)?,
                r.get::<_, String>(8)?,
                r.get::<_, Vec<u8>>(9)?,
            ))
        })
        .ok()?;
    let mut hits = Vec::new();
    for row in rows.flatten() {
        let (id, file, line, line_end, kind, qualname, signature, callers, lang, vec_bytes) = row;
        let Some(q_vec) = query_vecs.get(&lang) else {
            continue;
        };
        let cos = dot_f32_f16_le(q_vec, &vec_bytes);
        if cos < MIN_DENSE_COSINE {
            continue;
        }
        let lines = (line_end - line + 1).max(1);
        let detail = if signature.is_empty() {
            format!("{kind} {qualname} [{lines}L] [callers={callers}]")
        } else {
            format!("{kind} {qualname} {signature} [{lines}L] [callers={callers}]")
        };
        hits.push(DenseHit {
            id,
            cos,
            pointer: Pointer {
                file,
                line,
                tag: "",
                detail,
                section: "",
            },
        });
    }
    hits.sort_by(|a, b| {
        b.cos
            .partial_cmp(&a.cos)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| a.pointer.file.cmp(&b.pointer.file))
            .then_with(|| a.pointer.line.cmp(&b.pointer.line))
    });
    hits.truncate(top_k);
    Some(hits)
}

fn one_hop_neighbors(conn: &Connection, seeds: &[i64]) -> HashSet<i64> {
    let mut out = HashSet::new();
    for &seed in seeds {
        if let Ok(mut stmt) = conn.prepare(
            "SELECT dst_id FROM edges WHERE src_id = ?1 AND dst_id IS NOT NULL
             UNION
             SELECT src_id FROM edges WHERE dst_id = ?1",
        ) {
            if let Ok(rows) = stmt.query_map([seed], |r| r.get::<_, i64>(0)) {
                out.extend(rows.flatten());
            }
        }
    }
    out
}
