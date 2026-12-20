//! Hybrid semantic + FTS5 RRF ranking for `eg search`.

#[cfg(feature = "judge")]
use std::collections::{BTreeMap, HashMap};

#[cfg(feature = "judge")]
use super::search::{search_page_columns, search_pointer};
use super::search::{sort_fts_refs, FtsCandidate};
use super::*;

/// Ranked hybrid candidate before final pointer projection.
#[cfg(feature = "judge")]
struct HybridEntry {
    pointer: Pointer,
    rrf: f64,
    qualname: String,
    file_path: String,
    line_start: i64,
}

/// Fuse FTS5 BM25 candidates with dense `search_vec` cosine ranking via RRF.
pub(super) fn hybrid_rrf_pointers(
    conn: &Connection,
    terms: &str,
    fts_candidates: &[FtsCandidate],
    limit: usize,
    judge: &mut Option<crate::query::reuse::judge::JudgeSession>,
) -> Result<Vec<Pointer>> {
    #[cfg(not(feature = "judge"))]
    {
        let _ = (conn, terms, judge);
        Ok(lexical_only(fts_candidates, limit))
    }
    #[cfg(feature = "judge")]
    {
        hybrid_rrf_judge(conn, terms, fts_candidates, limit, judge)
    }
}

fn lexical_only(fts_candidates: &[FtsCandidate], limit: usize) -> Vec<Pointer> {
    let mut ranked: Vec<&FtsCandidate> = fts_candidates.iter().collect();
    sort_fts_refs(&mut ranked);
    ranked
        .into_iter()
        .take(limit)
        .map(|c| c.pointer.clone())
        .collect()
}

#[cfg(feature = "judge")]
fn hybrid_rrf_judge(
    conn: &Connection,
    terms: &str,
    fts_candidates: &[FtsCandidate],
    limit: usize,
    judge: &mut Option<crate::query::reuse::judge::JudgeSession>,
) -> Result<Vec<Pointer>> {
    let sem_ranked = score_semantic_candidates(conn, terms, limit, judge)?;
    if sem_ranked.is_empty() {
        return Ok(lexical_only(fts_candidates, limit));
    }

    let mut lex_sorted: Vec<&FtsCandidate> = fts_candidates.iter().collect();
    sort_fts_refs(&mut lex_sorted);
    let lex_rank: HashMap<i64, usize> = lex_sorted
        .iter()
        .enumerate()
        .map(|(i, c)| (c.symbol_id, i + 1))
        .collect();
    let fts_by_id: HashMap<i64, &FtsCandidate> =
        fts_candidates.iter().map(|c| (c.symbol_id, c)).collect();

    let sem_rank: HashMap<i64, usize> = sem_ranked
        .iter()
        .enumerate()
        .map(|(i, (id, _))| (*id, i + 1))
        .collect();

    let missing_ids: Vec<i64> = sem_ranked
        .iter()
        .map(|(id, _)| *id)
        .filter(|id| !fts_by_id.contains_key(id))
        .collect();
    let fetched = fetch_symbol_rows(conn, &missing_ids)?;

    let mut all_ids: Vec<i64> = lex_rank
        .keys()
        .copied()
        .chain(sem_rank.keys().copied())
        .collect();
    all_ids.sort_unstable();
    all_ids.dedup();

    let mut entries: Vec<HybridEntry> = Vec::with_capacity(all_ids.len());
    for id in all_ids {
        let lex_term = lex_rank.get(&id).map_or(0.0, |&r| 1.0 / (60.0 + r as f64));
        let sem_term = sem_rank.get(&id).map_or(0.0, |&r| 1.0 / (60.0 + r as f64));
        if let Some(c) = fts_by_id.get(&id) {
            let prior = 5e-6 * (1.0 + c.callers as f64 + c.pagerank.max(0.0)).ln();
            entries.push(HybridEntry {
                pointer: c.pointer.clone(),
                rrf: lex_term + sem_term + prior,
                qualname: c.qualname.clone(),
                file_path: c.file_path.clone(),
                line_start: c.line_start,
            });
        } else if let Some(row) = fetched.get(&id) {
            let prior = 5e-6 * (1.0 + row.callers as f64 + row.pagerank.max(0.0)).ln();
            entries.push(HybridEntry {
                pointer: row.pointer.clone(),
                rrf: lex_term + sem_term + prior,
                qualname: row.qualname.clone(),
                file_path: row.file_path.clone(),
                line_start: row.line_start,
            });
        }
    }

    entries.sort_by(|a, b| {
        b.rrf
            .partial_cmp(&a.rrf)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| a.qualname.cmp(&b.qualname))
            .then_with(|| a.file_path.cmp(&b.file_path))
            .then_with(|| a.line_start.cmp(&b.line_start))
    });
    entries.truncate(limit);
    Ok(entries.into_iter().map(|e| e.pointer).collect())
}

#[cfg(feature = "judge")]
fn score_semantic_candidates(
    conn: &Connection,
    terms: &str,
    limit: usize,
    judge: &mut Option<crate::query::reuse::judge::JudgeSession>,
) -> Result<Vec<(i64, f32)>> {
    use crate::query::reuse::judge::client::EmbedTaskKind;
    use crate::query::reuse::judge::ensure_session;
    use crate::query::reuse::judge::f16::dot_f32_f16_le;

    let mut stmt = conn.prepare(
        "SELECT se.symbol_id, se.lang, se.model_stamp, se.search_vec
         FROM symbol_embeddings se
         JOIN symbols s ON s.id = se.symbol_id
         WHERE length(se.search_vec) > 0
         ORDER BY s.qualname, s.file_path, s.line_start",
    )?;
    let mut by_lang: BTreeMap<String, Vec<(i64, String, Vec<u8>)>> = BTreeMap::new();
    let rows = stmt.query_map([], |r| {
        Ok((
            r.get::<_, i64>(0)?,
            r.get::<_, String>(1)?,
            r.get::<_, String>(2)?,
            r.get::<_, Vec<u8>>(3)?,
        ))
    })?;
    for row in rows {
        let (id, lang, stamp, blob) = row?;
        by_lang.entry(lang).or_default().push((id, stamp, blob));
    }
    if by_lang.is_empty() {
        return Ok(Vec::new());
    }
    let Ok(sess) = ensure_session(judge) else {
        return Ok(Vec::new());
    };
    let default_lang = sess.registry().core().default_language().to_string();
    let mut scored: Vec<(i64, f32)> = Vec::new();
    for (lang, items) in by_lang {
        let embed_lang = if sess.registry().languages.contains_key(&lang) {
            lang.as_str()
        } else {
            default_lang.as_str()
        };
        let Some(expected_stamp) = sess
            .registry()
            .languages
            .get(embed_lang)
            .map(|l| l.model_stamp.as_str())
        else {
            continue;
        };
        let matching: Vec<(i64, Vec<u8>)> = items
            .into_iter()
            .filter(|(_, stamp, _)| stamp == expected_stamp)
            .map(|(id, _, blob)| (id, blob))
            .collect();
        if matching.is_empty() {
            continue;
        }
        let Some(q_vec) = sess.embed_with_task(embed_lang, EmbedTaskKind::Query, terms) else {
            continue;
        };
        let Some(q128) = engram_judge_core::f16::truncate_and_renorm(&q_vec, 128.min(q_vec.len()))
        else {
            continue;
        };
        for (id, blob) in matching {
            let cos = dot_f32_f16_le(&q128, &blob);
            if cos.is_finite() {
                scored.push((id, cos));
            }
        }
    }
    scored.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
    let fetch_limit = (limit * 2).clamp(50, crate::query::MAX_LIMIT);
    scored.truncate(fetch_limit);
    Ok(scored)
}

#[cfg(feature = "judge")]
struct FetchedSymbol {
    pointer: Pointer,
    qualname: String,
    file_path: String,
    line_start: i64,
    callers: i64,
    pagerank: f64,
}

#[cfg(feature = "judge")]
fn fetch_symbol_rows(conn: &Connection, ids: &[i64]) -> Result<HashMap<i64, FetchedSymbol>> {
    let mut out = HashMap::with_capacity(ids.len());
    if ids.is_empty() {
        return Ok(out);
    }
    crate::db::for_each_chunk(conn, ids, |conn, placeholders, chunk| {
        let sql = format!(
            "SELECT s.id, {}, s.pagerank FROM symbols s WHERE s.id IN ({placeholders})",
            search_page_columns()
        );
        let mut stmt = conn.prepare(&sql)?;
        let rows = stmt.query_map(rusqlite::params_from_iter(id_params(chunk).iter()), |r| {
            let id: i64 = r.get(0)?;
            let file_path: String = r.get(1)?;
            let line_start: i64 = r.get(2)?;
            let line_end: i64 = r.get(3)?;
            let kind: String = r.get(4)?;
            let qualname: String = r.get(5)?;
            let signature: String = r.get(6)?;
            let callers: i64 = r.get(7)?;
            let pagerank: f64 = r.get(8)?;
            let pointer = search_pointer(
                &file_path, line_start, line_end, &kind, &qualname, &signature, callers,
            );
            Ok((
                id,
                FetchedSymbol {
                    pointer,
                    qualname,
                    file_path,
                    line_start,
                    callers,
                    pagerank,
                },
            ))
        })?;
        for row in rows {
            let (id, entry) = row?;
            out.insert(id, entry);
        }
        Ok(())
    })?;
    Ok(out)
}
