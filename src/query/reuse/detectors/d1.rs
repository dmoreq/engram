//! D1 callee-footprint overlap. Counts project symbol IDs, never bare names,
//! so same-named helpers in different modules stay distinct.

use super::*;

/// D1's non-distinctive share: shared project callees called by more than two
/// sources. A pair whose shared footprint is mostly generic is Low even when
/// containment is high.
fn distinctive_weakness(corpus: &Corpus<'_>, shared_ids: &[i64]) -> f64 {
    if shared_ids.is_empty() {
        return 1.0;
    }
    let distinctive = shared_ids
        .iter()
        .filter(|id| {
            corpus
                .df_all_excl
                .is_none_or(|df| df.get(id).copied().unwrap_or(0) <= 2)
        })
        .count();
    (shared_ids.len().saturating_sub(distinctive)) as f64 / shared_ids.len() as f64
}

fn score_d1_confidence(reasons: &[ReasonCode], weak: f64, ratio: f64, bal: f64) -> ReuseConfidence {
    if !reasons.is_empty() || weak > 0.75 {
        ReuseConfidence::Low
    } else if ratio >= 0.95 && bal >= 0.75 && weak <= 0.25 {
        ReuseConfidence::High
    } else if ratio >= 0.90 {
        ReuseConfidence::Medium
    } else {
        ReuseConfidence::Provisional
    }
}

fn shared_names(corpus: &Corpus<'_>, shared_ids: &[i64]) -> Vec<String> {
    let mut shared: Vec<String> = shared_ids
        .iter()
        .filter_map(|id| corpus.symbols.get(id))
        .map(|sym| sym.name.clone())
        .collect();
    shared.sort();
    shared.dedup();
    shared
}

fn score_d1_match(
    target: &SymbolData,
    candidate: &SymbolData,
    corpus: &Corpus<'_>,
    shared_ids: Vec<i64>,
    ratio: f64,
    bal: f64,
) -> (u64, Vec<i64>, ReuseConfidence, Vec<ReasonCode>) {
    let mut reasons = Vec::new();
    // Only unresolved bare-name overlaps are composition hints; a call
    // resolved to a different project symbol is not this pair.
    if target.unresolved_callees.contains(&candidate.name)
        || candidate.unresolved_callees.contains(&target.name)
    {
        reasons.push(ReasonCode::CallerCallee);
    }
    if target
        .name_tokens
        .intersection(&candidate.name_tokens)
        .next()
        .is_none()
    {
        reasons.push(ReasonCode::ZeroName);
    }
    if bal < 0.50 {
        reasons.push(ReasonCode::SizeImbalance);
    }
    let weak = distinctive_weakness(corpus, &shared_ids);
    let confidence = score_d1_confidence(&reasons, weak, ratio, bal);
    (
        (ratio * 100.0).round() as u64,
        shared_ids,
        confidence,
        reasons,
    )
}

pub(crate) fn find_best_d1(target: &SymbolData, corpus: &Corpus<'_>) -> Option<ReuseCandidate> {
    let target_ids = &target.d1_callee_ids;
    if target_ids.len() < 3 {
        return None;
    }
    best_by_overlap(
        DetectorId::D1,
        target,
        corpus,
        PostingKind::Callee,
        2,
        |candidate| {
            let c_ids = &candidate.d1_callee_ids;
            // GUARD-COMP: a resolved call edge in either direction is a
            // caller/callee composition, not duplication.
            if target.callee_ids.contains(&candidate.id)
                || candidate.callee_ids.contains(&target.id)
            {
                corpus.guard();
                return ControlFlow::Continue(None);
            }
            if c_ids.len() < 3 {
                return ControlFlow::Continue(None);
            }
            let shared_ids: Vec<i64> = target_ids.intersection(c_ids).copied().collect();
            if shared_ids.len() < 2 {
                return ControlFlow::Continue(None);
            }
            // GUARD-BAL: reject < 0.30, low in [0.30, 0.50), provisional >= 0.50.
            let min_len = target_ids.len().min(c_ids.len());
            let max_len = target_ids.len().max(c_ids.len());
            let bal = min_len as f64 / max_len as f64;
            if bal < 0.30 {
                corpus.guard();
                return ControlFlow::Continue(None);
            }
            let ratio = (shared_ids.len() as f64 / c_ids.len() as f64)
                .max(shared_ids.len() as f64 / target_ids.len() as f64);
            if ratio < 0.80 {
                return ControlFlow::Continue(None);
            }
            ControlFlow::Continue(Some(score_d1_match(
                target, candidate, corpus, shared_ids, ratio, bal,
            )))
        },
        |ids| shared_names(corpus, &ids),
    )
}
