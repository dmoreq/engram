//! Usage journal: one JSONL line per journaled invocation appended to
//! `.engram/usage.log`. Best-effort by contract: a failed journal write is
//! silently ignored and can never alter a command's output or exit code.

use std::cell::RefCell;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};

use serde::Serialize;

mod agent;
mod dedup;
mod entry;
mod render;
mod tokens;

pub(crate) use dedup::duplicate_query_note;
use dedup::{index_snapshot_tag, is_index_query_tool};

pub(crate) use agent::canonical_agent;
use agent::env_tag;
pub use agent::{
    detect_agent, has_agent_env_marker, session_tag, set_agent_context, set_mcp_session,
};
pub(crate) use entry::{read_usage_log, record_result, repo_is_ephemeral, UsageEntry};
pub use entry::{
    set_candidate_ids, set_freshness, set_judge_counts, set_judged, set_mode, set_outcome,
    set_reuse_counts, JudgeJournalCounts, OutcomeCounts, ReuseFreshness, ReuseJournalCounts,
};
pub use render::{global_summary, summary};
pub use tokens::*;

/// Rotate `usage.log` to `usage.log.1` past this size (one prior generation).
pub(crate) const ROTATE_BYTES: u64 = 5 * 1024 * 1024;

pub fn usage_log_path(root: &Path) -> PathBuf {
    crate::db::eg_dir(root).join("usage.log")
}

/// `reuse --deep` verdict cache. A judge call is a child process with a
/// model round-trip, so the same text pair must never be judged twice.
pub(crate) fn judge_cache_path(root: &Path) -> PathBuf {
    crate::db::eg_dir(root).join("judge-cache.jsonl")
}

/// Load `key -> verdict JSON` from the cache. Best-effort by contract: a
/// missing or malformed line is skipped, never an error.
pub(crate) fn load_judge_cache(root: &Path) -> std::collections::HashMap<String, String> {
    let mut cache = std::collections::HashMap::new();
    if crate::db::reject_symlink(&crate::db::eg_dir(root), ".engram directory").is_err() {
        return cache;
    }
    let path = judge_cache_path(root);
    if crate::db::reject_symlink(&path, "judge cache").is_err() {
        return cache;
    }
    let Some(raw) = crate::walk::read_capped(&path, ROTATE_BYTES) else {
        return cache;
    };
    for line in raw.lines() {
        let Ok(value) = serde_json::from_str::<serde_json::Value>(line) else {
            continue;
        };
        let (Some(key), Some(verdict)) = (
            value.get("key").and_then(|v| v.as_str()),
            value.get("verdict").and_then(|v| v.as_str()),
        ) else {
            continue;
        };
        cache.insert(key.to_string(), verdict.to_string());
    }
    cache
}

/// Append freshly judged verdicts. Best-effort: a failed cache write must
/// never change the command's output or exit code.
pub(crate) fn store_judge_cache(root: &Path, entries: &[(String, String)]) {
    if entries.is_empty() || crate::db::reject_tracked_eg_dir(root).is_err() {
        return;
    }
    let mut text = String::new();
    for (key, verdict) in entries {
        let Ok(line) = serde_json::to_string(&serde_json::json!({"key": key, "verdict": verdict}))
        else {
            continue;
        };
        text.push_str(&line);
        text.push('\n');
    }
    let Ok(dir) = crate::db::ensure_eg_dir(root) else {
        return;
    };
    append_line(&dir.join("judge-cache.jsonl"), &text);
}

pub(super) struct Pending {
    surface: &'static str,
    tool: String,
    pub(super) args: serde_json::Map<String, serde_json::Value>,
    pub(super) outcome: Option<&'static str>,
    pub(super) result_count: usize,
    pub(super) shown: usize,
    pub(super) total: usize,
    pub(super) ambiguous: usize,
    pub(super) stale: bool,
    session: String,
    arm: String,
    agent: String,
    pub(super) judged: bool,
    pub(super) judge: Option<JudgeJournalCounts>,
    pub(super) mode: &'static str,
    pub(super) truncated: bool,
    pub(super) reuse_counts: Option<ReuseJournalCounts>,
    pub(super) freshness: Option<ReuseFreshness>,
    pub(super) output_bytes: Option<usize>,
    pub(super) resolved_candidates: usize,
}

#[derive(Serialize)]
struct PendingRecord<'a> {
    ts: i64,
    surface: &'static str,
    tool: &'a str,
    args: &'a serde_json::Map<String, serde_json::Value>,
    mode: &'static str,
    truncated: bool,
    reuse: Option<ReuseJournalCounts>,
    freshness: Option<ReuseFreshness>,
    #[serde(skip_serializing_if = "Option::is_none")]
    output_bytes: Option<usize>,
    outcome: &'static str,
    result_count: usize,
    shown: usize,
    total: usize,
    ambiguous: usize,
    exit_code: i32,
    latency_us: u64,
    stale: bool,
    engram_version: &'static str,
    session: &'a str,
    arm: &'a str,
    agent: &'a str,
    repo: &'a str,
    repo_name: Option<&'a str>,
    worktree: bool,
    judged: bool,
    judge: Option<JudgeJournalCounts>,
    #[serde(skip_serializing_if = "is_zero_usize")]
    resolved_candidates: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    index_snapshot: Option<&'a str>,
}

fn is_zero_usize(v: &usize) -> bool {
    *v == 0
}

thread_local! {
    pub(super) static PENDING: RefCell<Option<Pending>> = const { RefCell::new(None) };
    static DISABLED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

pub(super) fn with_pending(f: impl FnOnce(&mut Pending)) {
    PENDING.with(|p| {
        if let Some(pending) = p.borrow_mut().as_mut() {
            f(pending);
        }
    });
}

fn no_journal_requested() -> bool {
    std::env::var("ENGRAM_NO_JOURNAL").as_deref() == Ok("1")
}

/// Disable journaling for this process without mutating the environment.
pub fn disable() {
    DISABLED.with(|d| d.set(true));
}

pub type JournalArgs = Vec<(&'static str, String)>;

/// Arm the journal for this invocation. No-op when opted out.
pub fn begin(surface: &'static str, tool: &str, args: &JournalArgs) {
    if DISABLED.with(|d| d.get()) || no_journal_requested() {
        return;
    }
    let args: serde_json::Map<String, serde_json::Value> = args
        .iter()
        .map(|(k, v)| ((*k).to_string(), serde_json::Value::String(v.clone())))
        .collect();
    PENDING.with(|p| {
        *p.borrow_mut() = Some(Pending {
            surface,
            tool: tool.to_string(),
            args,
            outcome: None,
            result_count: 0,
            shown: 0,
            total: 0,
            ambiguous: 0,
            stale: false,
            session: session_tag(),
            arm: env_tag("ENGRAM_ARM"),
            agent: detect_agent(),
            judged: false,
            judge: None,
            mode: "scan",
            truncated: false,
            reuse_counts: None,
            freshness: None,
            output_bytes: None,
            resolved_candidates: 0,
        });
    });
}

/// Record resolved reuse candidate count on the pending journal entry.
pub fn set_resolved_candidates(count: usize) {
    with_pending(|p| p.resolved_candidates = count);
}

/// Return recent surfaced `(symbol, canonical)` reuse pairs from the repo's
/// local `usage.log`.
pub fn recent_surfaced_reuse_pairs(root: &Path) -> Vec<(String, String)> {
    let entries = entry::read_usage_log_tail(&usage_log_path(root), 256 * 1024, 200);
    let mut seen = std::collections::HashSet::new();
    let mut out = Vec::new();
    for e in &entries {
        if e.tool != "reuse" {
            continue;
        }
        let Some(list) = e
            .args
            .as_ref()
            .and_then(|a| a.get("candidates"))
            .and_then(serde_json::Value::as_str)
        else {
            continue;
        };
        for pair in list.split('\n').filter(|p| !p.is_empty()) {
            if let Some((sym, canon)) = pair.split_once("->") {
                if seen.insert((sym.to_string(), canon.to_string())) {
                    out.push((sym.to_string(), canon.to_string()));
                }
            }
        }
        if out.len() >= 100 {
            break;
        }
    }
    out
}

/// Record rendered stdout byte length on the pending journal entry.
pub fn set_output_bytes(bytes: usize) {
    with_pending(|p| p.output_bytes = Some(bytes));
}

pub fn finalize(root: Option<&Path>, exit_code: i32, latency_us: u64) {
    let repo = root.map(crate::repo::RepoRef::from_root);
    finalize_repo(repo.as_ref(), exit_code, latency_us);
}

/// Exit-code outcome when a command set no explicit classification.
fn derive_outcome(exit_code: i32, result_count: usize) -> &'static str {
    match exit_code {
        0 if result_count > 0 => "data",
        0 => "empty_ok",
        1 => "miss",
        2 => "ambiguous",
        _ => "unknown",
    }
}

pub(crate) fn finalize_repo(repo: Option<&crate::repo::RepoRef>, exit_code: i32, latency_us: u64) {
    let Some(pending) = PENDING.with(|p| p.borrow_mut().take()) else {
        return;
    };
    let Some(repo_path) = repo.and_then(crate::repo::RepoRef::journal_repo) else {
        return;
    };
    let root = repo.map(crate::repo::RepoRef::root);
    let snap = (is_index_query_tool(&pending.tool) || pending.tool == "build")
        .then(|| root.and_then(index_snapshot_tag))
        .flatten();
    let record = PendingRecord {
        ts: crate::db::unix_now(),
        surface: pending.surface,
        tool: &pending.tool,
        args: &pending.args,
        mode: pending.mode,
        truncated: pending.truncated,
        reuse: pending.reuse_counts,
        freshness: pending.freshness,
        output_bytes: pending.output_bytes,
        outcome: pending
            .outcome
            .unwrap_or_else(|| derive_outcome(exit_code, pending.result_count)),
        result_count: pending.result_count,
        shown: pending.shown,
        total: pending.total,
        ambiguous: pending.ambiguous,
        exit_code,
        latency_us,
        stale: pending.stale,
        engram_version: env!("CARGO_PKG_VERSION"),
        session: &pending.session,
        arm: &pending.arm,
        agent: &pending.agent,
        repo: &repo_path,
        repo_name: repo.map(crate::repo::RepoRef::name),
        worktree: repo.is_some_and(crate::repo::RepoRef::is_worktree),
        judged: pending.judged,
        judge: pending.judge,
        resolved_candidates: pending.resolved_candidates,
        index_snapshot: snap.as_deref(),
    };
    let Ok(mut line_str) = serde_json::to_string(&record) else {
        return;
    };
    line_str.push('\n');
    if root.is_some_and(|r| crate::db::reject_tracked_eg_dir(r).is_err()) {
        return;
    }
    if let Some(root) = root {
        append_line(&usage_log_path(root), &line_str);
    }
    if !repo_is_ephemeral(&repo_path) {
        if let Some(global_log) = global_log_if_writable() {
            append_line(&global_log, &line_str);
        }
    }
}

fn global_log_if_writable() -> Option<PathBuf> {
    let global_log = crate::db::global_usage_log_path().ok()?;
    let should_append = global_log
        .parent()
        .is_some_and(|p| !crate::db::global_dir_overridden() || p.is_dir());
    should_append.then_some(global_log)
}

/// Record a global-only error event (such as an MCP call with no resolvable
/// repository root) without requiring a `.engram/` directory.
pub fn record_global_error(surface: &'static str, tool: &str, exit_code: i32) {
    if DISABLED.with(|d| d.get()) || no_journal_requested() {
        return;
    }
    let Some(global_log) = global_log_if_writable() else {
        return;
    };
    let line = serde_json::json!({
        "ts": crate::db::unix_now(),
        "surface": surface,
        "tool": tool,
        "exit_code": exit_code,
        "engram_version": env!("CARGO_PKG_VERSION"),
    });
    append_line(&global_log, &format!("{line}\n"));
}

fn append_line(path: &Path, line: &str) {
    let dir_exists = match path.parent().map(fs::symlink_metadata) {
        Some(Ok(meta)) => {
            if !meta.is_dir() {
                return;
            }
            true
        }
        Some(Err(_)) | None => false,
    };
    if let Ok(meta) = fs::symlink_metadata(path) {
        if !meta.is_file() {
            return;
        }
        if meta.len() > ROTATE_BYTES {
            rotate_if_needed(path, ROTATE_BYTES);
        }
    }
    let mut file = match OpenOptions::new().append(true).open(path) {
        Ok(file) => file,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            let eg_created_here = !dir_exists;
            if !dir_exists {
                if let Some(dir) = path.parent() {
                    let _ = fs::create_dir_all(dir);
                }
            }
            recreate_journal(path, eg_created_here);
            let Ok(file) = OpenOptions::new().create(true).append(true).open(path) else {
                return;
            };
            let _ = crate::db::harden_mode(path, 0o600);
            file
        }
        Err(_) => return,
    };
    let _ = file.write_all(line.as_bytes());
}

fn recreate_journal(path: &Path, eg_created_here: bool) {
    if !eg_created_here {
        return;
    }
    if let Ok(global_dir) = crate::db::global_eg_dir() {
        if path.starts_with(&global_dir) {
            return;
        }
    }
    let Some(root) = path.parent().and_then(Path::parent) else {
        return;
    };
    let _ = crate::db::ensure_eg_gitignore(root);
}

fn rotate_if_needed(path: &Path, max: u64) {
    let Ok(file) = OpenOptions::new().read(true).open(path) else {
        return;
    };
    match file.try_lock() {
        Ok(()) => {}
        Err(std::fs::TryLockError::WouldBlock | std::fs::TryLockError::Error(_)) => return,
    }
    let oversized = file.metadata().map(|m| m.len() > max).unwrap_or(false);
    if !oversized {
        return;
    }
    let mut rotated = path.as_os_str().to_owned();
    rotated.push(".1");
    let _ = fs::rename(path, PathBuf::from(rotated));
}

#[cfg(unix)]
#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::test_support::{make_dir_all, remove_tree, temp_root, write_file};

    #[test]
    fn judge_cache_rejects_symlink_and_caps_oversized_reads() {
        let root = temp_root("journal-cache-sec");
        let eg_dir = root.join(".engram");
        make_dir_all(&eg_dir).unwrap();
        let outside = root.join("outside.jsonl");
        write_file(&outside, br#"{"key":"k","verdict":"v"}"#).unwrap();
        std::os::unix::fs::symlink(&outside, eg_dir.join("judge-cache.jsonl")).unwrap();
        assert!(load_judge_cache(&root).is_empty());

        std::fs::remove_file(eg_dir.join("judge-cache.jsonl")).unwrap();
        let big = format!(
            "{{\"key\":\"k\",\"verdict\":\"{}\"}}\n",
            "a".repeat(ROTATE_BYTES as usize + 64)
        );
        write_file(eg_dir.join("judge-cache.jsonl"), big.as_bytes()).unwrap();
        assert!(load_judge_cache(&root).is_empty());
        remove_tree(&root);
    }
}
