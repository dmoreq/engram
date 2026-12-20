//! Typed view models for the native terminal dashboard.

use std::collections::BTreeMap;
use std::sync::Arc;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DataError {
    pub source: String,
    pub stage: String,
    pub message: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TimeWindow {
    Hours24,
    #[default]
    Days7,
    Days30,
    All,
}

impl TimeWindow {
    pub fn label(self) -> &'static str {
        match self {
            Self::Hours24 => "24h",
            Self::Days7 => "7d",
            Self::Days30 => "30d",
            Self::All => "All",
        }
    }

    pub fn duration_secs(self) -> Option<f64> {
        match self {
            Self::Hours24 => Some(24.0 * 3600.0),
            Self::Days7 => Some(7.0 * 86_400.0),
            Self::Days30 => Some(30.0 * 86_400.0),
            Self::All => None,
        }
    }

    pub fn next(self) -> Self {
        match self {
            Self::Hours24 => Self::Days7,
            Self::Days7 => Self::Days30,
            Self::Days30 => Self::All,
            Self::All => Self::Hours24,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SurfaceFilter {
    #[default]
    All,
    Cli,
    Mcp,
}

impl SurfaceFilter {
    pub fn label(self) -> &'static str {
        match self {
            Self::All => "All",
            Self::Cli => "cli",
            Self::Mcp => "mcp",
        }
    }

    pub fn next(self) -> Self {
        match self {
            Self::All => Self::Cli,
            Self::Cli => Self::Mcp,
            Self::Mcp => Self::All,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum HistMetric {
    #[default]
    Calls,
    SavedTokens,
}

impl HistMetric {
    pub fn label(self) -> &'static str {
        match self {
            Self::Calls => "Calls",
            Self::SavedTokens => "Saved",
        }
    }

    pub fn toggle(self) -> Self {
        match self {
            Self::Calls => Self::SavedTokens,
            Self::SavedTokens => Self::Calls,
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct AnalyticsFilter {
    pub window: TimeWindow,
    pub repo: Option<String>,
    pub agent: Option<String>,
    pub surface: SurfaceFilter,
}

#[derive(Debug, Clone)]
pub struct ArchFindingRow {
    pub category: String,
    pub target: String,
    pub metric: String,
    pub summary: String,
    pub detail: String,
}

#[derive(Debug, Clone, Default)]
pub struct ArchSnapshot {
    pub prod_files: usize,
    pub cycle_count: usize,
    pub hotspot_count: usize,
    pub hub_count: usize,
    pub unstable_count: usize,
    pub slim_count: usize,
    pub potential_cut_loc: i64,
    pub rows: Vec<ArchFindingRow>,
}

#[derive(Debug, Clone, Default)]
pub struct DashboardSnapshot {
    pub summary: SummaryData,
    pub reuse: ReuseData,
    pub memories: MemoriesData,
    pub arch: Option<ArchSnapshot>,
    pub engine: Option<super::engine::EngineHealth>,
    pub(crate) rollups: Vec<crate::journal::rollup::RollupBucket>,
    pub(crate) entries: Arc<Vec<crate::journal::UsageEntry>>,
}

#[derive(Debug, Clone)]
pub struct SummaryData {
    pub total_calls: usize,
    pub error_count: usize,
    pub miss_count: usize,
    pub stale_count: usize,
    pub truncated_count: usize,
    pub reliability_pct: f64,
    pub miss_rate_pct: f64,
    pub stale_rate_pct: f64,
    pub p50_ms: Option<f64>,
    pub p95_ms: Option<f64>,
    pub avg_ms: Option<f64>,
    pub saved_tokens: usize,
    pub saved_dollars: f64,
    pub cache_weighted_dollars_low: f64,
    pub cache_weighted_dollars_high: f64,
    pub graph_reliability_pct: f64,
    pub session_count: usize,
    pub memory_session_count: usize,
    pub session_recall_pct: f64,
    pub tool_aggs: BTreeMap<String, ToolAggRow>,
    pub repo_aggs: BTreeMap<String, RepoAggRow>,
    pub agent_aggs: BTreeMap<String, RepoAggRow>,
    pub recent_graph_queries: Vec<RecentQueryRow>,
}

impl Default for SummaryData {
    fn default() -> Self {
        Self {
            total_calls: 0,
            error_count: 0,
            miss_count: 0,
            stale_count: 0,
            truncated_count: 0,
            reliability_pct: 100.0,
            miss_rate_pct: 0.0,
            stale_rate_pct: 0.0,
            p50_ms: None,
            p95_ms: None,
            avg_ms: None,
            saved_tokens: 0,
            saved_dollars: 0.0,
            cache_weighted_dollars_low: 0.0,
            cache_weighted_dollars_high: 0.0,
            graph_reliability_pct: 100.0,
            session_count: 0,
            memory_session_count: 0,
            session_recall_pct: 0.0,
            tool_aggs: BTreeMap::new(),
            repo_aggs: BTreeMap::new(),
            agent_aggs: BTreeMap::new(),
            recent_graph_queries: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct DeltaMetric {
    pub current: f64,
    pub previous: Option<f64>,
    pub prev_base: usize,
}

#[derive(Debug, Clone, Default)]
pub struct PeriodDeltas {
    pub calls: DeltaMetric,
    pub reliability_pp: DeltaMetric,
    pub p95_ms: DeltaMetric,
    pub saved_tokens: DeltaMetric,
    pub stale_pp: DeltaMetric,
}

#[derive(Debug, Clone, Default)]
pub struct TimeBucket {
    pub label: String,
    pub calls: usize,
    pub saved_tokens: usize,
    pub incomplete: bool,
}

#[derive(Debug, Clone)]
pub struct PillarRow {
    pub pillar: &'static str,
    pub calls: usize,
    pub saved_tokens: usize,
    pub share_pct: f64,
    pub dollars: f64,
}

#[derive(Debug, Clone, Default)]
pub struct OutcomeFunnel {
    pub ok: usize,
    pub empty_miss: usize,
    pub usage_ambig: usize,
    pub engine_err: usize,
    pub stale: usize,
    pub truncated: usize,
    pub cli_calls: usize,
    pub mcp_calls: usize,
}

#[derive(Debug, Clone)]
pub struct AnomalyRow {
    pub severity: &'static str,
    pub signal: String,
    pub action: String,
}

#[derive(Debug, Clone, Default)]
pub struct AnalyticsView {
    pub summary: SummaryData,
    pub deltas: PeriodDeltas,
    pub buckets: Vec<TimeBucket>,
    pub pillars: Vec<PillarRow>,
    pub funnel: OutcomeFunnel,
    pub anomalies: Vec<AnomalyRow>,
}

#[derive(Debug, Clone)]
pub struct ToolAggRow {
    pub calls: usize,
    pub errors: usize,
    pub misses: usize,
    pub stale: usize,
    pub miss_rate_pct: f64,
    pub stale_rate_pct: f64,
    pub p50: Option<f64>,
    pub p95: Option<f64>,
    pub saved_tokens: usize,
    /// Items returned by successful calls (cards, callers, notes).
    pub items: usize,
}

#[derive(Debug, Clone)]
pub struct RepoAggRow {
    pub display: String,
    pub calls: usize,
    pub errors: usize,
    pub misses: usize,
    pub stale: usize,
    pub reliability_pct: f64,
    pub miss_rate_pct: f64,
    pub stale_rate_pct: f64,
    pub share_pct: f64,
    pub saved_tokens: usize,
    pub search_hit_rate_pct: Option<f64>,
    pub memory_read_hit_rate_pct: Option<f64>,
}

#[derive(Debug, Clone)]
pub struct RecentQueryRow {
    pub tool: String,
    pub repo: String,
    pub repo_name: String,
    pub repo_main: Option<String>,
    pub repo_main_name: Option<String>,
    pub shown: usize,
    pub latency_ms: Option<f64>,
    pub exit_code: i64,
}

#[derive(Debug, Clone, Default)]
pub struct ReuseData {
    pub candidates: Vec<ReuseCandidateRow>,
    pub summary: ReuseSummary,
    pub prewrite_searches: Vec<PrewriteSearchRow>,
}

#[derive(Debug, Clone, Default)]
pub struct JudgeSummary {
    pub runs: usize,
    pub reviewed: usize,
    pub rejected: usize,
    pub failed: usize,
    pub rejected_loc: usize,
}

#[derive(Debug, Clone, Default)]
pub struct ReuseSummary {
    pub total_candidates: usize,
    pub preventable_loc: i64,
    pub prewrite_count: usize,
    pub judge: JudgeSummary,
    pub avg_callers: f64,
    pub detector_counts: BTreeMap<String, usize>,
    pub confidence_counts: BTreeMap<String, usize>,
    pub cache_hit: bool,
    pub errors: Vec<DataError>,
}

#[derive(Debug, Clone)]
pub struct ReuseCandidateRow {
    pub repo: String,
    pub repo_path: String,
    pub detector: String,
    pub symbol: String,
    pub canonical: String,
    pub canonical_callers: i64,
    pub overlap_pct: Option<u64>,
    pub confidence: String,
    pub loc_saving: i64,
    pub reuse_count: usize,
}

#[derive(Debug, Clone)]
pub struct PrewriteSearchRow {
    pub repo: Option<String>,
    pub repo_name: String,
    pub tool: String,
    pub terms: String,
    pub shown: usize,
    pub latency_ms: Option<f64>,
}

#[derive(Debug, Clone, Default)]
pub struct MemoriesData {
    pub notes: Vec<MemoryNoteRow>,
    pub errors: Vec<DataError>,
}

#[derive(Debug, Clone)]
pub struct MemoryNoteRow {
    pub store: String,
    pub repo_path: Option<String>,
    pub key: String,
    pub rev: i64,
    pub kind: String,
    pub body: String,
    pub tags: Vec<String>,
    pub refs: Vec<String>,
    pub recall_count: usize,
    pub created_at: i64,
    pub updated_at: i64,
    pub anchored_at: i64,
}
