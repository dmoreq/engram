//! Phase 5 hardened judge. `eg reuse --judge` asks a local `eg-judge` binary
//! for a verdict on gray-zone candidates. Missing binaries, model failures,
//! timeouts, malformed output, and unknown verdicts never alter the static
//! result; they add one stderr note.
//!
//! The batch contract: one NDJSON payload, one child process, one checkpoint
//! load, one verdict line per pair in order.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use super::*;

mod child;
mod proc;

use child::{build_payload, parse_verdict, run_child_batch};
use proc as judge_proc;

/// Batch ceiling: one NDJSON line per judged candidate. Warm verdicts cost
/// ~60 ms, so 40 pairs still fit the timeout next to the one-time Metal cold
/// start.
const MAX_JUDGED: usize = 40;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum VerdictDecision {
    Duplicate,
    Distinct,
}

pub(super) struct Setup {
    binary: PathBuf,
    model: PathBuf,
    recipe: Option<PathBuf>,
    /// Preserved across the judge child's `env_clear()` so checkpoint and
    /// cache lookups that rely on `$HOME` keep working.
    home: Option<String>,
}

/// Judge outcome for one invocation, in candidate order.
struct BatchOutcome {
    reviewed: usize,
    rejected: usize,
    promoted: usize,
    failed: usize,
    /// Candidate pool indices rejected as distinct.
    reject_indices: Vec<usize>,
}

pub(super) fn apply(
    ctx: &QueryCtx<'_>,
    pool: &mut Vec<ReuseCandidate>,
    enabled: bool,
    allowed: &HashSet<(String, String)>,
) -> Option<String> {
    if !enabled {
        return None;
    }
    let setup = match detect_setup() {
        Ok(setup) => setup,
        Err(note) => return Some(format!("eg: judge unavailable: {note}")),
    };
    let (mut indices, mut pairs) = collect_judge_pairs(ctx, pool, allowed);
    if pairs.is_empty() {
        crate::journal::set_judged(false);
        crate::journal::set_judge_counts(crate::journal::JudgeJournalCounts {
            reviewed: 0,
            rejected: 0,
            failed: 0,
            rejected_loc: 0,
        });
        return Some("eg: judge: 0 judgeable candidates".to_string());
    }
    // Keep the batch inside the stdin cap by dropping trailing pairs.
    let mut payload = build_payload(&pairs);
    while payload.is_none() && pairs.len() > 1 {
        pairs.pop();
        indices.pop();
        payload = build_payload(&pairs);
    }
    let Some(payload) = payload else {
        crate::journal::set_judged(false);
        crate::journal::set_judge_counts(crate::journal::JudgeJournalCounts {
            reviewed: 1,
            rejected: 0,
            failed: 1,
            rejected_loc: 0,
        });
        return Some(
            "eg: judge unavailable: judge payload exceeds the cap; static result kept".to_string(),
        );
    };
    let lines = run_child_batch(&setup, &payload);
    let outcome = apply_verdicts(pool, &indices, lines.as_deref(), pairs.len());
    let successes = outcome.reviewed.saturating_sub(outcome.failed);
    crate::journal::set_judged(successes > 0);
    crate::journal::set_judge_counts(crate::journal::JudgeJournalCounts {
        reviewed: outcome.reviewed,
        rejected: outcome.rejected,
        failed: outcome.failed,
        rejected_loc: rejected_symbol_loc(pool, &outcome.reject_indices),
    });
    if successes == 0 {
        return Some("eg: judge unavailable: arbitration failed; static result kept".to_string());
    }
    let mut index = 0usize;
    pool.retain(|_| {
        let keep = !outcome.reject_indices.contains(&index);
        index += 1;
        keep
    });
    let mut note = format!(
        "eg: judge: reviewed {}, rejected {}",
        outcome.reviewed, outcome.rejected
    );
    if outcome.promoted > 0 {
        note.push_str(&format!(", promoted {}", outcome.promoted));
    }
    if outcome.failed > 0 {
        note.push_str(&format!(", {} failed", outcome.failed));
    }
    Some(note)
}

fn collect_judge_pairs(
    ctx: &QueryCtx<'_>,
    pool: &[ReuseCandidate],
    allowed: &HashSet<(String, String)>,
) -> (Vec<usize>, Vec<(String, String)>) {
    let canon_root = std::fs::canonicalize(ctx.root).ok();
    let mut file_cache: HashMap<String, Option<Vec<String>>> = HashMap::new();
    let mut indices = Vec::new();
    let mut pairs = Vec::new();
    for (index, candidate) in pool.iter().enumerate() {
        if pairs.len() >= MAX_JUDGED
            || !is_judgeable(candidate)
            || (!allowed.is_empty() && allowlist::is_allowed(allowed, candidate))
        {
            continue;
        }
        // A candidate whose source cannot be read safely is not judgeable; the
        // batch continues without it instead of failing every verdict.
        if let Some(pair) = canon_root
            .as_deref()
            .and_then(|cr| pair_texts(ctx.root, cr, &mut file_cache, candidate))
        {
            indices.push(index);
            pairs.push(pair);
        }
    }
    (indices, pairs)
}

fn apply_verdicts(
    pool: &mut [ReuseCandidate],
    indices: &[usize],
    lines: Option<&[String]>,
    reviewed: usize,
) -> BatchOutcome {
    let mut outcome = BatchOutcome {
        reviewed,
        rejected: 0,
        promoted: 0,
        failed: reviewed,
        reject_indices: Vec::new(),
    };
    let Some(lines) = lines.filter(|l| l.len() == reviewed) else {
        return outcome;
    };
    outcome.failed = 0;
    for (position, raw) in lines.iter().enumerate() {
        match parse_verdict(raw) {
            Some(VerdictDecision::Distinct) => {
                outcome.reject_indices.push(indices[position]);
                outcome.rejected += 1;
            }
            Some(VerdictDecision::Duplicate) => {
                // A semantic duplicate outranks the static provisional
                // band: promote it into the display so a judged gray
                // candidate survives a higher --min-confidence.
                // Stale/unknown canonicals are never promoted.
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

pub(super) fn is_available() -> bool {
    judge_proc::find_bin().is_some() && judge_proc::resolve_model_dir().is_ok()
}

pub(super) fn is_judgeable(candidate: &ReuseCandidate) -> bool {
    if candidate.confidence == ReuseConfidence::High {
        return false;
    }
    matches!(
        candidate.confidence,
        ReuseConfidence::Low | ReuseConfidence::Provisional
    ) || candidate.detector == DetectorId::D3
}

fn detect_setup() -> std::result::Result<Setup, String> {
    let binary = judge_proc::find_bin()
        .ok_or_else(|| "eg-judge binary not found; set EG_JUDGE_BIN".to_string())?;
    let model = judge_proc::resolve_model_dir()?;
    // A calibration recipe next to the checkpoint is picked up automatically;
    // the caller never edits the command to use it.
    let recipe = model
        .join("recipe.json")
        .is_file()
        .then(|| model.join("recipe.json"));
    Ok(Setup {
        binary,
        model,
        recipe,
        home: std::env::var("HOME").ok(),
    })
}

fn pair_texts(
    root: &Path,
    canon_root: &Path,
    file_cache: &mut HashMap<String, Option<Vec<String>>>,
    candidate: &ReuseCandidate,
) -> Option<(String, String)> {
    let left = source(
        root,
        canon_root,
        file_cache,
        &candidate.file,
        candidate.line,
        candidate.line_end,
    )?;
    let right = source(
        root,
        canon_root,
        file_cache,
        &candidate.canonical_file,
        candidate.canonical_line,
        candidate.canonical_line_end,
    )?;
    Some((left, right))
}

/// Summed span of the rejected candidates' symbols: the redundant lines the
/// arbitration removed from the agent's view. Unresolvable spans contribute 0
/// rather than guessing.
fn rejected_symbol_loc(pool: &[ReuseCandidate], reject_indices: &[usize]) -> usize {
    reject_indices
        .iter()
        .filter_map(|&i| pool.get(i))
        .map(|c| (c.line_end - c.line).max(0) as usize)
        .sum()
}

/// Source text of one symbol from its indexed span. The path must stay inside
/// the repository and may not be a symlink.
fn source(
    root: &Path,
    canon_root: &Path,
    file_cache: &mut HashMap<String, Option<Vec<String>>>,
    file: &str,
    start: i64,
    end: i64,
) -> Option<String> {
    let lines = file_cache
        .entry(file.to_string())
        .or_insert_with(|| read_safe_lines(root, canon_root, file))
        .as_ref()?;
    let start = start.max(1) as usize - 1;
    let end = end.max(start as i64 + 1) as usize;
    if start >= lines.len() {
        return None;
    }
    Some(lines[start..end.min(lines.len())].join("\n"))
}

fn read_safe_lines(root: &Path, canon_root: &Path, file: &str) -> Option<Vec<String>> {
    if !crate::query::staleness::safe_index_path(file) {
        return None;
    }
    let abs = root.join(file);
    let meta = std::fs::symlink_metadata(&abs).ok()?;
    if !meta.is_file() || meta.file_type().is_symlink() {
        return None;
    }
    if meta.len() > crate::walk::MAX_FILE_SIZE {
        return None;
    }
    let canon = std::fs::canonicalize(&abs).ok()?;
    if !canon.starts_with(canon_root) {
        return None;
    }
    let text = std::fs::read_to_string(&canon).ok()?;
    Some(text.lines().map(str::to_string).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn is_judgeable_selects_low_provisional_d3_and_excludes_high() {
        let candidate = |detector, confidence| ReuseCandidate {
            detector,
            symbol: "a".into(),
            file: "a.py".into(),
            line: 1,
            line_end: 2,
            canonical: "b".into(),
            canonical_file: "b.py".into(),
            canonical_line: 1,
            canonical_line_end: 2,
            canonical_callers: 0,
            overlap_pct: Some(80),
            shared_items: Vec::new(),
            raw_client: None,
            confidence,
            reasons: Vec::new(),
        };
        assert!(is_judgeable(&candidate(
            DetectorId::D1,
            ReuseConfidence::Low
        )));
        assert!(is_judgeable(&candidate(
            DetectorId::D2,
            ReuseConfidence::Provisional
        )));
        assert!(is_judgeable(&candidate(
            DetectorId::D3,
            ReuseConfidence::Medium
        )));
        assert!(!is_judgeable(&candidate(
            DetectorId::D1,
            ReuseConfidence::Medium
        )));
        assert!(!is_judgeable(&candidate(
            DetectorId::D1,
            ReuseConfidence::High
        )));
        assert!(!is_judgeable(&candidate(
            DetectorId::D2,
            ReuseConfidence::Medium
        )));
        assert!(!is_judgeable(&candidate(
            DetectorId::D1,
            ReuseConfidence::High
        )));
    }

    #[test]
    fn verdict_whitelist_and_probability_range() {
        assert_eq!(
            parse_verdict(r#"{"decision":"duplicate","probability":0.8}"#),
            Some(VerdictDecision::Duplicate)
        );
        assert_eq!(
            parse_verdict(r#"{"decision":"distinct","similarity":0.2}"#),
            Some(VerdictDecision::Distinct)
        );
        assert_eq!(
            parse_verdict(r#"{"decision":"maybe","probability":0.8}"#),
            None
        );
        assert_eq!(
            parse_verdict(r#"{"decision":"duplicate","probability":1.2}"#),
            None
        );
    }

    #[test]
    fn batch_payload_uses_similarity_shape() {
        let pairs = vec![("left".to_string(), "right".to_string())];
        let payload = build_payload(&pairs).unwrap();
        let text = String::from_utf8(payload).unwrap();
        assert!(text.contains("\"text_a\":\"left\""), "{text}");
    }
}
