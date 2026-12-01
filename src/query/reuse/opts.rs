//! Validated scan options shared by CLI, MCP, dashboard, and build hints.

use super::*;

pub(crate) struct ReuseOpts {
    pub(super) mode: ReuseMode,
    pub(super) paths: Vec<String>,
    pub(super) proposal_signature: Option<String>,
    pub(super) proposed_callees: Vec<String>,
    pub(super) limit: usize,
    pub(super) min_confidence: ReuseConfidence,
    pub(super) explain: bool,
    pub(super) show_suppressed: bool,
    pub(super) judge: bool,
    pub(super) freshness_mode: FreshnessMode,
}

impl ReuseOpts {
    pub(super) fn new(
        paths: Vec<String>,
        limit: usize,
        min_confidence: ReuseConfidence,
        explain: bool,
    ) -> Result<Self> {
        // 0 is the count-only convention: summary totals, empty payload.
        if limit > 100 {
            return Err(EgError::Usage("limit must be 0..=100".to_string()));
        }
        Ok(Self {
            mode: ReuseMode::Scan,
            paths,
            proposal_signature: None,
            proposed_callees: Vec::new(),
            limit,
            min_confidence,
            explain,
            show_suppressed: false,
            judge: false,
            freshness_mode: FreshnessMode::Full,
        })
    }

    pub(super) fn new_proposal(
        signature: String,
        callees: Vec<String>,
        limit: usize,
        min_confidence: ReuseConfidence,
        explain: bool,
    ) -> Result<Self> {
        // 0 is the count-only convention: summary totals, empty payload.
        if limit > 100 {
            return Err(EgError::Usage("limit must be 0..=100".to_string()));
        }
        if signature.trim().is_empty() {
            return Err(EgError::Usage("propose must be non-empty".to_string()));
        }
        Ok(Self {
            mode: ReuseMode::Propose,
            paths: Vec::new(),
            proposal_signature: Some(signature),
            proposed_callees: callees,
            limit,
            min_confidence,
            explain,
            show_suppressed: false,
            judge: false,
            freshness_mode: FreshnessMode::Full,
        })
    }

    pub(super) fn from_run_args(args: ReuseRunArgs) -> Result<Self> {
        Ok(
            Self::new(args.paths, args.limit, args.min_confidence, args.explain)?
                .with_show_suppressed(args.show_suppressed)
                .with_judge(args.judge),
        )
    }

    pub(super) fn from_proposal_args(args: ProposalRunArgs) -> Result<Self> {
        Ok(Self::new_proposal(
            args.signature,
            args.callees,
            args.limit,
            args.min_confidence,
            args.explain,
        )?
        .with_show_suppressed(args.show_suppressed)
        .with_judge(args.judge))
    }

    pub(super) fn for_hints() -> Self {
        Self {
            mode: ReuseMode::Scan,
            paths: Vec::new(),
            proposal_signature: None,
            proposed_callees: Vec::new(),
            limit: 3,
            min_confidence: ReuseConfidence::Low,
            explain: false,
            show_suppressed: false,
            judge: false,
            freshness_mode: FreshnessMode::Skip,
        }
    }

    pub(super) fn with_show_suppressed(mut self, show: bool) -> Self {
        self.show_suppressed = show;
        self
    }

    pub(super) fn with_judge(mut self, enabled: bool) -> Self {
        self.judge = enabled;
        self
    }
}
