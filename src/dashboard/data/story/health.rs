//! Priority-sorted actionable health queue (`Do` / `Could do` / `Fine`).

use std::collections::HashMap;

use crate::dashboard::data::engine::{EngineHealth, MEMORY_DB_CAP_BYTES};
use crate::dashboard::data::story::chapters::entry_arg;
use crate::dashboard::data::story::memory_index::AnchorIssue;
use crate::dashboard::data::types::{
    AnalyticsView, ArchFindingRow, ArchSnapshot, ReuseCandidateRow, ReuseData,
};
use crate::error::ExitClass;
use crate::journal::UsageEntry;

#[derive(Debug, Clone)]
pub enum HealthDetail {
    Arch(Vec<ArchFindingRow>),
    Reuse(Vec<ReuseCandidateRow>),
    Diagnostic { title: String, lines: Vec<String> },
}

#[derive(Debug, Clone)]
pub enum HealthAction {
    RunBuild,
    JumpReplayMiss { tool: String },
    JumpMemoryLost,
    OpenDrawer(HealthDetail),
    None,
}

#[derive(Debug, Clone)]
pub struct HealthItem {
    pub is_warn: bool,
    pub is_error: bool,
    pub text: String,
    pub sub: Option<String>,
    pub action_key: &'static str,
    pub action_label: String,
    pub action: HealthAction,
    pub embed_progress: Option<Vec<(String, usize, usize)>>,
}

#[derive(Debug, Clone, Default)]
pub struct HealthData {
    pub do_items: Vec<HealthItem>,
    pub could_do_items: Vec<HealthItem>,
    pub fine_reliability_pct: f64,
    pub fine_p95_ms: Option<f64>,
    pub fine_schema_errors: usize,
    pub fine_memory_db_bytes: u64,
    pub fine_memory_db_cap_bytes: u64,
    pub check_count: usize,
    pub no_index: bool,
}

fn top_missed_names(entries: &[UsageEntry], tool: &str) -> Vec<String> {
    let mut counts: HashMap<String, usize> = HashMap::new();
    for e in entries {
        if e.tool == tool && ExitClass::of(e.exit_code) == ExitClass::Empty {
            let arg = entry_arg(e);
            if !arg.is_empty() {
                *counts.entry(arg).or_default() += 1;
            }
        }
    }
    let mut list: Vec<(String, usize)> = counts.into_iter().collect();
    list.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    list.into_iter().take(3).map(|(k, _)| k).collect()
}

pub(crate) fn build_health(
    analytics: &AnalyticsView,
    engine: Option<&EngineHealth>,
    arch: Option<&ArchSnapshot>,
    reuse: &ReuseData,
    anchors: &[AnchorIssue],
    entries: &[UsageEntry],
) -> HealthData {
    let mut do_items = Vec::new();
    let mut could_do_items = Vec::new();

    let no_index = engine.is_none_or(|e| !e.index_exists);
    if no_index {
        do_items.push(HealthItem {
            is_warn: true,
            is_error: false,
            text: "No index here yet.".to_string(),
            sub: None,
            action_key: "b",
            action_label: "eg build".to_string(),
            action: HealthAction::RunBuild,
            embed_progress: None,
        });
    } else if let Some(eng) = engine {
        if eng.schema_skew || eng.index_corrupt {
            do_items.push(HealthItem {
                is_warn: true,
                is_error: true,
                text: if eng.schema_skew {
                    "Index schema mismatch (exit 5)".to_string()
                } else {
                    "Index database unreadable".to_string()
                },
                sub: None,
                action_key: "b",
                action_label: "eg build".to_string(),
                action: HealthAction::RunBuild,
                embed_progress: None,
            });
        } else if eng.stale_files > 0 {
            let stale_pct = analytics.summary.stale_rate_pct.round() as usize;
            let text = if stale_pct > 0 {
                format!(
                    "Index stale: {} files; {}% of calls returned stale results",
                    eng.stale_files, stale_pct
                )
            } else {
                format!(
                    "Index stale: {} files changed since last build",
                    eng.stale_files
                )
            };
            let sub = if eng.stale_file_samples.is_empty() {
                None
            } else {
                let extra = eng.stale_files.saturating_sub(eng.stale_file_samples.len());
                if extra > 0 {
                    Some(format!(
                        "{}, +{extra} files",
                        eng.stale_file_samples.join(", ")
                    ))
                } else {
                    Some(eng.stale_file_samples.join(", "))
                }
            };
            do_items.push(HealthItem {
                is_warn: true,
                is_error: false,
                text,
                sub,
                action_key: "b",
                action_label: "eg build".to_string(),
                action: HealthAction::RunBuild,
                embed_progress: None,
            });
        }
    }

    // Add anomalies from existing engine (skip stale if already covered above).
    let already_stale = do_items
        .iter()
        .any(|i| matches!(i.action, HealthAction::RunBuild));
    for anom in &analytics.anomalies {
        if already_stale && anom.signal.contains("stale") {
            continue;
        }
        let is_error = anom.severity == "ERR";
        let miss_tool = anom
            .signal
            .contains(" miss ")
            .then(|| {
                anom.signal
                    .split_whitespace()
                    .next()
                    .unwrap_or("")
                    .to_string()
            })
            .filter(|t| !t.is_empty());
        let (sub, action_key, action_label, action) = if let Some(tool) = miss_tool {
            let missed = top_missed_names(entries, &tool);
            let sub = (!missed.is_empty()).then(|| format!("missed: {}", missed.join(", ")));
            (
                sub,
                "Enter",
                "misses".to_string(),
                HealthAction::JumpReplayMiss { tool },
            )
        } else if anom.signal.contains("schema skew") {
            (None, "b", "eg build".to_string(), HealthAction::RunBuild)
        } else {
            (
                None,
                "Enter",
                "detail".to_string(),
                HealthAction::OpenDrawer(HealthDetail::Diagnostic {
                    title: anom.signal.clone(),
                    lines: vec![format!("suggested action: {}", anom.action)],
                }),
            )
        };
        do_items.push(HealthItem {
            is_warn: true,
            is_error,
            text: anom.signal.clone(),
            sub,
            action_key,
            action_label,
            action,
            embed_progress: None,
        });
    }

    if !anchors.is_empty() {
        do_items.push(HealthItem {
            is_warn: true,
            is_error: false,
            text: format!("{} notes lost their anchor", anchors.len()),
            sub: None,
            action_key: "Enter",
            action_label: "open note".to_string(),
            action: HealthAction::JumpMemoryLost,
            embed_progress: None,
        });
    }

    // Hide Arch and Reuse items when no index exists.
    if !no_index {
        if let Some(a) = arch {
            if a.cycle_count > 0 {
                could_do_items.push(HealthItem {
                    is_warn: false,
                    is_error: false,
                    text: format!("{} module cycles", a.cycle_count),
                    sub: None,
                    action_key: "Enter",
                    action_label: "arch".to_string(),
                    action: HealthAction::OpenDrawer(HealthDetail::Arch(a.rows.clone())),
                    embed_progress: None,
                });
            }
        }
        let high_overlap: Vec<_> = reuse
            .candidates
            .iter()
            .filter(|c| c.overlap_pct.unwrap_or(0) >= 80)
            .cloned()
            .collect();
        if !high_overlap.is_empty() {
            let cut: i64 = high_overlap.iter().map(|c| c.loc_saving.max(0)).sum();
            could_do_items.push(HealthItem {
                is_warn: false,
                is_error: false,
                text: format!(
                    "{} similar functions (overlap >= 80%), ~{} LOC reducible",
                    high_overlap.len(),
                    cut
                ),
                sub: None,
                action_key: "Enter",
                action_label: "reuse".to_string(),
                action: HealthAction::OpenDrawer(HealthDetail::Reuse(high_overlap)),
                embed_progress: None,
            });
        }
        if let Some(eng) = engine {
            let incomplete: Vec<_> = eng
                .embed_by_lang
                .iter()
                .filter(|(_, emb, elig)| *elig > 0 && emb < elig)
                .cloned()
                .collect();
            if !incomplete.is_empty() {
                could_do_items.push(HealthItem {
                    is_warn: false,
                    is_error: false,
                    text: "Meaning search indexing".to_string(),
                    sub: None,
                    action_key: "",
                    action_label: String::new(),
                    action: HealthAction::None,
                    embed_progress: Some(incomplete),
                });
            }
        }
    }

    let check_count = do_items.len();
    HealthData {
        do_items,
        could_do_items,
        fine_reliability_pct: analytics.summary.reliability_pct,
        fine_p95_ms: analytics.summary.p95_ms,
        fine_schema_errors: engine.map_or(0, |e| e.schema_errors),
        fine_memory_db_bytes: engine.map_or(0, |e| e.memory_db_bytes),
        fine_memory_db_cap_bytes: MEMORY_DB_CAP_BYTES,
        check_count,
        no_index,
    }
}
