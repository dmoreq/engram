//! Validated scan options shared by CLI, MCP, and build hints.

use super::*;

pub(crate) struct ReuseOpts {
    pub(super) mode: ReuseMode,
    pub(super) paths: Vec<String>,
    pub(super) limit: usize,
    pub(super) min_confidence: ReuseConfidence,
    pub(super) explain: bool,
    pub(super) show_suppressed: bool,
    pub(super) judge: bool,
    pub(super) freshness_mode: FreshnessMode,
}

impl Default for ReuseOpts {
    fn default() -> Self {
        Self {
            mode: ReuseMode::Scan,
            paths: Vec::new(),
            limit: 3,
            min_confidence: ReuseConfidence::Low,
            explain: false,
            show_suppressed: false,
            judge: false,
            freshness_mode: FreshnessMode::Full,
        }
    }
}

impl ReuseOpts {
    pub(super) fn from_run_args(args: ReuseRunArgs) -> Result<Self> {
        if args.limit > 100 {
            return Err(EgError::Usage("limit must be 0..=100".to_string()));
        }
        Ok(Self {
            mode: ReuseMode::Scan,
            paths: args.paths,
            limit: args.limit,
            min_confidence: args.min_confidence,
            explain: args.explain,
            show_suppressed: args.show_suppressed,
            judge: args.judge,
            freshness_mode: FreshnessMode::Full,
        })
    }

    pub(super) fn for_hints() -> Self {
        Self {
            freshness_mode: FreshnessMode::Skip,
            ..Self::default()
        }
    }
}
