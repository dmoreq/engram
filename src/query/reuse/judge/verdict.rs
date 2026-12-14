//! Judge verdict parsing and application: one NDJSON line per judged pair,
//! either `distinct` (drop the candidate) or `duplicate` (promote it).

use super::super::*;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum VerdictDecision {
    Duplicate,
    Distinct,
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct ParsedVerdict {
    pub(crate) decision: VerdictDecision,
    pub(crate) similarity: f32,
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
