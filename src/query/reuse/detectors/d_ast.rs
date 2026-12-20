//! Structural AST clone detector (`D_AST`): MinHash Jaccard and winnowed
//! 6-statement body clones.

use std::collections::HashSet;

use super::super::ast_veto::is_behavioral_mutant_cached;
use super::super::corpus::SymbolData;
use super::super::{ReuseCandidate, ReuseConfidence};
use super::{beats_best_match, eligible_pair, make_candidate, Corpus, DetectorId};

const MIN_AST_NODES_MED: u32 = 12;
const MIN_AST_NODES_HIGH: u32 = 36;
const MINHASH_THRESH_MED: f64 = 0.75;
const MINHASH_THRESH_HIGH: f64 = 0.88;
const MIN_SHARED_STMTS: usize = 2;

/// Exact MinHash Jaccard over 16 x u32 LE slots (`64` bytes).
pub(crate) fn minhash_similarity(a: &[u8], b: &[u8]) -> f64 {
    if a.len() != 64 || b.len() != 64 {
        return 0.0;
    }
    let matches = a
        .as_chunks::<4>()
        .0
        .iter()
        .zip(b.as_chunks::<4>().0.iter())
        .filter(|(x, y)| x == y)
        .count();
    matches as f64 / 16.0
}

fn shared_stmt_hashes(a: &[u8], b: &[u8]) -> usize {
    if a.len() < 8 || b.len() < 8 {
        return 0;
    }
    let set_a: HashSet<u64> = a
        .as_chunks::<8>()
        .0
        .iter()
        .map(|c| u64::from_le_bytes(*c))
        .collect();
    b.as_chunks::<8>()
        .0
        .iter()
        .map(|c| u64::from_le_bytes(*c))
        .filter(|h| set_a.contains(h))
        .count()
}

pub(in super::super) fn find_best_d_ast(
    target: &SymbolData,
    corpus: &Corpus<'_>,
) -> Option<ReuseCandidate> {
    if target.ast_minhash.is_empty() && target.stmt_hashes.is_empty() {
        return None;
    }
    let mut best: Option<(u64, &SymbolData, ReuseConfidence, Vec<String>)> = None;
    for cid in corpus.index.ast_candidates(target) {
        let Some(candidate) = corpus.symbols.get(&cid) else {
            continue;
        };
        if !eligible_pair(target, candidate, corpus) {
            continue;
        }
        let Some((pct, conf, shared)) = eval_pair(target, candidate) else {
            continue;
        };
        if is_behavioral_mutant_cached(corpus.root, &corpus.veto_cache, target, candidate) {
            corpus.guard();
            continue;
        }
        let current = best.as_ref().map(|b| (b.0, b.1, b.2));
        if beats_best_match(current, pct, candidate, conf) {
            best = Some((pct, candidate, conf, shared));
        }
    }
    best.map(|(pct, candidate, conf, shared)| {
        make_candidate(
            DetectorId::DAst,
            target,
            candidate,
            Some(pct),
            &shared,
            None,
            (conf, Vec::new()),
        )
    })
}

fn eval_pair(
    target: &SymbolData,
    candidate: &SymbolData,
) -> Option<(u64, ReuseConfidence, Vec<String>)> {
    if target.ast_nodes >= MIN_AST_NODES_MED && candidate.ast_nodes >= MIN_AST_NODES_MED {
        let sim = minhash_similarity(&target.ast_minhash, &candidate.ast_minhash);
        if sim >= MINHASH_THRESH_HIGH
            && target.ast_nodes >= MIN_AST_NODES_HIGH
            && candidate.ast_nodes >= MIN_AST_NODES_HIGH
        {
            let pct = (sim * 100.0).round() as u64;
            return Some((
                pct,
                ReuseConfidence::High,
                vec![format!("ast_minhash={sim:.2}")],
            ));
        }
        if sim >= MINHASH_THRESH_MED {
            let pct = (sim * 100.0).round() as u64;
            return Some((
                pct,
                ReuseConfidence::Medium,
                vec![format!("ast_minhash={sim:.2}")],
            ));
        }
    }
    let shared_stmts = shared_stmt_hashes(&target.stmt_hashes, &candidate.stmt_hashes);
    if shared_stmts >= MIN_SHARED_STMTS {
        return Some((
            75,
            ReuseConfidence::Medium,
            vec![format!("shared_stmt_windows={shared_stmts}")],
        ));
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn minhash_similarity_exact_and_disjoint() {
        let a = vec![1u8; 64];
        let b = vec![2u8; 64];
        assert_eq!(minhash_similarity(&a, &a), 1.0);
        assert_eq!(minhash_similarity(&a, &b), 0.0);
        assert_eq!(minhash_similarity(&[], &a), 0.0);
    }

    #[test]
    fn shared_stmt_hashes_counts_overlap() {
        let mut a = Vec::new();
        a.extend_from_slice(&10u64.to_le_bytes());
        a.extend_from_slice(&20u64.to_le_bytes());
        let mut b = Vec::new();
        b.extend_from_slice(&20u64.to_le_bytes());
        b.extend_from_slice(&30u64.to_le_bytes());
        assert_eq!(shared_stmt_hashes(&a, &b), 1);
    }
}
