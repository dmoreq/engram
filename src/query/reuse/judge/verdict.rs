//! Judge verdict parsing and application: one NDJSON line per judged pair,
//! either `distinct` (drop the candidate) or `duplicate` (promote it).

use super::super::*;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum VerdictDecision {
    Duplicate,
    Distinct,
}

#[derive(Debug, Clone)]
pub(crate) struct ParsedVerdict {
    pub(crate) decision: VerdictDecision,
    pub(crate) similarity: f32,
    #[allow(dead_code)]
    pub(crate) raw_cosine: Option<f32>,
    #[allow(dead_code)]
    pub(crate) syntax_factor: Option<f32>,
    #[allow(dead_code)]
    pub(crate) veto_reason: Option<String>,
    #[allow(dead_code)]
    pub(crate) truncated_count: u8,
    #[allow(dead_code)]
    pub(crate) device: Option<String>,
}

#[derive(Default)]
pub(super) struct JudgeSummary {
    pub(super) reviewed: usize,
    pub(super) rejected: usize,
    pub(super) promoted: usize,
    pub(super) failed: usize,
    pub(super) loc: usize,
}

pub(super) fn arbitrate_pairs(
    sess: &mut super::JudgeSession,
    pool: &mut Vec<ReuseCandidate>,
    indices: &[usize],
    pairs: &[(String, String, String)],
    cache: &mut std::collections::HashMap<String, String>,
    newly_cached: &mut Vec<(String, String)>,
) -> JudgeSummary {
    let mut summary = JudgeSummary::default();
    if pairs.is_empty() {
        return summary;
    }
    let no_batch =
        std::env::var_os("EG_JUDGE_NO_BATCH").as_deref() == Some(std::ffi::OsStr::new("1"));
    let mut lines: Vec<Option<String>> = vec![None; pairs.len()];
    let mut misses_by_lang: std::collections::BTreeMap<&str, Vec<(usize, String)>> =
        std::collections::BTreeMap::new();
    for (idx, (lang, left, right)) in pairs.iter().enumerate() {
        if super::veto::single_site_veto(left, right, lang) {
            lines[idx] = Some(super::VETOED_VERDICT.to_string());
            continue;
        }
        let key = super::pair_key(sess.registry(), lang, left, right);
        if let Some(cached) = cache.get(&key) {
            lines[idx] = Some(cached.clone());
            continue;
        }
        if no_batch {
            let before = newly_cached.len();
            let (raw, is_err) =
                super::judge_pair_cached(sess, cache, newly_cached, lang, left, right);
            if newly_cached.len() > before {
                if let Some((k, v)) = newly_cached.last() {
                    cache.insert(k.clone(), v.clone());
                }
            }
            if is_err && raw.is_none() {
                summary.reviewed += 1;
                summary.failed += 1;
            }
            lines[idx] = raw;
        } else {
            misses_by_lang
                .entry(lang.as_str())
                .or_default()
                .push((idx, key));
        }
    }
    for (lang, items) in misses_by_lang {
        let req_pairs: Vec<(&str, &str)> = items
            .iter()
            .map(|(i, _)| (pairs[*i].1.as_str(), pairs[*i].2.as_str()))
            .collect();
        if let Some(resps) = sess.similarity_batch(lang, &req_pairs) {
            for ((idx, key), raw) in items.into_iter().zip(resps) {
                if parse_verdict(&raw).is_some() {
                    cache.insert(key.clone(), raw.clone());
                    newly_cached.push((key, raw.clone()));
                }
                lines[idx] = Some(raw);
            }
        } else {
            for (idx, _) in items {
                let (_, left, right) = &pairs[idx];
                let (raw, is_err) =
                    super::judge_pair_cached(sess, cache, newly_cached, lang, left, right);
                if is_err && raw.is_none() {
                    summary.reviewed += 1;
                    summary.failed += 1;
                }
                lines[idx] = raw;
            }
        }
    }
    let outcome = apply_verdicts(pool, indices, &lines);
    summary.reviewed += outcome.reviewed;
    summary.rejected += outcome.rejected;
    summary.promoted += outcome.promoted;
    summary.failed += outcome.failed;
    summary.loc += outcome
        .reject_indices
        .iter()
        .filter_map(|&i| pool.get(i))
        .map(|c| {
            if c.line_end >= c.line {
                (c.line_end - c.line + 1) as usize
            } else {
                0
            }
        })
        .sum::<usize>();
    let mut index = 0usize;
    pool.retain(|_| {
        let keep = !outcome.reject_indices.contains(&index);
        index += 1;
        keep
    });
    summary
}

pub(super) struct BatchOutcome {
    pub(super) reviewed: usize,
    pub(super) rejected: usize,
    pub(super) promoted: usize,
    pub(super) failed: usize,
    pub(super) reject_indices: Vec<usize>,
}

/// Apply one verdict slot per candidate pair. A `None` slot means the pair was
/// neither cached nor judged, so it is not counted as reviewed or failed.
pub(super) fn apply_verdicts(
    pool: &mut [ReuseCandidate],
    indices: &[usize],
    lines: &[Option<String>],
) -> BatchOutcome {
    let reviewed = lines.iter().filter(|line| line.is_some()).count();
    let mut outcome = BatchOutcome {
        reviewed,
        rejected: 0,
        promoted: 0,
        failed: 0,
        reject_indices: Vec::new(),
    };
    for (position, raw) in lines.iter().enumerate() {
        let Some(raw) = raw else {
            continue;
        };
        match parse_verdict(raw) {
            Some(parsed) if parsed.decision == VerdictDecision::Distinct => {
                outcome.reject_indices.push(indices[position]);
                outcome.rejected += 1;
            }
            Some(parsed) => {
                let candidate = &mut pool[indices[position]];
                candidate.judge_similarity = Some(parsed.similarity);
                let canonical_stale = candidate
                    .reasons
                    .iter()
                    .any(|r| matches!(r, ReasonCode::StaleIndex | ReasonCode::UnsafePath));
                if !canonical_stale && candidate.confidence.rank() < ReuseConfidence::Medium.rank()
                {
                    candidate.confidence = ReuseConfidence::Medium;
                    outcome.promoted += 1;
                }
            }
            None => outcome.failed += 1,
        }
    }
    outcome
}

#[derive(serde::Deserialize)]
struct RawVerdict {
    decision: String,
    similarity: f64,
    #[serde(default)]
    raw_cosine: Option<f32>,
    #[serde(default)]
    syntax_factor: Option<f32>,
    #[serde(default)]
    veto_reason: Option<String>,
    #[serde(default)]
    truncated_count: u8,
    #[serde(default)]
    device: Option<String>,
}

pub(crate) fn parse_verdict(raw: &str) -> Option<ParsedVerdict> {
    let parsed: RawVerdict = serde_json::from_str(raw.trim()).ok()?;
    let decision = match parsed.decision.as_str() {
        "duplicate" => VerdictDecision::Duplicate,
        "distinct" => VerdictDecision::Distinct,
        _ => return None,
    };
    (parsed.similarity.is_finite() && (-1.0..=1.0).contains(&parsed.similarity)).then_some(
        ParsedVerdict {
            decision,
            similarity: parsed.similarity as f32,
            raw_cosine: parsed.raw_cosine,
            syntax_factor: parsed.syntax_factor,
            veto_reason: parsed.veto_reason,
            truncated_count: parsed.truncated_count,
            device: parsed.device,
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_verdict_accepts_negative_cosine_and_rejects_out_of_range_or_legacy() {
        let neg = parse_verdict(r#"{"decision":"distinct","similarity":-0.125}"#).unwrap();
        assert_eq!(neg.decision, VerdictDecision::Distinct);
        assert!((neg.similarity - (-0.125)).abs() < 1e-6);

        assert!(parse_verdict(r#"{"decision":"distinct","similarity":-1.01}"#).is_none());
        assert!(parse_verdict(r#"{"decision":"duplicate","similarity":1.01}"#).is_none());
        assert!(parse_verdict(r#"{"decision":"duplicate","probability":0.9}"#).is_none());
    }
}
