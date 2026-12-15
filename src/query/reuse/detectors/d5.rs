//! D5 Semantic Clone Detector: `f16` cosine prefilter over `symbol_embeddings`
//! followed by authoritative `eg-judge serve` `similarity` verification.

use std::collections::{HashMap, HashSet};
use std::path::Path;

use rusqlite::Connection;

use super::super::guards::{beats_canonical, spans_overlap, CanonicalKey};
use super::super::judge::f16::{decode_f16_le, dot_f32_f16_le};
use super::super::judge::registry::language_name;
use super::super::judge::verdict::{parse_verdict, VerdictDecision};
use super::super::judge::{is_embeddable_span, judge_pair_cached, slice_safe_body, JudgeSession};
use super::super::target::{path_matches, ResolvedScope};
use super::super::*;

const MAX_D5_TARGETS: usize = 40;
const TOP_K_VERIFY: usize = 6;
/// `f16` storage quantises the cosine by ~1e-3 and `embed_cache` / batching can
/// shift borderline scores slightly, so the prefilter admits candidates within
/// `0.02` of the threshold; `eg-judge` makes the authoritative call.
const PREFILTER_MARGIN: f32 = 0.02;

pub(crate) struct D5Stats {
    pub(crate) candidates: Vec<ReuseCandidate>,
    pub(crate) verified: usize,
    pub(crate) failed: usize,
}

struct EmbeddedSymbol {
    id: i64,
    qualname: String,
    file_id: i64,
    file_path: String,
    line_start: i64,
    line_end: i64,
    inbound_callers: i64,
    lang: String,
    model_stamp: String,
    body_hash: i64,
    vec: Vec<u8>,
}

struct TargetSymbol {
    id: i64,
    qualname: String,
    file_id: i64,
    file_path: String,
    line_start: i64,
    line_end: i64,
    inbound_callers: i64,
    lang_family: LangFamily,
    lang_name: String,
    model_stamp: String,
    threshold: f32,
}

pub(crate) fn detect(
    ctx: &QueryCtx<'_>,
    scope: &ResolvedScope,
    pool: &[ReuseCandidate],
    sess: &mut JudgeSession,
    cache: &HashMap<String, String>,
    newly_cached: &mut Vec<(String, String)>,
) -> D5Stats {
    let mut stats = D5Stats {
        candidates: Vec::new(),
        verified: 0,
        failed: 0,
    };
    let caller_counts = load_caller_counts(ctx.conn);
    let surviving_targets: HashSet<(&str, &str)> = pool
        .iter()
        .map(|c| (c.symbol.as_str(), c.file.as_str()))
        .collect();
    let targets = load_targets(ctx.conn, scope, sess, &surviving_targets, &caller_counts);
    if targets.is_empty() {
        return stats;
    }
    let Ok(embedded) = load_embedded(ctx.conn, &targets, &caller_counts) else {
        return stats;
    };
    if embedded.is_empty() {
        return stats;
    }
    let emb_by_id: HashMap<i64, &EmbeddedSymbol> = embedded.iter().map(|e| (e.id, e)).collect();
    let call_edges = load_target_call_pairs(ctx.conn, &targets);
    let Ok(canon_root) = std::fs::canonicalize(ctx.root) else {
        return stats;
    };
    let mut file_cache: HashMap<String, Option<Vec<String>>> = HashMap::new();

    for target in &targets {
        let Some((target_body, target_vec)) = resolve_target_vec(
            ctx.root,
            &canon_root,
            &mut file_cache,
            target,
            &emb_by_id,
            sess,
        ) else {
            continue;
        };
        let top = prefilter_top_k(
            target,
            &target_vec,
            &embedded,
            &call_edges,
            scope.is_scoped(),
        );
        let Some((sim, cand, v_count, f_count)) = verify_top_k(
            ctx.root,
            &canon_root,
            &mut file_cache,
            target,
            &target_body,
            &top,
            sess,
            cache,
            newly_cached,
        ) else {
            continue;
        };
        stats.verified += v_count;
        stats.failed += f_count;
        if let Some(cand) = cand {
            stats.candidates.push(build_d5_candidate(target, cand, sim));
        }
    }
    stats
}

fn resolve_target_vec(
    root: &Path,
    canon_root: &Path,
    file_cache: &mut HashMap<String, Option<Vec<String>>>,
    target: &TargetSymbol,
    emb_by_id: &HashMap<i64, &EmbeddedSymbol>,
    sess: &mut JudgeSession,
) -> Option<(String, Vec<f32>)> {
    let body = slice_safe_body(
        root,
        canon_root,
        file_cache,
        &target.file_path,
        target.line_start,
        target.line_end,
    )?;
    let body_hash = crate::hash::fnv1a64(body.as_bytes()) as i64;
    if let Some(e) = emb_by_id.get(&target.id) {
        if e.lang == target.lang_name
            && e.model_stamp == target.model_stamp
            && e.body_hash == body_hash
        {
            let decoded = decode_f16_le(&e.vec);
            if !decoded.is_empty() {
                return Some((body, decoded));
            }
        }
    }
    let vec = sess.embed(&target.lang_name, &body)?;
    Some((body, vec))
}

fn prefilter_top_k<'a>(
    target: &TargetSymbol,
    target_vec: &[f32],
    embedded: &'a [EmbeddedSymbol],
    call_edges: &HashSet<(i64, i64)>,
    scoped: bool,
) -> Vec<(f32, &'a EmbeddedSymbol)> {
    let target_key = CanonicalKey {
        callers: target.inbound_callers,
        file: &target.file_path,
        line: target.line_start,
        qualname: &target.qualname,
    };
    let mut top = Vec::new();
    for cand in embedded {
        if cand.id == target.id
            || cand.lang != target.lang_name
            || cand.model_stamp != target.model_stamp
        {
            continue;
        }
        if cand.file_id == target.file_id
            && spans_overlap(
                cand.line_start,
                cand.line_end,
                target.line_start,
                target.line_end,
            )
        {
            continue;
        }
        if call_edges.contains(&(target.id, cand.id)) || call_edges.contains(&(cand.id, target.id))
        {
            continue;
        }
        let cand_key = CanonicalKey {
            callers: cand.inbound_callers,
            file: &cand.file_path,
            line: cand.line_start,
            qualname: &cand.qualname,
        };
        if !scoped && !beats_canonical(cand_key, target_key) {
            continue;
        }
        let cos = dot_f32_f16_le(target_vec, &cand.vec);
        if cos >= target.threshold - PREFILTER_MARGIN {
            top.push((cos, cand));
        }
    }
    top.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap_or(std::cmp::Ordering::Equal));
    top.truncate(TOP_K_VERIFY);
    top
}

#[allow(clippy::too_many_arguments)]
fn verify_top_k<'a>(
    root: &Path,
    canon_root: &Path,
    file_cache: &mut HashMap<String, Option<Vec<String>>>,
    target: &TargetSymbol,
    target_body: &str,
    top: &[(f32, &'a EmbeddedSymbol)],
    sess: &mut JudgeSession,
    cache: &HashMap<String, String>,
    newly_cached: &mut Vec<(String, String)>,
) -> Option<(f32, Option<&'a EmbeddedSymbol>, usize, usize)> {
    let mut verified = 0usize;
    let mut failed = 0usize;
    let mut best: Option<(f32, &'a EmbeddedSymbol)> = None;
    for &(_, cand) in top {
        let Some(cand_body) = slice_safe_body(
            root,
            canon_root,
            file_cache,
            &cand.file_path,
            cand.line_start,
            cand.line_end,
        ) else {
            continue;
        };
        let (raw, is_err) = judge_pair_cached(
            sess,
            cache,
            newly_cached,
            &target.lang_name,
            target_body,
            &cand_body,
        );
        verified += 1;
        if is_err {
            failed += 1;
            continue;
        }
        let Some(parsed) = raw.as_deref().and_then(parse_verdict) else {
            failed += 1;
            continue;
        };
        if parsed.decision == VerdictDecision::Duplicate
            && best.is_none_or(|(b_sim, _)| parsed.similarity > b_sim)
        {
            best = Some((parsed.similarity, cand));
        }
    }
    Some((
        best.map_or(0.0, |(s, _)| s),
        best.map(|(_, c)| c),
        verified,
        failed,
    ))
}

fn build_d5_candidate(target: &TargetSymbol, cand: &EmbeddedSymbol, sim: f32) -> ReuseCandidate {
    ReuseCandidate {
        detector: DetectorId::D5,
        symbol: target.qualname.clone(),
        file: target.file_path.clone(),
        line: target.line_start,
        line_end: target.line_end,
        canonical: cand.qualname.clone(),
        canonical_file: cand.file_path.clone(),
        canonical_line: cand.line_start,
        canonical_line_end: cand.line_end,
        canonical_callers: cand.inbound_callers,
        overlap_pct: None,
        shared_items: Vec::new(),
        raw_client: None,
        confidence: ReuseConfidence::Medium,
        reasons: Vec::new(),
        lang: target.lang_family,
        judge_similarity: Some(sim),
    }
}

fn load_caller_counts(conn: &Connection) -> HashMap<i64, i64> {
    let Ok(mut stmt) = conn.prepare(
        "SELECT dst_id, COUNT(DISTINCT src_id)
         FROM edges WHERE dst_id IS NOT NULL GROUP BY dst_id",
    ) else {
        return HashMap::new();
    };
    let Ok(rows) = stmt.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?))) else {
        return HashMap::new();
    };
    rows.flatten().collect()
}

fn load_embedded(
    conn: &Connection,
    targets: &[TargetSymbol],
    caller_counts: &HashMap<i64, i64>,
) -> Result<Vec<EmbeddedSymbol>> {
    let mut lang_stamps: Vec<(&str, &str)> = targets
        .iter()
        .map(|t| (t.lang_name.as_str(), t.model_stamp.as_str()))
        .collect();
    lang_stamps.sort_unstable();
    lang_stamps.dedup();
    let mut stmt = conn.prepare(
        "SELECT s.id, s.qualname, s.file_id, s.file_path, s.line_start, s.line_end,
                se.lang, se.model_stamp, se.body_hash, se.vec
         FROM symbol_embeddings se
         JOIN symbols s ON s.id = se.symbol_id
         WHERE s.is_test = 0 AND se.lang = ?1 AND se.model_stamp = ?2
           AND se.dim > 0 AND se.dim <= 4096 AND length(se.vec) = se.dim * 2",
    )?;
    let mut out = Vec::new();
    for (lang, stamp) in lang_stamps {
        let rows = stmt.query_map([lang, stamp], |r| {
            let id: i64 = r.get(0)?;
            Ok(EmbeddedSymbol {
                id,
                qualname: r.get(1)?,
                file_id: r.get(2)?,
                file_path: r.get(3)?,
                line_start: r.get(4)?,
                line_end: r.get(5)?,
                inbound_callers: caller_counts.get(&id).copied().unwrap_or(0),
                lang: r.get(6)?,
                model_stamp: r.get(7)?,
                body_hash: r.get(8)?,
                vec: r.get(9)?,
            })
        })?;
        for row in rows {
            out.push(row?);
        }
    }
    Ok(out)
}

fn load_target_call_pairs(conn: &Connection, targets: &[TargetSymbol]) -> HashSet<(i64, i64)> {
    let mut pairs = HashSet::new();
    let Ok(mut stmt) = conn.prepare(
        "SELECT src_id, dst_id FROM edges
         WHERE kind = 'calls' AND dst_id IS NOT NULL AND (src_id = ?1 OR dst_id = ?1)",
    ) else {
        return pairs;
    };
    for t in targets {
        if let Ok(rows) = stmt.query_map([t.id], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?)))
        {
            for pair in rows.flatten() {
                pairs.insert(pair);
            }
        }
    }
    pairs
}

fn load_targets(
    conn: &Connection,
    scope: &ResolvedScope,
    sess: &JudgeSession,
    surviving_targets: &HashSet<(&str, &str)>,
    caller_counts: &HashMap<i64, i64>,
) -> Vec<TargetSymbol> {
    let Ok(mut stmt) = conn.prepare(
        "SELECT s.id, s.name, s.qualname, s.file_id, s.file_path, s.line_start, s.line_end
         FROM symbols s
         WHERE s.is_test = 0 AND s.kind IN ('function', 'method')",
    ) else {
        return Vec::new();
    };
    let Ok(rows) = stmt.query_map([], |r| {
        Ok((
            r.get::<_, i64>(0)?,
            r.get::<_, String>(1)?,
            r.get::<_, String>(2)?,
            r.get::<_, i64>(3)?,
            r.get::<_, String>(4)?,
            r.get::<_, i64>(5)?,
            r.get::<_, i64>(6)?,
        ))
    }) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for row in rows.flatten() {
        let (id, name, qualname, file_id, file_path, line_start, line_end) = row;
        if !is_embeddable_span(line_start, line_end)
            || surviving_targets.contains(&(qualname.as_str(), file_path.as_str()))
        {
            continue;
        }
        if let Some(names) = scope.target_names() {
            if !names.contains(&qualname) && !names.contains(&name) {
                continue;
            }
        }
        if let Some(paths) = scope.path_filter() {
            if !path_matches(&file_path, paths) {
                continue;
            }
        }
        let lf = language_family(&file_path);
        let Some(lang_name) = language_name(lf) else {
            continue;
        };
        let Some(spec) = sess.registry().get(lf) else {
            continue;
        };
        out.push(TargetSymbol {
            id,
            qualname,
            file_id,
            file_path,
            line_start,
            line_end,
            inbound_callers: caller_counts.get(&id).copied().unwrap_or(0),
            lang_family: lf,
            lang_name: lang_name.to_string(),
            model_stamp: spec.model_stamp.clone(),
            threshold: spec.threshold,
        });
    }
    out.sort_by(|a, b| {
        a.qualname
            .cmp(&b.qualname)
            .then_with(|| a.file_path.cmp(&b.file_path))
            .then_with(|| a.line_start.cmp(&b.line_start))
    });
    out.truncate(MAX_D5_TARGETS);
    out
}
