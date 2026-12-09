//! Judge verdict parsing and application: one NDJSON line per judged pair,
//! either `distinct` (drop the candidate) or `duplicate` (promote it).

use serde_json::Value;

use super::super::*;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum VerdictDecision {
    Duplicate,
    Distinct,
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
            Some(VerdictDecision::Distinct) => {
                outcome.reject_indices.push(indices[position]);
                outcome.rejected += 1;
            }
            Some(VerdictDecision::Duplicate) => {
                let candidate = &mut pool[indices[position]];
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

pub(super) fn parse_verdict(raw: &str) -> Option<VerdictDecision> {
    let value: Value = serde_json::from_str(raw.trim()).ok()?;
    let decision = match value.get("decision")?.as_str()? {
        "duplicate" => VerdictDecision::Duplicate,
        "distinct" => VerdictDecision::Distinct,
        _ => return None,
    };
    let probability = value
        .get("probability")
        .or_else(|| value.get("similarity"))?
        .as_f64()?;
    (probability.is_finite() && (0.0..=1.0).contains(&probability)).then_some(decision)
}
