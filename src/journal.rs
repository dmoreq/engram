//! Usage journal: one JSONL line per journaled invocation appended to
//! `.engram/usage.log`. Best-effort by contract: a failed journal write is
//! silently ignored and can never alter a command's output or exit code.

use std::fs::{self, OpenOptions};
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

mod agent;
mod aggregate;
mod dedup;
mod entry;
mod judge_cache;
mod pending;
mod render;
pub(crate) mod rollup;
mod tokens;

use pending::{derive_outcome, Pending, PendingRecord, DISABLED, PENDING};

pub(crate) use dedup::duplicate_query_note;
use dedup::{index_snapshot_tag, is_index_query_tool};
pub(crate) use judge_cache::{load_judge_cache, store_judge_cache};

pub(crate) use agent::canonical_agent;
use agent::env_tag;
pub use agent::{
    detect_agent, has_agent_context, has_agent_env_marker, session_tag, set_agent_context,
    set_mcp_session,
};
pub(crate) use entry::{read_usage_log, record_result, repo_is_ephemeral, UsageEntry};
pub use entry::{
    set_autobuild, set_candidate_ids, set_dup, set_freshness, set_judge_counts, set_judged,
    set_mem_keys, set_mode, set_outcome, set_outcome_label, set_resolved_pairs, set_reuse_counts,
    set_src_bytes, set_truncated, JudgeJournalCounts, OutcomeCounts, ReuseFreshness,
    ReuseJournalCounts,
};
pub use render::{global_summary, summary};
pub use tokens::*;

pub(crate) const USAGE_LOG_VERSION: u8 = 2;
/// Rotate `usage.log` to `usage.log.1` past this size (one prior generation).
pub(crate) const ROTATE_BYTES: u64 = 5 * 1024 * 1024;
const COMPACT_BYTES: u64 = 1024 * 1024;
static LOG_SEQ: AtomicU64 = AtomicU64::new(0);

pub fn usage_log_path(root: &Path) -> PathBuf {
    crate::db::eg_dir(root).join("usage.log")
}

pub(crate) fn usage_rollup_path(root: &Path) -> PathBuf {
    crate::db::eg_dir(root).join("usage.rollup.jsonl")
}

/// `reuse --deep` verdict cache. A judge call is a child process with a
/// model round-trip, so the same text pair must never be judged twice.
pub(crate) fn judge_cache_path(root: &Path) -> PathBuf {
    crate::db::eg_dir(root).join("judge-cache.jsonl")
}

pub(crate) fn embed_status_path(root: &Path) -> PathBuf {
    crate::db::eg_dir(root).join("embed-status.json")
}

/// Atomically write `bytes` to `target` via a sibling `.tmp.<pid>` file + rename.
pub(crate) fn atomic_write_file(target: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let Some(dir) = target.parent() else {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "missing parent directory",
        ));
    };
    let _ = fs::create_dir_all(dir);
    let name = target
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("state");
    let tmp = dir.join(format!(".{name}.tmp.{}", std::process::id()));
    let mut f = OpenOptions::new()
        .create(true)
        .write(true)
        .truncate(true)
        .open(&tmp)?;
    f.write_all(bytes)?;
    f.sync_all()?;
    drop(f);
    fs::rename(&tmp, target)
}

/// Best-effort write of `.engram/embed-status.json` (`<= 256` bytes target).
pub(crate) fn write_embed_status(root: &Path, payload: &serde_json::Value) {
    if crate::db::reject_symlink(&crate::db::eg_dir(root), ".engram directory").is_err() {
        return;
    }
    let path = embed_status_path(root);
    if crate::db::reject_symlink(&path, "embed status").is_err() {
        return;
    }
    if let Ok(mut bytes) = serde_json::to_vec(payload) {
        bytes.push(b'\n');
        let _ = atomic_write_file(&path, &bytes);
    }
}

pub(in crate::journal) fn with_pending(f: impl FnOnce(&mut Pending)) {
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
            outcome_label: None,
            dup: false,
            src_bytes: 0,
            autobuild_us: None,
            autobuild_why: None,
            mem_keys: Vec::new(),
            mem_channel: None,
            resolved_pairs: Vec::new(),
        });
    });
}

/// Record resolved reuse candidate count on the pending journal entry.
pub fn set_resolved_candidates(count: usize) {
    with_pending(|p| p.resolved_candidates = count);
}

pub use dedup::recent_surfaced_reuse_pairs;

/// Record rendered stdout byte length on the pending journal entry.
pub fn set_output_bytes(bytes: usize) {
    with_pending(|p| p.output_bytes = Some(bytes));
}

pub fn finalize(root: Option<&Path>, exit_code: i32, latency_us: u64) {
    let repo = root.map(crate::repo::RepoRef::from_root);
    finalize_repo(repo.as_ref(), exit_code, latency_us);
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
    let ts_ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0);
    let seq = LOG_SEQ.fetch_add(1, Ordering::Relaxed) + 1;
    let noop_build = pending.tool == "build" && pending.mode == "noop";
    let net_saved_tokens = if exit_code == 0 {
        tokens::net_tokens_saved(
            &pending.tool,
            pending.shown,
            pending.result_count,
            pending.output_bytes.unwrap_or(0),
            pending.dup,
            noop_build,
        )
    } else {
        0
    };
    let record = PendingRecord {
        v: USAGE_LOG_VERSION,
        ts: crate::db::unix_now(),
        ts_ms,
        seq,
        surface: pending.surface,
        tool: &pending.tool,
        args: &pending.args,
        mode: pending.mode,
        truncated: pending.truncated,
        dup: pending.dup,
        src_bytes: pending.src_bytes,
        net_saved_tokens,
        autobuild_us: pending.autobuild_us,
        autobuild_why: pending.autobuild_why,
        mem_keys: &pending.mem_keys,
        mem_channel: pending.mem_channel,
        resolved_pairs: &pending.resolved_pairs,
        reuse: pending.reuse_counts,
        freshness: pending.freshness,
        output_bytes: pending.output_bytes,
        outcome: pending
            .outcome
            .unwrap_or_else(|| derive_outcome(exit_code, pending.result_count)),
        outcome_label: pending.outcome_label,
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
        let log_path = usage_log_path(root);
        append_usage_v2(&log_path, &line_str, seq);
    }
    if !repo_is_ephemeral(&repo_path) {
        if let Some(global_log) = global_log_if_writable() {
            append_usage_v2(&global_log, &line_str, seq);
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
    let ts_ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0);
    let seq = LOG_SEQ.fetch_add(1, Ordering::Relaxed) + 1;
    let line = serde_json::json!({
        "v": USAGE_LOG_VERSION,
        "ts": crate::db::unix_now(),
        "ts_ms": ts_ms,
        "seq": seq,
        "surface": surface,
        "tool": tool,
        "repo": "__global__",
        "exit_code": exit_code,
        "engram_version": env!("CARGO_PKG_VERSION"),
    });
    append_usage_v2(&global_log, &format!("{line}\n"), seq);
}

fn is_v1_log(path: &Path) -> bool {
    let Ok(file) = fs::File::open(path) else {
        return false;
    };
    let mut reader = BufReader::new(file);
    let mut first = String::new();
    while reader.read_line(&mut first).unwrap_or(0) > 0 {
        let trimmed = first.trim();
        if !trimmed.is_empty() {
            let v = serde_json::from_str::<serde_json::Value>(trimmed)
                .ok()
                .and_then(|val| val.get("v").and_then(|n| n.as_u64()));
            return v != Some(u64::from(USAGE_LOG_VERSION));
        }
        first.clear();
    }
    false
}

fn append_usage_v2(path: &Path, line: &str, seq: u64) {
    if is_v1_log(path) {
        let _ = fs::remove_file(path);
        let mut rot = path.as_os_str().to_owned();
        rot.push(".1");
        let _ = fs::remove_file(PathBuf::from(rot));
    }
    append_line(path, line);
    if std::env::var_os("EG_NO_ROLLUP").as_deref() == Some(std::ffi::OsStr::new("1")) {
        return;
    }
    let over_cap = fs::symlink_metadata(path)
        .map(|m| m.len() > COMPACT_BYTES)
        .unwrap_or(false);
    if over_cap || seq.is_multiple_of(100) {
        maybe_compact_usage(path);
    }
}

fn maybe_compact_usage(log_path: &Path) {
    let Some(dir) = log_path.parent() else {
        return;
    };
    let lock_path = dir.join("usage.lock");
    let Ok(lock_file) = OpenOptions::new()
        .create(true)
        .write(true)
        .truncate(false)
        .open(&lock_path)
    else {
        return;
    };
    if lock_file.try_lock().is_err() {
        return;
    }
    let Ok(raw_text) = fs::read_to_string(log_path) else {
        return;
    };
    let mut raw_lines = Vec::new();
    for line in raw_text.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        if let Ok(val) = serde_json::from_str::<serde_json::Value>(trimmed) {
            if val.get("v").and_then(|n| n.as_u64()) != Some(u64::from(USAGE_LOG_VERSION)) {
                continue;
            }
            let ts = val.get("ts").and_then(|n| n.as_i64()).unwrap_or(0);
            raw_lines.push((ts, trimmed.to_string()));
        }
    }
    let now = crate::db::unix_now();
    let min_raw = now - rollup::RAW_RETENTION_SECS;
    let total_bytes: usize = raw_lines.iter().map(|(_, l)| l.len() + 1).sum();
    let has_old = raw_lines.iter().any(|(ts, _)| *ts < min_raw);
    if !has_old && total_bytes <= COMPACT_BYTES as usize {
        return;
    }
    let rollup_path = dir.join("usage.rollup.jsonl");
    let existing = rollup::read_rollups(&rollup_path);
    let (buckets, remaining) =
        rollup::compact_entries(now, existing, raw_lines, COMPACT_BYTES as usize);
    let rollup_bytes = rollup::serialize_rollups(&buckets);
    let _ = atomic_write_file(&rollup_path, &rollup_bytes);
    let mut new_raw = String::new();
    for line in remaining {
        new_raw.push_str(&line);
        new_raw.push('\n');
    }
    let _ = atomic_write_file(log_path, new_raw.as_bytes());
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
