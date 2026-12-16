//! Per-tool, per-repo, per-agent, and per-pillar aggregation rows for the analytics fold.

use std::collections::{BTreeMap, HashMap};

use crate::dashboard::data::types::*;
use crate::error::ExitClass;
use crate::journal::{percentiles_ms, PRICE_PER_TOKEN};

#[derive(Default)]
pub(super) struct AggCounter {
    pub(super) display: String,
    calls: usize,
    errors: usize,
    misses: usize,
    stale: usize,
    latencies_ms: Vec<f64>,
    saved_tokens: usize,
    items: usize,
    search_calls: usize,
    search_hits: usize,
    memory_reads: usize,
    memory_read_hits: usize,
}

impl AggCounter {
    pub(super) fn record(
        &mut self,
        tool: &str,
        shown: usize,
        class: ExitClass,
        stale: bool,
        lat_ms: Option<f64>,
        saved: usize,
    ) {
        self.calls += 1;
        if stale {
            self.stale += 1;
        }
        match class {
            ExitClass::Error => self.errors += 1,
            ExitClass::Empty => self.misses += 1,
            ExitClass::Ambiguous => {}
            ExitClass::Ok => {
                self.saved_tokens += saved;
                self.items += shown;
            }
        }
        if let Some(ms) = lat_ms {
            self.latencies_ms.push(ms);
        }
        if tool == "search" {
            self.search_calls += 1;
            if shown > 0 {
                self.search_hits += 1;
            }
        }
        if matches!(tool, "mem_query" | "mem_get" | "mem_export") {
            self.memory_reads += 1;
            if shown > 0 {
                self.memory_read_hits += 1;
            }
        }
    }
}

pub(super) fn pct(num: usize, den: usize) -> f64 {
    if den > 0 {
        100.0 * num as f64 / den as f64
    } else {
        0.0
    }
}

pub(super) fn rel_pct(errors: usize, calls: usize) -> f64 {
    if calls > 0 {
        100.0 * calls.saturating_sub(errors) as f64 / calls as f64
    } else {
        100.0
    }
}

fn hit_rate(hits: usize, calls: usize) -> Option<f64> {
    (calls > 0).then(|| 100.0 * hits as f64 / calls as f64)
}

pub(super) fn tool_agg_rows(map: HashMap<String, AggCounter>) -> BTreeMap<String, ToolAggRow> {
    map.into_iter()
        .map(|(k, mut a)| {
            let (p50, p95, _) = percentiles_ms(&mut a.latencies_ms);
            let row = ToolAggRow {
                calls: a.calls,
                errors: a.errors,
                misses: a.misses,
                stale: a.stale,
                miss_rate_pct: pct(a.misses, a.calls),
                stale_rate_pct: pct(a.stale, a.calls),
                p50,
                p95,
                saved_tokens: a.saved_tokens,
                items: a.items,
            };
            (k, row)
        })
        .collect()
}

pub(super) fn repo_agg_rows(
    map: HashMap<String, AggCounter>,
    total: usize,
) -> BTreeMap<String, RepoAggRow> {
    map.into_iter()
        .map(|(k, r)| {
            let row = RepoAggRow {
                display: r.display,
                calls: r.calls,
                errors: r.errors,
                misses: r.misses,
                stale: r.stale,
                reliability_pct: rel_pct(r.errors, r.calls),
                miss_rate_pct: pct(r.misses, r.calls),
                stale_rate_pct: pct(r.stale, r.calls),
                share_pct: pct(r.calls, total),
                saved_tokens: r.saved_tokens,
                search_hit_rate_pct: hit_rate(r.search_hits, r.search_calls),
                memory_read_hit_rate_pct: hit_rate(r.memory_read_hits, r.memory_reads),
            };
            (k, row)
        })
        .collect()
}

pub(super) fn pillar_rows(
    map: HashMap<&'static str, (usize, usize)>,
    saved_total: usize,
) -> Vec<PillarRow> {
    let mut pillars: Vec<PillarRow> = map
        .into_iter()
        .filter(|(name, (_, tok))| *name != "Other" || *tok > 0)
        .map(|(pillar, (calls, saved_tokens))| PillarRow {
            pillar,
            calls,
            saved_tokens,
            share_pct: pct(saved_tokens, saved_total),
            dollars: saved_tokens as f64 * PRICE_PER_TOKEN,
        })
        .collect();
    pillars.sort_by(|a, b| {
        b.saved_tokens
            .cmp(&a.saved_tokens)
            .then(b.calls.cmp(&a.calls))
    });
    pillars
}
