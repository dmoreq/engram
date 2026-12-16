//! Shared reuse confidence, reason, count, and option types.

use crate::error::{EgError, Result};

/// Ordinal confidence tier. Higher tiers require stricter structural evidence;
/// they are not calibrated probabilities.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReuseConfidence {
    Low,
    Provisional,
    Medium,
    High,
}

impl ReuseConfidence {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Low => "low",
            Self::Provisional => "provisional",
            Self::Medium => "medium",
            Self::High => "high",
        }
    }

    /// Parse the public confidence surface.
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "low" => Some(Self::Low),
            "provisional" => Some(Self::Provisional),
            "medium" => Some(Self::Medium),
            "high" => Some(Self::High),
            _ => None,
        }
    }

    pub const fn rank(self) -> u8 {
        match self {
            Self::Low => 0,
            Self::Provisional => 1,
            Self::Medium => 2,
            Self::High => 3,
        }
    }
}

/// Candidate-visible rationale. Counter-only reasons never enter this list.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum ReasonCode {
    CallerCallee,
    SameNameSubset,
    ZeroName,
    SizeImbalance,
    StaleIndex,
    UnsafePath,
}

impl ReasonCode {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::CallerCallee => "caller-callee",
            Self::SameNameSubset => "same-name-subset",
            Self::ZeroName => "zero-name",
            Self::SizeImbalance => "size-imbalance",
            Self::StaleIndex => "stale-index",
            Self::UnsafePath => "unsafe-path",
        }
    }
}

/// Count partition for one scan. `total = shown + below_threshold + omitted`;
/// `capped` is the subset of `omitted` cut by the 30 KiB output cap.
#[derive(Debug, Clone, Copy, Default)]
pub struct ReuseCounts {
    pub shown_provisional: usize,
    pub shown_low: usize,
    pub shown_medium: usize,
    pub shown_high: usize,
    pub suppressed: usize,
    pub guarded_out: usize,
    pub below_threshold: usize,
    pub omitted: usize,
    pub capped: usize,
    pub shown: usize,
    pub total: usize,
    pub truncated: bool,
}

pub struct ReuseRunArgs {
    pub paths: Vec<String>,
    pub all: bool,
    pub limit: usize,
    pub min_confidence: ReuseConfidence,
    pub explain: bool,
    pub show_suppressed: bool,
    pub deep: bool,
}

pub(crate) struct ReuseOpts {
    pub(super) paths: Vec<String>,
    pub(super) all: bool,
    pub(super) limit: usize,
    pub(super) min_confidence: ReuseConfidence,
    pub(super) explain: bool,
    pub(super) show_suppressed: bool,
    pub(super) deep: bool,
    pub(super) check_freshness: bool,
}

impl ReuseOpts {
    pub(super) fn from_run_args(args: ReuseRunArgs) -> Result<Self> {
        if args.limit > 100 {
            return Err(EgError::Usage("limit must be 0..=100".to_string()));
        }
        Ok(Self {
            paths: args.paths,
            all: args.all,
            limit: args.limit,
            min_confidence: args.min_confidence,
            explain: args.explain,
            show_suppressed: args.show_suppressed,
            deep: args.deep,
            check_freshness: true,
        })
    }

    pub(super) fn for_hints() -> Self {
        Self {
            paths: Vec::new(),
            all: false,
            limit: 3,
            min_confidence: ReuseConfidence::Low,
            explain: false,
            show_suppressed: false,
            deep: false,
            check_freshness: false,
        }
    }
}
