//! Typed view models for the native terminal dashboard.

use std::collections::BTreeMap;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DataError {
    pub source: String,
    pub stage: String,
    pub message: String,
}

#[derive(Debug, Clone, Default)]
pub struct DashboardSnapshot {
    pub summary: SummaryData,
    pub reuse: ReuseData,
    pub memories: MemoriesData,
}

#[derive(Debug, Clone)]
pub struct SummaryData {
    pub total_calls: usize,
    pub error_count: usize,
    pub reliability_pct: f64,
    pub p50_ms: Option<f64>,
    pub p95_ms: Option<f64>,
    pub avg_ms: Option<f64>,
    pub saved_tokens: usize,
    pub saved_dollars: f64,
    pub cache_weighted_dollars_low: f64,
    pub cache_weighted_dollars_high: f64,
    pub graph_calls: usize,
    pub graph_errors: usize,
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
            reliability_pct: 100.0,
            p50_ms: None,
            p95_ms: None,
            avg_ms: None,
            saved_tokens: 0,
            saved_dollars: 0.0,
            cache_weighted_dollars_low: 0.0,
            cache_weighted_dollars_high: 0.0,
            graph_calls: 0,
            graph_errors: 0,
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

#[derive(Debug, Clone)]
pub struct ToolAggRow {
    pub calls: usize,
    pub errors: usize,
    pub p50: Option<f64>,
    pub p95: Option<f64>,
    pub saved_tokens: usize,
}

#[derive(Debug, Clone)]
pub struct RepoAggRow {
    pub display: String,
    pub calls: usize,
    pub errors: usize,
    pub reliability_pct: f64,
    pub saved_tokens: usize,
    pub search_calls: usize,
    pub search_hit_rate_pct: Option<f64>,
    pub memory_reads: usize,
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
}

#[derive(Debug, Clone, Default)]
pub struct ReuseSummary {
    pub total_candidates: usize,
    pub preventable_loc: i64,
    pub prewrite_count: usize,
    pub judge: JudgeSummary,
    pub avg_callers: f64,
    pub detector_counts: BTreeMap<String, usize>,
    pub cache_hit: bool,
    pub degraded: bool,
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
    pub degraded: bool,
    pub errors: Vec<DataError>,
}

#[derive(Debug, Clone)]
pub struct MemoryNoteRow {
    pub store: String,
    pub repo_path: Option<String>,
    pub key: String,
    pub rev: i64,
    pub kind: String,
    pub scope: String,
    pub body: String,
    pub tags: Vec<String>,
    pub refs: Vec<String>,
    pub recall_count: usize,
}
