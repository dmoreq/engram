//! Inverted posting lists for the reuse detectors, keyed by resolved
//! callees, interface token pairs, and raw external clients.

use std::collections::HashMap;

use super::corpus::SymbolData;
use super::detectors::is_raw_client;
use super::guards::LangFamily;

/// Which posting list a detector needs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum PostingKind {
    /// Resolved production callee IDs (D1's two-callee gate).
    Callee,
    /// Interface signature/name token pairs (D2's two-token gate). Indexing
    /// pairs instead of single tokens keeps the exact `>= 2 shared tokens`
    /// predicate while avoiding a scan of every symbol that carries one
    /// frequent token such as `filler`.
    TokenPair,
}

/// One posting list per signal key: `key -> symbol ids`.
#[derive(Debug, Default)]
pub(super) struct CorpusIndex {
    by_callee: HashMap<i64, Vec<i64>>,
    token_ids: HashMap<String, u32>,
    by_token_pair: HashMap<(u32, u32), Vec<i64>>,
    by_raw_client: HashMap<(String, LangFamily), Vec<i64>>,
    by_minhash_band: HashMap<(u8, u32), Vec<i64>>,
    by_stmt_hash: HashMap<u64, Vec<i64>>,
}

impl CorpusIndex {
    fn intern_token(&mut self, token: &str) -> u32 {
        if let Some(&id) = self.token_ids.get(token) {
            return id;
        }
        let id = self.token_ids.len() as u32;
        self.token_ids.insert(token.to_string(), id);
        id
    }

    /// Build the posting lists in one pass over the corpus.
    pub(super) fn build(symbols: &HashMap<i64, SymbolData>) -> Self {
        let mut index = CorpusIndex::default();
        let mut token_buf: Vec<u32> = Vec::new();
        for sym in symbols.values() {
            for callee in &sym.d1_callee_ids {
                index.by_callee.entry(*callee).or_default().push(sym.id);
            }
            token_buf.clear();
            token_buf.extend(sym.name_tokens.iter().map(|t| index.intern_token(t)));
            token_buf.sort_unstable();
            for (i, &left) in token_buf.iter().enumerate() {
                for &right in &token_buf[i + 1..] {
                    index
                        .by_token_pair
                        .entry((left, right))
                        .or_default()
                        .push(sym.id);
                }
            }
            // D3 only accepts a wrapper with at least two callers; indexing
            // low-caller symbols would make every raw-client user a candidate.
            if sym.inbound_callers >= 2 {
                for callee in &sym.all_callees {
                    if is_raw_client(callee) {
                        index
                            .by_raw_client
                            .entry((normalize_client(callee), sym.lang_family))
                            .or_default()
                            .push(sym.id);
                    }
                }
            }
            if sym.ast_minhash.len() == 64 {
                for (band, chunk) in sym.ast_minhash.as_chunks::<16>().0.iter().enumerate() {
                    let key = (band as u8, minhash_band_hash(chunk));
                    index.by_minhash_band.entry(key).or_default().push(sym.id);
                }
            }
            for chunk in sym.stmt_hashes.as_chunks::<8>().0 {
                let h = u64::from_le_bytes(*chunk);
                index.by_stmt_hash.entry(h).or_default().push(sym.id);
            }
        }
        // D3 picks the most canonical wrapper. Sort each raw-client posting
        // best-first so a target can stop at the first eligible candidate
        // instead of scanning every wrapper sharing the client.
        for postings in index.by_raw_client.values_mut() {
            postings.sort_by(|a, b| {
                let left = &symbols[a];
                let right = &symbols[b];
                right
                    .inbound_callers
                    .cmp(&left.inbound_callers)
                    .then_with(|| left.file_path.cmp(&right.file_path))
                    .then_with(|| left.line_start.cmp(&right.line_start))
                    .then_with(|| left.qualname.cmp(&right.qualname))
            });
            postings.dedup();
        }
        index
    }

    /// Raw-client posting list, best canonical first.
    pub(super) fn raw_candidates(&self, client: &str, family: LangFamily) -> Option<&[i64]> {
        self.by_raw_client
            .get(&(client.to_string(), family))
            .map(Vec::as_slice)
    }

    /// Candidate symbol IDs sharing at least one MinHash LSH band or
    /// winnowed 6-statement hash with `target`.
    pub(super) fn ast_candidates(&self, target: &SymbolData) -> Vec<i64> {
        let mut out = Vec::new();
        if target.ast_minhash.len() == 64 {
            for (band, chunk) in target.ast_minhash.as_chunks::<16>().0.iter().enumerate() {
                let key = (band as u8, minhash_band_hash(chunk));
                if let Some(ids) = self.by_minhash_band.get(&key) {
                    out.extend_from_slice(ids);
                }
            }
        }
        for chunk in target.stmt_hashes.as_chunks::<8>().0 {
            let h = u64::from_le_bytes(*chunk);
            if let Some(ids) = self.by_stmt_hash.get(&h) {
                out.extend_from_slice(ids);
            }
        }
        out.sort_unstable();
        out.dedup();
        out
    }

    /// Symbol ids sharing at least `min_shared` keys with `target` for the
    /// requested signal. The caller's detector re-checks its exact predicate;
    /// this list is a conservative superset of every possible match.
    pub(super) fn candidates(
        &self,
        target: &SymbolData,
        kind: PostingKind,
        min_shared: usize,
    ) -> Vec<i64> {
        let mut counts: HashMap<i64, usize> = HashMap::new();
        match kind {
            PostingKind::Callee => {
                for key in &target.d1_callee_ids {
                    add_postings(self.by_callee.get(key), &mut counts);
                }
            }
            PostingKind::TokenPair => {
                let mut tokens: Vec<u32> = target
                    .name_tokens
                    .iter()
                    .filter_map(|t| self.token_ids.get(t).copied())
                    .collect();
                tokens.sort_unstable();
                for (i, &left) in tokens.iter().enumerate() {
                    for &right in &tokens[i + 1..] {
                        add_postings(self.by_token_pair.get(&(left, right)), &mut counts);
                    }
                }
            }
        }
        counts
            .into_iter()
            .filter(|(_, shared)| *shared >= min_shared)
            .map(|(id, _)| id)
            .collect()
    }
}

/// The raw-client spelling used by both index keys and lookups: `reqwest::get`
/// and `reqwest.get` are the same client.
pub(super) fn normalize_client(client: &str) -> String {
    client.replace("::", ".")
}

fn minhash_band_hash(band_bytes: &[u8]) -> u32 {
    let mut h = 0x811c_9dc5_u32;
    for &b in band_bytes {
        h ^= u32::from(b);
        h = h.wrapping_mul(0x0100_0193);
    }
    h
}

fn add_postings(postings: Option<&Vec<i64>>, counts: &mut HashMap<i64, usize>) {
    if let Some(ids) = postings {
        for id in ids {
            *counts.entry(*id).or_default() += 1;
        }
    }
}
