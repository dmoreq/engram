//! Usage journal record schema, thread-local mutators, repository liveness,
//! and bounded single-pass JSONL log reader shared by CLI and dashboard.

use std::fs::File;
use std::io::{BufRead, BufReader, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::error::{EgError, Result};

pub(crate) const MAX_LINE_BYTES: usize = 256 * 1024;

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct ReuseJournalCounts {
    pub provisional: usize,
    pub low: usize,
    pub medium: usize,
    pub high: usize,
    pub suppressed: usize,
    pub guarded_out: usize,
    pub below_threshold: usize,
    pub omitted: usize,
    pub capped: usize,
    pub truncated: bool,
}

#[derive(Debug, Clone, Copy, Serialize)]
pub struct ReuseFreshness {
    pub state: &'static str,
    pub changed_files: usize,
    pub checked_files: usize,
    pub unknown_count: usize,
    pub unknown_reason: Option<&'static str>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub(crate) struct FreshnessField {
    pub(crate) state: Option<String>,
    pub(crate) unknown_count: usize,
}

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct JudgeJournalCounts {
    pub reviewed: usize,
    pub rejected: usize,
    pub failed: usize,
    pub rejected_loc: usize,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub(crate) struct UsageEntry {
    pub(crate) tool: String,
    #[serde(default)]
    pub(crate) surface: Option<String>,
    #[serde(default = "unknown_outcome")]
    pub(crate) outcome: String,
    #[serde(default)]
    pub(crate) exit_code: i64,
    #[serde(default)]
    pub(crate) result_count: i64,
    #[serde(default)]
    pub(crate) shown: Option<i64>,
    #[serde(default)]
    pub(crate) total: i64,
    #[serde(default)]
    pub(crate) stale: bool,
    #[serde(default)]
    pub(crate) ambiguous: i64,
    #[serde(default)]
    pub(crate) latency_us: Option<f64>,
    #[serde(default)]
    pub(crate) ts: Option<f64>,
    #[serde(default)]
    pub(crate) repo: Option<String>,
    #[serde(default)]
    pub(crate) repo_name: Option<String>,
    #[serde(default)]
    pub(crate) worktree: bool,
    #[serde(default)]
    pub(crate) agent: Option<String>,
    #[serde(default)]
    pub(crate) session: Option<String>,
    #[serde(default)]
    pub(crate) mode: Option<String>,
    #[serde(default)]
    pub(crate) truncated: bool,
    #[serde(default)]
    pub(crate) args: Option<Value>,
    #[serde(default)]
    pub(crate) reuse: Option<ReuseJournalCounts>,
    #[serde(default)]
    pub(crate) judge: Option<JudgeJournalCounts>,
    #[serde(default)]
    pub(crate) freshness: Option<FreshnessField>,
    #[serde(default)]
    pub(crate) engram_version: Option<String>,
    #[serde(default)]
    pub(crate) output_bytes: Option<usize>,
    #[serde(default)]
    pub(crate) resolved_candidates: usize,
    #[serde(default)]
    pub(crate) index_snapshot: Option<String>,
}

/// Serde default for `UsageEntry::outcome`: legacy lines carry no outcome.
fn unknown_outcome() -> String {
    "unknown".to_string()
}

/// The three same-typed outcome counters `record_result` journals.
pub struct OutcomeCounts {
    pub result_count: usize,
    pub shown: usize,
    pub total: usize,
}

impl OutcomeCounts {
    pub fn uniform(n: usize) -> Self {
        Self {
            result_count: n,
            shown: n,
            total: n,
        }
    }

    pub fn of(shown: usize, total: usize) -> Self {
        Self {
            result_count: shown,
            shown,
            total,
        }
    }
}

pub fn record_result(counts: OutcomeCounts, stale: bool, ambiguous: usize) {
    super::with_pending(|pending| {
        pending.result_count = counts.result_count;
        pending.shown = counts.shown;
        pending.total = counts.total;
        pending.stale = stale;
        pending.ambiguous = ambiguous;
    });
}

/// Classify this invocation explicitly; overrides the exit-code derivation.
pub fn set_outcome(outcome: &'static str) {
    super::with_pending(|pending| {
        pending.outcome = Some(outcome);
    });
}

pub fn set_candidate_ids(list: &str) {
    super::with_pending(|entry| {
        entry
            .args
            .insert("candidates".to_string(), Value::String(list.to_string()));
    });
}

pub fn set_freshness(freshness: ReuseFreshness) {
    super::with_pending(|entry| {
        entry.freshness = Some(freshness);
    });
}

pub fn set_mode(mode: &'static str) {
    super::with_pending(|entry| {
        entry.mode = mode;
    });
}

pub fn set_judged(value: bool) {
    super::with_pending(|entry| {
        entry.judged = value;
    });
}

pub fn set_judge_counts(counts: JudgeJournalCounts) {
    super::with_pending(|entry| {
        entry.judge = Some(counts);
    });
}

pub fn set_reuse_counts(counts: ReuseJournalCounts) {
    super::with_pending(|entry| {
        entry.truncated = counts.truncated;
        entry.reuse_counts = Some(counts);
    });
}

fn judgeable_root(repo: &str) -> bool {
    !repo.is_empty() && Path::new(repo).is_absolute() && Path::new(repo) != Path::new("/")
}

fn temp_prefixes() -> &'static [PathBuf] {
    static PREFIXES: OnceLock<Vec<PathBuf>> = OnceLock::new();
    PREFIXES.get_or_init(|| {
        let mut prefixes = vec![std::env::temp_dir()];
        #[cfg(unix)]
        prefixes.extend(["/tmp", "/var/tmp"].map(PathBuf::from));
        let canonical: Vec<PathBuf> = prefixes
            .iter()
            .filter_map(|p| std::fs::canonicalize(p).ok())
            .collect();
        prefixes.extend(canonical);
        prefixes.sort();
        prefixes.dedup();
        prefixes
    })
}

pub(crate) fn repo_is_ephemeral(repo: &str) -> bool {
    if !judgeable_root(repo) {
        return false;
    }
    let effective = crate::repo::cached_worktree_main_root(Path::new(repo))
        .unwrap_or_else(|| PathBuf::from(repo));
    temp_prefixes()
        .iter()
        .any(|prefix| effective.starts_with(prefix))
}

pub(crate) fn repo_is_live(repo: Option<&str>) -> bool {
    let Some(repo) = repo.filter(|r| judgeable_root(r)) else {
        return false;
    };
    std::fs::symlink_metadata(Path::new(repo))
        .map(|meta| meta.is_dir())
        .unwrap_or(false)
}

fn read_generation_entries(path: &Path, entries: &mut Vec<UsageEntry>, saw_line: &mut bool) {
    let Ok(meta) = std::fs::symlink_metadata(path) else {
        return;
    };
    if !meta.is_file() {
        return;
    }
    let Ok(file) = File::open(path) else {
        return;
    };
    let mut reader = BufReader::new(file);
    let mut buf = Vec::new();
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
        if buf.len() > MAX_LINE_BYTES {
            *saw_line = true;
            if !buf.ends_with(b"\n") {
                loop {
                    let Ok(avail) = reader.fill_buf() else {
                        return;
                    };
                    if avail.is_empty() {
                        return;
                    }
                    if let Some(pos) = avail.iter().position(|&b| b == b'\n') {
                        reader.consume(pos + 1);
                        break;
                    }
                    let len = avail.len();
                    reader.consume(len);
                }
            }
            continue;
        }
        let s = String::from_utf8_lossy(&buf);
        let trimmed = s.trim();
        if trimmed.is_empty() {
            continue;
        }
        *saw_line = true;
        if let Ok(entry) = serde_json::from_str::<UsageEntry>(trimmed) {
            if repo_is_live(entry.repo.as_deref()) {
                entries.push(entry);
            }
        }
    }
}

/// Read `.1` then current `usage.log`, returning `NoResults` when neither file
/// has any non-empty line, or the live parsed `UsageEntry` records otherwise.
pub(crate) fn read_usage_log(base_log: &Path) -> Result<Vec<UsageEntry>> {
    let mut entries = Vec::new();
    let mut saw_line = false;
    for suffix in [".1", ""] {
        let mut os = base_log.as_os_str().to_owned();
        os.push(suffix);
        read_generation_entries(&PathBuf::from(os), &mut entries, &mut saw_line);
    }
    if !saw_line {
        return Err(EgError::NoResults(
            "no journal entries — usage.log is empty or absent".to_string(),
        ));
    }
    Ok(entries)
}

/// Read up to `max_entries` newest entries from the last `tail_bytes` of `path`
/// (returned newest-first). Skips per-line `repo_is_live` lstats so local
/// hot-path callers stay O(`tail_bytes`).
pub(crate) fn read_usage_log_tail(
    path: &Path,
    tail_bytes: u64,
    max_entries: usize,
) -> Vec<UsageEntry> {
    if max_entries == 0 || tail_bytes == 0 {
        return Vec::new();
    }
    let Ok(meta) = std::fs::symlink_metadata(path) else {
        return Vec::new();
    };
    if !meta.is_file() {
        return Vec::new();
    }
    let Ok(mut file) = File::open(path) else {
        return Vec::new();
    };
    let start = meta.len().saturating_sub(tail_bytes);
    if start > 0 && file.seek(SeekFrom::Start(start)).is_err() {
        return Vec::new();
    }
    let mut raw = Vec::new();
    if (&mut file).take(tail_bytes).read_to_end(&mut raw).is_err() {
        return Vec::new();
    }
    let slice = if start > 0 {
        let Some(pos) = raw.iter().position(|&b| b == b'\n') else {
            return Vec::new();
        };
        &raw[pos + 1..]
    } else {
        &raw[..]
    };
    let mut out = Vec::with_capacity(max_entries.min(256));
    for line in slice.rsplit(|&b| b == b'\n') {
        if line.is_empty() || line.len() > MAX_LINE_BYTES {
            continue;
        }
        let Ok(text) = std::str::from_utf8(line) else {
            continue;
        };
        let trimmed = text.trim();
        if trimmed.is_empty() {
            continue;
        }
        if let Ok(entry) = serde_json::from_str::<UsageEntry>(trimmed) {
            out.push(entry);
            if out.len() >= max_entries {
                break;
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::test_support::{remove_tree, temp_root, write_file};

    #[test]
    fn read_usage_log_tail_handles_50k_lines_bounded_and_fast() {
        let root = temp_root("journal-tail-50k");
        let log = root.join("usage.log");
        let mut buf = String::with_capacity(50_000 * 96);
        for i in 0..50_000usize {
            buf.push_str(&format!(
                "{{\"tool\":\"search\",\"exit_code\":0,\"session\":\"s1\",\"index_snapshot\":\"snap1\",\"args\":{{\"terms\":\"t{i}\"}}}}\n"
            ));
        }
        write_file(&log, buf.as_bytes()).unwrap();

        let started = std::time::Instant::now();
        let entries = read_usage_log_tail(&log, 256 * 1024, 200);
        let elapsed = started.elapsed();

        assert_eq!(entries.len(), 200);
        assert_eq!(
            entries[0].args.as_ref().unwrap()["terms"].as_str(),
            Some("t49999")
        );
        assert_eq!(
            entries[199].args.as_ref().unwrap()["terms"].as_str(),
            Some("t49800")
        );
        assert!(
            elapsed.as_millis() < 200,
            "tail read took too long: {elapsed:?}"
        );
        remove_tree(&root);
    }
}
