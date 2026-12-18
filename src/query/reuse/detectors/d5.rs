//! D5 Semantic Clone Detector: `f16` cosine prefilter over `symbol_embeddings`
//! followed by authoritative `eg-judge serve` `similarity` verification.

use std::collections::{HashMap, HashSet};
use std::path::Path;

use super::super::guards::{beats_canonical, spans_overlap, CanonicalKey};
use super::super::judge::f16::{decode_f16_le, dot_f32_f16_le};
use super::super::judge::{slice_safe_body, JudgeSession};
use super::super::target::ResolvedScope;
use super::super::tokens::signatures_compatible;
use super::super::*;

#[path = "d5/load.rs"]
mod load;
#[path = "d5/sibling_veto.rs"]
mod sibling_veto;

use load::{
    load_caller_counts, load_direct_callers_map, load_embedded, load_target_call_pairs,
    load_targets,
};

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
    pub(crate) truncated: Option<(usize, usize)>,
}

struct EmbeddedSymbol {
    id: i64,
    qualname: String,
    file_id: i64,
    file_path: String,
    line_start: i64,
    line_end: i64,
    signature: String,
    inbound_callers: i64,
    pagerank_q: i64,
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
    signature: String,
    inbound_callers: i64,
    pagerank_q: i64,
    lang_family: LangFamily,
    lang_name: String,
    model_stamp: String,
    threshold: f32,
}

struct VerifyCtx<'a> {
    root: &'a Path,
    canon_root: &'a Path,
    file_cache: &'a mut HashMap<String, Option<Vec<String>>>,
    sess: &'a mut JudgeSession,
    direct_callers: &'a HashMap<i64, HashSet<i64>>,
}

pub(crate) fn detect(
    ctx: &QueryCtx<'_>,
    scope: &ResolvedScope,
    pool: &[ReuseCandidate],
    allowed: &HashSet<(String, String)>,
    sess: &mut JudgeSession,
    _cache: &HashMap<String, String>,
    _newly_cached: &mut Vec<(String, String)>,
) -> D5Stats {
    let mut stats = D5Stats {
        candidates: Vec::new(),
        verified: 0,
        failed: 0,
        truncated: None,
    };
    let caller_counts = load_caller_counts(ctx.conn);
    let surviving_targets: HashSet<(&str, &str)> = pool
        .iter()
        .map(|c| (c.symbol.as_str(), c.file.as_str()))
        .collect();
    let (targets, truncated) =
        load_targets(ctx.conn, scope, sess, &surviving_targets, &caller_counts);
    stats.truncated = truncated;
    if targets.is_empty() {
        return stats;
    }
    let Ok(embedded) = load_embedded(ctx.conn, &targets, &caller_counts) else {
        return stats;
    };
    if embedded.is_empty() {
        return stats;
    }
    let Ok(canon_root) = std::fs::canonicalize(ctx.root) else {
        return stats;
    };
    let call_edges = load_target_call_pairs(ctx.conn, &targets);
    let direct_callers = load_direct_callers_map(ctx.conn);
    let mut file_cache = HashMap::new();
    let mut vctx = VerifyCtx {
        root: ctx.root,
        canon_root: &canon_root,
        file_cache: &mut file_cache,
        sess,
        direct_callers: &direct_callers,
    };
    scan_targets(
        &targets,
        &embedded,
        &call_edges,
        allowed,
        scope.is_scoped(),
        &mut vctx,
        &mut stats,
    );
    stats
}

fn scan_targets(
    targets: &[TargetSymbol],
    embedded: &[EmbeddedSymbol],
    call_edges: &HashSet<(i64, i64)>,
    allowed: &HashSet<(String, String)>,
    scoped: bool,
    vctx: &mut VerifyCtx<'_>,
    stats: &mut D5Stats,
) {
    let emb_by_id: HashMap<i64, &EmbeddedSymbol> = embedded.iter().map(|e| (e.id, e)).collect();
    for target in targets {
        let Some((target_body, target_vec)) = resolve_target_vec(vctx, target, &emb_by_id) else {
            continue;
        };
        let top = prefilter_top_k(target, &target_vec, embedded, call_edges, scoped);
        let (sim, cand, v_count, f_count) = verify_top_k(vctx, target, &target_body, &top, allowed);
        stats.verified += v_count;
        stats.failed += f_count;
        if let Some(cand) = cand {
            stats.candidates.push(build_d5_candidate(target, cand, sim));
        }
    }
}

fn resolve_target_vec(
    vctx: &mut VerifyCtx<'_>,
    target: &TargetSymbol,
    emb_by_id: &HashMap<i64, &EmbeddedSymbol>,
) -> Option<(String, Vec<f32>)> {
    let body = slice_safe_body(
        vctx.root,
        vctx.canon_root,
        vctx.file_cache,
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
    let vec = vctx.sess.embed(&target.lang_name, &body)?;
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
        pagerank_q: target.pagerank_q,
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
            pagerank_q: cand.pagerank_q,
            file: &cand.file_path,
            line: cand.line_start,
            qualname: &cand.qualname,
        };
        if !scoped && !beats_canonical(cand_key, target_key) {
            continue;
        }
        if !signatures_compatible(&target.signature, &cand.signature) {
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

fn verify_top_k<'a>(
    vctx: &mut VerifyCtx<'_>,
    target: &TargetSymbol,
    target_body: &str,
    top: &[(f32, &'a EmbeddedSymbol)],
    allowed: &HashSet<(String, String)>,
) -> (f32, Option<&'a EmbeddedSymbol>, usize, usize) {
    let (mut verified, mut failed) = (0usize, 0usize);
    let mut best: Option<(f32, &'a EmbeddedSymbol)> = None;
    for &(raw_cos, cand) in top {
        let Some(cand_body) = slice_safe_body(
            vctx.root,
            vctx.canon_root,
            vctx.file_cache,
            &cand.file_path,
            cand.line_start,
            cand.line_end,
        ) else {
            continue;
        };
        if sibling_veto::veto_d5_pair(target, cand, target_body, &cand_body, vctx.direct_callers) {
            continue;
        }
        if crate::query::reuse::judge::veto::single_site_veto(
            target_body,
            &cand_body,
            &target.lang_name,
        ) {
            verified += 1;
            continue;
        }
        let local_sim =
            raw_cos * crate::query::reuse::judge::syntax::syntax_factor(target_body, &cand_body);
        if local_sim < target.threshold - 0.02 {
            verified += 1;
            continue;
        }
        if allowed.contains(&(target.qualname.clone(), cand.qualname.clone()))
            || allowed.contains(&(cand.qualname.clone(), target.qualname.clone()))
        {
            if local_sim >= target.threshold && best.is_none_or(|(b_sim, _)| local_sim > b_sim) {
                best = Some((local_sim, cand));
            }
            continue;
        }
        verified += 1;
        let Some((is_dup, sim)) =
            vctx.sess
                .score_precomputed(&target.lang_name, raw_cos, target_body, &cand_body)
        else {
            failed += 1;
            continue;
        };
        if is_dup && best.is_none_or(|(b_sim, _)| sim > b_sim) {
            best = Some((sim, cand));
        }
    }
    (
        best.map_or(0.0, |(s, _)| s),
        best.map(|(_, c)| c),
        verified,
        failed,
    )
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

#[cfg(test)]
#[path = "d5/tests.rs"]
mod tests;
