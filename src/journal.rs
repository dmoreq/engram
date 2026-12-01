//! Usage journal: one JSONL line per journaled invocation appended to
//! `.engram/usage.log`. Best-effort by contract: a failed journal write is
//! silently ignored and can never alter a command's output or exit code.
//! The line is serialized by serde_json (the MCP boundary dependency); the
//! summary reader extracts only the fixed keys we write.

use std::cell::RefCell;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};

use serde_json::Value;

mod build_stats;
mod reuse;
pub use build_stats::BuildJournalStats;
pub use reuse::{
    set_candidate_ids, set_freshness, set_judge_counts, set_judged, set_mode, set_reuse_counts,
    JudgeJournalCounts, ReuseFreshness, ReuseJournalCounts,
};

/// Rotate `usage.log` to `usage.log.1` past this size (one prior generation).
pub(crate) const ROTATE_BYTES: u64 = 5 * 1024 * 1024;

pub fn usage_log_path(root: &Path) -> PathBuf {
    crate::db::eg_dir(root).join("usage.log")
}

/// Journal opt-out contract: env `ENGRAM_NO_JOURNAL=1` (checked in `begin`) or
/// the global `--no-journal` flag (checked in `main` — it skips `begin`).
pub(super) struct Pending {
    surface: &'static str,
    tool: String,
    pub(super) args: serde_json::Map<String, serde_json::Value>,
    result_count: usize,
    shown: usize,
    total: usize,
    ambiguous: usize,
    stale: bool,
    session: String,
    arm: String,
    agent: String,
    pub(super) judged: bool,
    pub(super) judge: Option<JudgeJournalCounts>,
    pub(super) mode: &'static str,
    pub(super) truncated: bool,
    pub(super) reuse_counts: Option<ReuseJournalCounts>,
    pub(super) freshness: Option<Value>,
    /// Build phase timings and delta shape; `None` for every non-build tool.
    build: Option<BuildJournalStats>,
}

thread_local! {
    pub(super) static PENDING: RefCell<Option<Pending>> = const { RefCell::new(None) };
    static DISABLED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// The opt-out is `1` in either spelling; any other value leaves journaling on.
fn no_journal_requested() -> bool {
    ["ENGRAM_NO_JOURNAL"]
        .iter()
        .any(|key| std::env::var(key).as_deref() == Ok("1"))
}

/// Disable journaling for this process without mutating the environment.
/// Used by the MCP server when `--no-journal` is requested.
pub fn disable() {
    DISABLED.with(|d| d.set(true));
}

/// Key/value arguments one journaled invocation carries: built by the
/// `service` layer's `journal_args` helpers and rendered into the usage
/// line's `args` object by `begin`.
pub type JournalArgs = Vec<(&'static str, String)>;

/// Arm the journal for this invocation. No-op when the env opt-out is set;
/// the `--no-journal` flag is enforced by the caller skipping `begin`.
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
            result_count: 0,
            shown: 0,
            total: 0,
            ambiguous: 0,
            stale: false,
            session: crate::journal::session_tag(),
            arm: env_tag(&["ENGRAM_ARM"]),
            agent: detect_agent(),
            judged: false,
            judge: None,
            mode: "scan",
            truncated: false,
            reuse_counts: None,
            freshness: None,
            build: None,
        });
    });
}

/// Attach build telemetry to the armed `build` invocation. No-op when the
/// journal is disabled or a different tool armed the line.
pub fn set_build_stats(stats: BuildJournalStats) {
    PENDING.with(|p| {
        if let Some(pending) = p.borrow_mut().as_mut() {
            if pending.tool == "build" {
                pending.build = Some(stats);
            }
        }
    });
}

/// Serialize and append the usage line. Called once per process after the
/// outcome is known; I/O failures are swallowed. A `None` root or an
/// identityless root skips the write (no `.engram/` location exists).
pub fn finalize(root: Option<&Path>, exit_code: i32, latency_us: u64) {
    let repo = root.map(crate::repo::RepoRef::from_root);
    finalize_repo(repo.as_ref(), exit_code, latency_us);
}

/// Append the usage line using an already-resolved [`crate::repo::RepoRef`],
/// avoiding redundant canonicalization and `.git` probing.
pub(crate) fn finalize_repo(repo: Option<&crate::repo::RepoRef>, exit_code: i32, latency_us: u64) {
    let Some(pending) = PENDING.with(|p| p.borrow_mut().take()) else {
        return;
    };
    let Some(repo_path) = repo.and_then(crate::repo::RepoRef::journal_repo) else {
        return;
    };
    let root = repo.map(crate::repo::RepoRef::root);
    let repo_name = repo.map(|r| r.name().to_string());
    let is_worktree = repo.is_some_and(crate::repo::RepoRef::is_worktree);
    let reuse = pending
        .reuse_counts
        .map(|c| {
            serde_json::json!({
                "provisional": c.provisional,
                "low": c.low,
                "medium": c.medium,
                "high": c.high,
                "suppressed": c.suppressed,
                "guarded_out": c.guarded_out,
                "below_threshold": c.below_threshold,
                "omitted": c.omitted,
                "capped": c.capped,
                "truncated": c.truncated,
            })
        })
        .unwrap_or(Value::Null);

    let line = serde_json::json!({
        "ts": crate::db::unix_now(),
        "surface": pending.surface,
        "tool": pending.tool,
        "args": Value::Object(pending.args),
        "mode": pending.mode,
        "truncated": pending.truncated,
        "reuse": reuse,
        "freshness": pending.freshness.unwrap_or(Value::Null),
        "result_count": pending.result_count,
        "shown": pending.shown,
        "total": pending.total,
        "ambiguous": pending.ambiguous,
        "exit_code": exit_code,
        "latency_us": latency_us,
        "stale": pending.stale,
        "engram_version": env!("CARGO_PKG_VERSION"),
        "session": pending.session,
        "arm": pending.arm,
        "agent": pending.agent,
        "repo": repo_path,
        "repo_name": repo_name,
        "worktree": is_worktree,
        "judged": pending.judged,
        "judge": pending.judge.map(|j| {
            serde_json::json!({
                "reviewed": j.reviewed,
                "rejected": j.rejected,
                "failed": j.failed,
                "rejected_loc": j.rejected_loc,
            })
        }).unwrap_or(Value::Null),
    });
    let mut line = line;
    if let (Some(stats), Some(obj)) = (pending.build, line.as_object_mut()) {
        obj.insert("build".to_string(), stats.to_json());
    }
    let line_str = format!("{line}\n");
    // Never append to tracked, attacker-authored state.
    if root.is_some_and(|r| crate::db::reject_tracked_eg_dir(r).is_err()) {
        return;
    }
    if let Some(root) = root {
        append_line(&usage_log_path(root), &line_str);
    }
    if !liveness::repo_is_ephemeral(&repo_path) {
        if let Ok(global_log) = crate::db::global_usage_log_path() {
            let should_append = global_log
                .parent()
                .is_some_and(|p| !crate::db::global_dir_overridden() || p.is_dir());
            if should_append {
                append_line(&global_log, &line_str);
            }
        }
    }
}

/// Record a global-only error event (such as an MCP call with no resolvable
/// repository root) without requiring a `.engram/` directory.
pub fn record_global_error(surface: &'static str, tool: &str, exit_code: i32) {
    if DISABLED.with(|d| d.get()) || no_journal_requested() {
        return;
    }
    let Ok(global_log) = crate::db::global_usage_log_path() else {
        return;
    };
    let should_append = global_log
        .parent()
        .is_some_and(|p| !crate::db::global_dir_overridden() || p.is_dir());
    if !should_append {
        return;
    }
    let line = serde_json::json!({
        "ts": crate::db::unix_now(),
        "surface": surface,
        "tool": tool,
        "exit_code": exit_code,
        "engram_version": env!("CARGO_PKG_VERSION"),
    });
    append_line(&global_log, &format!("{line}\n"));
}

/// Replace a pruned log through a same-directory temp file. Kept here because
/// this file owns the journal write allowlist.
pub(super) fn rewrite_pruned_atomic(path: &Path, text: &str) -> std::io::Result<()> {
    let parent = path.parent().ok_or_else(|| {
        std::io::Error::new(std::io::ErrorKind::InvalidInput, "log has no parent")
    })?;
    let temp = parent.join(format!(
        // Nanosecond suffix: two prune attempts within the same second
        // (same pid, same unix_now) must not collide on create_new.
        ".usage-prune-{}-{}-{}",
        std::process::id(),
        crate::db::unix_now(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos()
    ));
    let mut file = OpenOptions::new()
        .create_new(true)
        .write(true)
        .open(&temp)?;
    if let Err(err) = file
        .write_all(text.as_bytes())
        .and_then(|_| file.sync_all())
    {
        let _ = fs::remove_file(&temp);
        return Err(err);
    }
    drop(file);
    let _ = crate::db::harden_file_mode(&temp);
    if let Err(err) = fs::rename(&temp, path) {
        let _ = fs::remove_file(&temp);
        return Err(err);
    }
    Ok(())
}

fn append_line(path: &Path, line: &str) {
    // Write confinement: the journal is derived state and may only grow a
    // regular file under a real `.engram/` directory. A symlinked directory or log
    // would append attacker-chosen content outside the repo (the read path
    // already rejects non-regular files).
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
            // create(true), not create_new(true): a concurrent appender may
            // have recreated the journal between our miss and this open, and
            // discarding the line would lose telemetry.
            let opened = match OpenOptions::new().create(true).append(true).open(path) {
                Ok(file) => file,
                Err(_) => return,
            };
            // Owner-only mode: the journal carries repository paths and tool usage.
            let _ = crate::db::harden_file_mode(path);
            opened
        }
        Err(_) => return,
    };
    let _ = file.write_all(line.as_bytes());
}

/// Seed the `.engram` gitignore marker on the recreate path, but only when THIS
/// append created the directory: a pre-existing `.engram` is owned by
/// build/doctor (or the user) and appending must not touch its marker.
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
    // Serialize size-check and rename against concurrent appenders: two
    // processes rotating the same oversize log would double-rename and lose
    // the lines appended between the two renames. Lock the inode the fstat
    // reads, so the check and the rename share one holder.
    let Ok(file) = OpenOptions::new().read(true).open(path) else {
        return;
    };
    match file.try_lock() {
        Ok(()) => {}
        // Another appender owns the rotation window; its rename covers us.
        Err(std::fs::TryLockError::WouldBlock) => return,
        Err(std::fs::TryLockError::Error(_)) => return,
    }
    let oversized = file.metadata().map(|m| m.len() > max).unwrap_or(false);
    if !oversized {
        return;
    }
    let mut rotated = path.as_os_str().to_owned();
    rotated.push(".1");
    let _ = fs::rename(path, PathBuf::from(rotated));
}

mod agent;
pub(crate) mod liveness;
mod outcome;
mod prune;
mod render;
mod tokens;

pub use prune::{
    prune_ephemeral_entries, prune_ephemeral_entries_all, prune_stale_entries,
    prune_stale_entries_all, prune_startup_entries_all,
};

use agent::env_tag;
pub use agent::{detect_agent, session_tag, set_agent_context, set_mcp_session};
pub(crate) use outcome::*;
pub(crate) use render::*;
pub(crate) use tokens::*;
#[cfg(test)]
mod tests;
