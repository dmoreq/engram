//! Causal `why:` labels for ranked memory results. Labels are fixed strings
//! derived from the already-computed candidate signals; raw bm25 values,
//! normalized scores, weights, and note bodies never leave this module.

use std::collections::{BTreeSet, HashMap};

use crate::memory::Candidate;

/// One explanation per `(is_global, row id)` pair. Store identity is part of
/// the key because local and global row ids are independent sequences.
pub(super) fn build(
    candidates: &[Candidate],
    query_terms: &str,
    now: i64,
    _index_present: bool,
) -> HashMap<(bool, i64), String> {
    let query: BTreeSet<String> = crate::memory::mem_tokens(query_terms).into_iter().collect();
    let mut map = HashMap::new();
    for candidate in candidates {
        let mut labels: Vec<String> = Vec::new();
        if candidate.from_fts {
            labels.push("lexical match".to_string());
        }
        if let Some(reference) = matching_ref(candidate, &query) {
            if crate::memory::secret::suspected_secret(&reference).is_some() {
                labels.push("ref <redacted>".to_string());
            } else {
                labels.push(format!("ref {}", truncate(&reference, 60)));
            }
        } else if let Some(tag) = matching_tag(candidate, &query) {
            labels.push(format!("tag {}", truncate(&tag, 40)));
        }
        let age_days = (now - candidate.row.anchor()).max(0) / 86_400;
        labels.push(format!("age {age_days}d"));
        map.insert((candidate.is_global, candidate.row.id), labels.join("; "));
    }
    map
}

fn matching_ref(candidate: &Candidate, query: &BTreeSet<String>) -> Option<String> {
    candidate.row.refs.split_whitespace().find_map(|reference| {
        let tokens: BTreeSet<String> = crate::memory::mem_ref_tokens(reference)
            .into_iter()
            .collect();
        (!tokens.is_disjoint(query)).then(|| reference.to_string())
    })
}

fn matching_tag(candidate: &Candidate, query: &BTreeSet<String>) -> Option<String> {
    candidate.row.tags.split_whitespace().find_map(|tag| {
        let tokens: BTreeSet<String> = crate::memory::mem_tokens(tag).into_iter().collect();
        (!tokens.is_disjoint(query)).then(|| tag.to_string())
    })
}

fn truncate(text: &str, max_chars: usize) -> String {
    if text.chars().count() <= max_chars {
        return text.to_string();
    }
    let head: String = text.chars().take(max_chars.saturating_sub(3)).collect();
    format!("{head}...")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn labels_are_causal_and_ordered() {
        let candidate = Candidate {
            row: crate::db::MemRow {
                id: 7,
                key: "note".into(),
                rev: 1,
                kind: "fact".into(),
                scope: "durable".into(),
                session: String::new(),
                body: "resolver".into(),
                tags: String::new(),
                refs: "src/memory/rank.rs".into(),
                source: "cli".into(),
                created_at: 1_000,
                anchored_at: 0,
                expires_at: 0,
                superseded_by: None,
            },
            lex_raw: Some(1.0),
            ref_raw: 0.5,
            graph_raw: 0.5,
            sem_raw: None,
            age_days: 0.0,
            score: 0.0,
            is_global: false,
            from_fts: true,
        };
        let map = build(&[candidate], "resolver rank", 1_000, true);
        assert_eq!(
            map[&(false, 7)],
            "lexical match; ref src/memory/rank.rs; age 0d"
        );
    }
}
