//! Detectors D1-D4: duplicate, bypass, and wrapper signals.

use super::ast_veto::VetoCache;
use super::corpus::SymbolData;
use super::guards::*;
use super::index::{normalize_client, CorpusIndex, PostingKind};
use super::*;
use std::cell::Cell;
use std::collections::HashMap;

mod d1;
pub(super) mod d5;
mod d_ast;
pub(super) use d1::find_best_d1;
pub(super) use d_ast::{find_best_d_ast, minhash_similarity};

fn make_candidate(
    detector: DetectorId,
    target: &SymbolData,
    candidate: &SymbolData,
    overlap_pct: Option<u64>,
    shared: &[String],
    raw_client: Option<String>,
    (confidence, mut reasons): (ReuseConfidence, Vec<ReasonCode>),
) -> ReuseCandidate {
    let mut shared_items: Vec<String> = shared.to_vec();
    shared_items.sort();
    reasons.sort_by_key(|r| r.as_str());
    ReuseCandidate {
        detector,
        symbol: target.qualname.clone(),
        file: target.file_path.clone(),
        line: target.line_start,
        line_end: target.line_end,
        canonical: candidate.qualname.clone(),
        canonical_file: candidate.file_path.clone(),
        canonical_line: candidate.line_start,
        canonical_line_end: candidate.line_end,
        canonical_callers: candidate.inbound_callers,
        overlap_pct,
        shared_items,
        raw_client,
        confidence,
        reasons,
        lang: target.lang_family,
        judge_similarity: None,
    }
}

/// Immutable corpus view: symbols, index, and distinct caller counts.
pub(super) struct Corpus<'a> {
    pub(super) root: &'a std::path::Path,
    pub(super) symbols: &'a HashMap<i64, SymbolData>,
    pub(super) index: &'a CorpusIndex,
    /// Distinct callers per resolved destination.
    pub(super) df_all_excl: &'a HashMap<i64, i64>,
    /// Explicit guard rejections seen while matching pairs. The scan reports
    /// this as `guarded_out`; it is not part of the candidate pool.
    pub(super) guarded_out: Cell<usize>,
    /// True when the caller named an explicit target. A scoped scan reports the
    /// named symbol against every duplicate it has, even when that duplicate is
    /// the more canonical side; a repo-wide scan still reports each pair once.
    pub(super) scoped: bool,
    /// Memoized file slices and normalized token sequences for `D_AST` vetoing.
    pub(super) veto_cache: VetoCache,
}

impl Corpus<'_> {
    pub(super) fn scoped(&self) -> bool {
        self.scoped
    }

    fn guard(&self) {
        self.guarded_out.set(self.guarded_out.get() + 1);
    }
}

pub(crate) const RAW_CLIENTS: &[&str] = &[
    "Connection::open",
    "Connection.open",
    "sqlite3.connect",
    "sqlite3_open",
    "requests.get",
    "requests.post",
    "httpx.get",
    "httpx.post",
    "axios",
    "axios.get",
    "axios.post",
    "fetch",
    "reqwest::Client",
    "reqwest.Client",
    "reqwest::get",
    "reqwest.get",
    "subprocess.run",
    "ureq::get",
    "ureq.get",
];

pub(crate) fn is_raw_client(callee: &str) -> bool {
    RAW_CLIENTS.contains(&callee)
}

/// One reuse detector: resolve a target against the corpus to a candidate.
pub(super) type Detector = fn(&SymbolData, &Corpus<'_>) -> Option<ReuseCandidate>;

/// Superset of candidates sharing the signal; the detector rechecks exactly.
fn candidate_symbols<'a>(
    corpus: &'a Corpus<'_>,
    target: &SymbolData,
    kind: PostingKind,
    min_shared: usize,
) -> Vec<&'a SymbolData> {
    corpus
        .index
        .candidates(target, kind, min_shared)
        .into_iter()
        .filter_map(|id| corpus.symbols.get(&id))
        .collect()
}

/// Closed detector set; `as_str` is the stable journal/dashboard spelling.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DetectorId {
    /// Callee Footprint Overlap.
    D1,
    /// Interface Token Overlap.
    D2,
    /// Raw Client Bypass.
    D3,
    /// Redundant Pass-Through Wrapper.
    D4,
    /// Semantic Clone (bi-encoder embedding + judge verification).
    D5,
    /// Structural AST Clone (MinHash + winnowed 6-statement body clones).
    DAst,
    /// Diff-only YAGNI: newly added 0-caller helper.
    YagniOrphan,
    /// Diff-only YAGNI: newly added trait/interface with <=1 implementation.
    YagniSingleImpl,
}

impl DetectorId {
    /// The stable wire spelling used in journal hints and dashboard JSON.
    pub fn as_str(self) -> &'static str {
        match self {
            DetectorId::D1 => "D1",
            DetectorId::D2 => "D2",
            DetectorId::D3 => "D3",
            DetectorId::D4 => "D4",
            DetectorId::D5 => "D5",
            DetectorId::DAst => "D_AST",
            DetectorId::YagniOrphan => "YAGNI-ORPHAN",
            DetectorId::YagniSingleImpl => "YAGNI-SINGLE-IMPL",
        }
    }
}

pub(super) const DETECTORS: &[Detector] = &[
    find_best_d1,
    find_best_d2,
    check_d3,
    check_d4,
    find_best_d_ast,
];

/// Shared pair eligibility for D1/D2/D_AST: drop self, same-file overlapping
/// spans (enclosing methods, nested fns), cross-language, and non-canonical
/// pairs, counting each rejection as a guard hit.
fn eligible_pair(target: &SymbolData, candidate: &SymbolData, corpus: &Corpus<'_>) -> bool {
    let same_file_overlap = candidate.file_id == target.file_id
        && spans_overlap(
            candidate.line_start,
            candidate.line_end,
            target.line_start,
            target.line_end,
        );
    if candidate.id == target.id
        || same_file_overlap
        || cross_language(target, candidate)
        || (!corpus.scoped() && !is_more_canonical(candidate, target))
    {
        corpus.guard();
        return false;
    }
    true
}

/// Confidence ranks before raw overlap: a Low-confidence candidate with a
/// bigger percentage must not displace a High-confidence one. `best` is the
/// current `(pct, symbol, confidence)`.
fn beats_best_match(
    best: Option<(u64, &SymbolData, ReuseConfidence)>,
    pct: u64,
    candidate: &SymbolData,
    confidence: ReuseConfidence,
) -> bool {
    let Some((best_pct, best_sym, best_conf)) = best else {
        return true;
    };
    confidence.rank() > best_conf.rank()
        || (confidence.rank() == best_conf.rank()
            && (pct > best_pct || (pct == best_pct && is_more_canonical(candidate, best_sym))))
}

type OverlapSignal<S> = Option<(u64, S, ReuseConfidence, Vec<ReasonCode>)>;

/// Shared D1/D2 scan frame: drop self/overlap/non-canonical candidates and
/// keep the best signal with a deterministic canonical tie-break.
fn best_by_overlap<S>(
    detector: DetectorId,
    target: &SymbolData,
    corpus: &Corpus<'_>,
    kind: PostingKind,
    min_shared: usize,
    mut signal: impl FnMut(&SymbolData) -> OverlapSignal<S>,
    materialize: impl FnOnce(S) -> Vec<String>,
) -> Option<ReuseCandidate> {
    type BestMatch<'a, S> = (u64, &'a SymbolData, S, ReuseConfidence, Vec<ReasonCode>);
    let candidates = candidate_symbols(corpus, target, kind, min_shared);
    let mut best: Option<BestMatch<'_, S>> = None;
    for candidate in candidates {
        if !eligible_pair(target, candidate, corpus) {
            continue;
        }
        let Some((pct, shared, confidence, reasons)) = signal(candidate) else {
            continue;
        };
        let current = best.as_ref().map(|b| (b.0, b.1, b.3));
        if beats_best_match(current, pct, candidate, confidence) {
            best = Some((pct, candidate, shared, confidence, reasons));
        }
    }
    best.map(|(pct, candidate, shared, confidence, reasons)| {
        let shared_names = materialize(shared);
        make_candidate(
            detector,
            target,
            candidate,
            Some(pct),
            &shared_names,
            None,
            (confidence, reasons),
        )
    })
}

fn d2_accept(
    target: &SymbolData,
    candidate: &SymbolData,
    corpus: &Corpus<'_>,
) -> Option<(u64, Vec<String>, ReuseConfidence, Vec<ReasonCode>)> {
    if candidate.name_tokens.len() < 2 || target.name_tokens.is_empty() {
        return None;
    }
    // GUARD-COMP: resolved caller/callee edges reject. A bare-name-only
    // overlap is still a composition hint, so keep it at Low.
    if target.callee_ids.contains(&candidate.id) || candidate.callee_ids.contains(&target.id) {
        corpus.guard();
        return None;
    }
    let unresolved_composition = target.unresolved_callees.contains(&candidate.name)
        || candidate.unresolved_callees.contains(&target.name);
    let shared: Vec<String> = target
        .name_tokens
        .intersection(&candidate.name_tokens)
        .cloned()
        .collect();
    let union_len = target.name_tokens.union(&candidate.name_tokens).count();
    if shared.len() < 2 {
        return None;
    }
    let strict_subset = target.name_tokens.len() != candidate.name_tokens.len()
        && (target.name_tokens.is_subset(&candidate.name_tokens)
            || candidate.name_tokens.is_subset(&target.name_tokens));
    let shared_callees = target
        .resolved_callees
        .intersection(&candidate.resolved_callees)
        .count();
    if strict_subset && shared_callees == 0 {
        corpus.guard();
        return None;
    }
    // Numbered siblings in one file (`find_best_d1` / `find_best_d2`,
    // `check_d3` / `check_d4`) are a family by design, not twins.
    if candidate.file_id == target.file_id
        && strip_trailing_digits(&target.name) == strip_trailing_digits(&candidate.name)
    {
        corpus.guard();
        return None;
    }
    let jac = jaccard(shared.len(), union_len);
    let type_jac = if !target.type_tokens.is_empty() && !candidate.type_tokens.is_empty() {
        let shared_types = target
            .type_tokens
            .intersection(&candidate.type_tokens)
            .count();
        let union_types = target.type_tokens.union(&candidate.type_tokens).count();
        jaccard(shared_types, union_types)
    } else {
        0.0
    };
    if jac < 0.60 && !(jac >= 0.40 && type_jac >= 0.50) {
        return None;
    }
    let mut reasons = Vec::new();
    if unresolved_composition {
        reasons.push(ReasonCode::CallerCallee);
    }
    if strict_subset {
        reasons.push(ReasonCode::SameNameSubset);
    }
    let ast_sim = minhash_similarity(&target.ast_minhash, &candidate.ast_minhash);
    let untyped_pair = matches!(target.lang_family, LangFamily::Python | LangFamily::TsJs)
        && (target.type_tokens.is_empty() || candidate.type_tokens.is_empty() || type_jac == 0.0);
    let confidence = if !reasons.is_empty() || shared.len() < 3 {
        ReuseConfidence::Low
    } else if (shared.len() >= 4 && jac >= 0.80 && type_jac >= 0.50)
        || (untyped_pair && shared.len() >= 4 && (ast_sim >= 0.88 || jac >= 0.85))
    {
        ReuseConfidence::High
    } else if jac >= 0.75 {
        ReuseConfidence::Medium
    } else {
        ReuseConfidence::Provisional
    };
    Some(((jac * 100.0).round() as u64, shared, confidence, reasons))
}

/// Detector D2: Interface & Signature Token Overlap.
fn find_best_d2(target: &SymbolData, corpus: &Corpus<'_>) -> Option<ReuseCandidate> {
    if target.name_tokens.len() < 2 {
        return None;
    }
    best_by_overlap(
        DetectorId::D2,
        target,
        corpus,
        PostingKind::TokenPair,
        1,
        |candidate| d2_accept(target, candidate, corpus),
        |shared| shared,
    )
}

/// D3 candidate guards; returns the shared raw-client spelling.
fn d3_accept<'a>(
    target: &'a SymbolData,
    candidate: &SymbolData,
    corpus: &Corpus<'_>,
) -> Option<&'a str> {
    let same_file_overlap = candidate.file_id == target.file_id
        && spans_overlap(
            candidate.line_start,
            candidate.line_end,
            target.line_start,
            target.line_end,
        );
    if candidate.id == target.id || same_file_overlap {
        corpus.guard();
        return None;
    }
    if cross_language(target, candidate) {
        corpus.guard();
        return None;
    }
    target
        .all_callees
        .iter()
        .filter(|tc| {
            is_raw_client(tc)
                && candidate
                    .all_callees
                    .iter()
                    .any(|sc| normalize_client(tc) == normalize_client(sc))
        })
        .min()
        .map(|s| s.as_str())
}

fn consider_d3<'a>(
    target: &'a SymbolData,
    candidate: &'a SymbolData,
    corpus: &Corpus<'_>,
    best: &mut Option<(&'a SymbolData, &'a str)>,
) -> bool {
    let Some(raw) = d3_accept(target, candidate, corpus) else {
        return false;
    };
    let is_better = best.is_none_or(|(current, _)| {
        candidate.inbound_callers > current.inbound_callers
            || (candidate.inbound_callers == current.inbound_callers
                && is_more_canonical(candidate, current))
    });
    if is_better {
        *best = Some((candidate, raw));
    }
    true
}

/// Detector D3: Raw Client / Abstraction Bypass.
fn check_d3(target: &SymbolData, corpus: &Corpus<'_>) -> Option<ReuseCandidate> {
    if !target
        .all_callees
        .iter()
        .any(|callee| is_raw_client(callee))
    {
        return None;
    }
    let mut best_wrapper: Option<(&SymbolData, &str)> = None;
    let family = target.lang_family;
    // Each posting is best-canonical first. The first eligible
    // candidate wins that raw client; stop once the ranking is worse
    // than the target, because every later entry is also worse.
    let clients: std::collections::BTreeSet<String> = target
        .all_callees
        .iter()
        .filter(|callee| is_raw_client(callee))
        .map(|callee| normalize_client(callee))
        .collect();
    for client in clients {
        let Some(postings) = corpus.index.raw_candidates(&client, family) else {
            continue;
        };
        for id in postings {
            let Some(candidate) = corpus.symbols.get(id) else {
                continue;
            };
            if !corpus.scoped() && !is_more_canonical(candidate, target) {
                corpus.guard();
                break;
            }
            if consider_d3(target, candidate, corpus, &mut best_wrapper) {
                break;
            }
        }
    }
    let (canonical, raw_client) = best_wrapper?;
    if canonical.inbound_callers < 2 {
        return None;
    }

    Some(make_candidate(
        DetectorId::D3,
        target,
        canonical,
        None,
        &[],
        Some(raw_client.to_string()),
        (ReuseConfidence::Medium, Vec::new()),
    ))
}

/// Detector D4: Guarded Pass-Through Wrapper.
fn check_d4(target: &SymbolData, corpus: &Corpus<'_>) -> Option<ReuseCandidate> {
    if (target.ast_flags & crate::extract::fingerprint::AST_FLAG_TRIVIAL_PASSTHROUGH) == 0 {
        return None;
    }
    let lines = target.line_end - target.line_start;
    if lines > 4
        || target.callee_ids.len() != 1
        || target.all_callees.len() != 1
        || target.inbound_callers > 1
    {
        return None;
    }

    let callee_id = *target.callee_ids.iter().next()?;
    let callee = corpus.symbols.get(&callee_id)?;
    if callee.id == target.id || callee.file_id == target.file_id {
        corpus.guard();
        return None;
    }
    if cross_language(target, callee) {
        corpus.guard();
        return None;
    }

    Some(make_candidate(
        DetectorId::D4,
        target,
        callee,
        None,
        &[],
        None,
        (ReuseConfidence::Medium, Vec::new()),
    ))
}
