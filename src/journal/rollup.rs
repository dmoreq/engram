//! Pure compaction & merge engine for `usage.rollup.jsonl` (`1h` and `1d` buckets).
//! Zero filesystem writes live here — callers persist via `journal::atomic_write_file`.

use std::collections::BTreeMap;
use std::fs::File;
use std::io::{BufRead, BufReader, Read};
use std::path::Path;

use serde::{Deserialize, Serialize};

use super::entry::{UsageEntry, MAX_LINE_BYTES};

pub(crate) const RAW_RETENTION_SECS: i64 = 7 * 86_400;
pub(crate) const HOURLY_RETENTION_SECS: i64 = 30 * 86_400;
pub(crate) const DAILY_RETENTION_SECS: i64 = 365 * 86_400;
pub(crate) const MAX_ROLLUP_BYTES: usize = 1_572_864; // 1.5 MiB

pub(crate) const LAT_BINS_MS: [f64; 16] = [
    0.5,
    1.0,
    2.0,
    4.0,
    8.0,
    16.0,
    32.0,
    64.0,
    125.0,
    250.0,
    500.0,
    1000.0,
    2000.0,
    5000.0,
    15000.0,
    f64::INFINITY,
];

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct RollupBucket {
    pub(crate) v: u8,
    pub(crate) gran: String,
    pub(crate) ts: i64,
    pub(crate) repo: String,
    pub(crate) tool: String,
    pub(crate) calls: u64,
    pub(crate) ok: u64,
    pub(crate) miss: u64,
    pub(crate) err: u64,
    pub(crate) dup: u64,
    pub(crate) stale: u64,
    pub(crate) trunc: u64,
    pub(crate) out_bytes: u64,
    pub(crate) src_bytes: u64,
    pub(crate) saved_tok: u64,
    pub(crate) net_saved_tok: u64,
    pub(crate) lat_sum_us: u64,
    pub(crate) lat_hist: [u64; 16],
    pub(crate) judge_rev: u64,
    pub(crate) judge_rej: u64,
    pub(crate) judge_fail: u64,
    pub(crate) mem_hits: u64,
}

impl RollupBucket {
    pub(crate) fn new(gran: &str, ts: i64, repo: String, tool: String) -> Self {
        Self {
            v: super::USAGE_LOG_VERSION,
            gran: gran.to_string(),
            ts,
            repo,
            tool,
            ..Self::default()
        }
    }

    pub(crate) fn fold_entry(&mut self, e: &UsageEntry, saved_tok: u64, net_saved_tok: u64) {
        self.calls += 1;
        match e.exit_code {
            0 => self.ok += 1,
            1 => self.miss += 1,
            _ => self.err += 1,
        }
        if e.dup {
            self.dup += 1;
        }
        if e.stale {
            self.stale += 1;
        }
        if e.truncated {
            self.trunc += 1;
        }
        self.out_bytes += e.output_bytes.unwrap_or(0) as u64;
        self.src_bytes += e.src_bytes;
        self.saved_tok += saved_tok;
        self.net_saved_tok += net_saved_tok;
        let lat_us = e.latency_us.unwrap_or(0.0).max(0.0);
        self.lat_sum_us += lat_us as u64;
        self.lat_hist[lat_bin(lat_us / 1000.0)] += 1;
        if let Some(j) = &e.judge {
            self.judge_rev += j.reviewed as u64;
            self.judge_rej += j.rejected as u64;
            self.judge_fail += j.failed as u64;
        }
        if e.exit_code == 0 {
            self.mem_hits += e.mem_keys.len() as u64;
        }
    }

    pub(crate) fn merge_from(&mut self, other: &RollupBucket) {
        self.calls += other.calls;
        self.ok += other.ok;
        self.miss += other.miss;
        self.err += other.err;
        self.dup += other.dup;
        self.stale += other.stale;
        self.trunc += other.trunc;
        self.out_bytes += other.out_bytes;
        self.src_bytes += other.src_bytes;
        self.saved_tok += other.saved_tok;
        self.net_saved_tok += other.net_saved_tok;
        self.lat_sum_us += other.lat_sum_us;
        for (dst, src) in self.lat_hist.iter_mut().zip(other.lat_hist.iter()) {
            *dst += *src;
        }
        self.judge_rev += other.judge_rev;
        self.judge_rej += other.judge_rej;
        self.judge_fail += other.judge_fail;
        self.mem_hits += other.mem_hits;
    }
}

pub(crate) fn lat_bin(latency_ms: f64) -> usize {
    for (idx, bound) in LAT_BINS_MS.iter().enumerate() {
        if latency_ms <= *bound {
            return idx;
        }
    }
    15
}

#[allow(dead_code)]
pub(crate) fn percentile_ms(hist: &[u64; 16], p: f64) -> f64 {
    let total: u64 = hist.iter().sum();
    if total == 0 {
        return 0.0;
    }
    let target = (total as f64 * p).ceil().max(1.0) as u64;
    let mut seen = 0u64;
    let mut prev_bound = 0.0;
    for (idx, &count) in hist.iter().enumerate() {
        seen += count;
        let upper = if LAT_BINS_MS[idx].is_finite() {
            LAT_BINS_MS[idx]
        } else {
            prev_bound * 1.5
        };
        if seen >= target {
            return ((prev_bound + upper) * 0.5 * 10.0).round() / 10.0;
        }
        prev_bound = upper;
    }
    0.0
}

pub(crate) fn read_rollups(path: &Path) -> Vec<RollupBucket> {
    let Ok(meta) = std::fs::symlink_metadata(path) else {
        return Vec::new();
    };
    if !meta.is_file() {
        return Vec::new();
    }
    let Ok(file) = File::open(path) else {
        return Vec::new();
    };
    let mut reader = BufReader::new(file);
    let mut buf = Vec::new();
    let mut out = Vec::new();
    loop {
        buf.clear();
        let Ok(n) = (&mut reader)
            .take((MAX_LINE_BYTES + 1) as u64)
            .read_until(b'\n', &mut buf)
        else {
            break;
        };
        if n == 0 {
            break;
        }
        if n > MAX_LINE_BYTES {
            continue;
        }
        if let Ok(b) = serde_json::from_slice::<RollupBucket>(&buf) {
            if b.v == super::USAGE_LOG_VERSION {
                out.push(b);
            }
        }
    }
    out
}

/// Compact raw entries older than 7d (or overflowing `max_raw_bytes`) into
/// `1h` (`<= 30d`) and `1d` (`<= 365d`) buckets, enforcing `MAX_ROLLUP_BYTES`.
pub(crate) fn compact_entries(
    now_secs: i64,
    existing_rollups: Vec<RollupBucket>,
    raw_lines: Vec<(i64, String)>,
    max_raw_bytes: usize,
) -> (Vec<RollupBucket>, Vec<String>) {
    let mut map: BTreeMap<(String, i64, String, String), RollupBucket> = BTreeMap::new();
    let min_daily = now_secs - DAILY_RETENTION_SECS;
    let min_hourly = now_secs - HOURLY_RETENTION_SECS;
    let min_raw = now_secs - RAW_RETENTION_SECS;

    for b in existing_rollups {
        if b.ts < min_daily {
            continue;
        }
        let (gran, ts) = if b.gran == "1h" && b.ts < min_hourly {
            ("1d".to_string(), b.ts.div_euclid(86_400) * 86_400)
        } else {
            (b.gran.clone(), b.ts)
        };
        let key = (gran.clone(), ts, b.repo.clone(), b.tool.clone());
        map.entry(key)
            .or_insert_with(|| RollupBucket::new(&gran, ts, b.repo.clone(), b.tool.clone()))
            .merge_from(&b);
    }

    let mut kept_raw: Vec<(i64, String)> = Vec::with_capacity(raw_lines.len());
    let mut fold_list: Vec<String> = Vec::new();
    for (ts, line) in raw_lines {
        if ts < min_raw {
            fold_list.push(line);
        } else {
            kept_raw.push((ts, line));
        }
    }

    let mut raw_bytes: usize = kept_raw.iter().map(|(_, l)| l.len() + 1).sum();
    let mut idx = 0usize;
    while raw_bytes > max_raw_bytes && idx < kept_raw.len() {
        raw_bytes = raw_bytes.saturating_sub(kept_raw[idx].1.len() + 1);
        fold_list.push(kept_raw[idx].1.clone());
        idx += 1;
    }
    let remaining_raw: Vec<String> = kept_raw.into_iter().skip(idx).map(|(_, l)| l).collect();

    for line in fold_list {
        let Ok(entry) = serde_json::from_str::<UsageEntry>(&line) else {
            continue;
        };
        let ts = entry.ts.map(|v| v as i64).unwrap_or(now_secs);
        if ts < min_daily {
            continue;
        }
        let (gran, bucket_ts) = if ts >= min_hourly {
            ("1h", ts.div_euclid(3600) * 3600)
        } else {
            ("1d", ts.div_euclid(86_400) * 86_400)
        };
        let repo = entry.repo.clone().unwrap_or_default();
        let tool = entry.tool.clone();
        let shown = entry.shown.unwrap_or(entry.result_count).max(0) as usize;
        let noop_build = tool == "build" && entry.mode.as_deref() == Some("noop");
        let saved = if entry.exit_code == 0 && !noop_build {
            super::estimated_tokens_saved(&tool, shown, entry.result_count.max(0) as usize, 1)
                as u64
        } else {
            0
        };
        let net_saved = entry.net_saved_tokens.unwrap_or_else(|| {
            if entry.exit_code == 0 {
                super::net_tokens_saved(
                    &tool,
                    shown,
                    entry.result_count.max(0) as usize,
                    entry.output_bytes.unwrap_or(0),
                    entry.dup,
                    noop_build,
                ) as u64
            } else {
                0
            }
        });
        let key = (gran.to_string(), bucket_ts, repo.clone(), tool.clone());
        map.entry(key)
            .or_insert_with(|| RollupBucket::new(gran, bucket_ts, repo, tool))
            .fold_entry(&entry, saved, net_saved);
    }

    let mut buckets: Vec<RollupBucket> = map.into_values().collect();
    buckets.sort_by(|a, b| a.ts.cmp(&b.ts).then_with(|| a.gran.cmp(&b.gran)));
    while serialize_rollups(&buckets).len() > MAX_ROLLUP_BYTES && !buckets.is_empty() {
        buckets.remove(0);
    }
    (buckets, remaining_raw)
}

pub(crate) fn serialize_rollups(buckets: &[RollupBucket]) -> Vec<u8> {
    let mut out = Vec::new();
    for b in buckets {
        if let Ok(line) = serde_json::to_string(b) {
            out.extend_from_slice(line.as_bytes());
            out.push(b'\n');
        }
    }
    out
}
