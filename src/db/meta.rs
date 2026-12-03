//! Meta manifest, source revision, and mtime/size stat helpers.

use super::*;

pub fn set_meta(conn: &Connection, key: &str, value: &str) -> Result<()> {
    conn.execute(
        "INSERT INTO meta(key, value) VALUES (?1, ?2)
         ON CONFLICT(key) DO UPDATE SET value = excluded.value",
        rusqlite::params![key, value],
    )?;
    Ok(())
}

/// Read one meta-manifest value (built_at, source_rev, counters).
pub fn meta_get(conn: &Connection, key: &str) -> Option<String> {
    conn.query_row("SELECT value FROM meta WHERE key = ?1", [key], |r| r.get(0))
        .ok()
}

/// Meta key names — the single vocabulary shared by the build-time writers
/// (`build.rs::write_meta_identity` and `build.rs::write_meta_counts`), the
/// carry-forward gate (`schema_compatible`), and the display readers
/// (`doctor`, `insights`), so a new key is registered under one name in all
/// definitions and they cannot drift apart. The `*_SRC_FILES` counters have
/// no `meta_counters` fallback: their readers (`query/impact.rs`) fall back
/// to an edge scan instead.
pub(crate) mod meta_keys {
    // Identity and provenance keys written by `write_meta_identity`.
    pub const ENGRAM_VERSION: &str = "engram_version";
    pub const GRAMMAR_VERSION: &str = "grammar_version";
    pub const SIGNATURE_VERSION: &str = "signature_version";
    pub const METRICS_VERSION: &str = "metrics_version";
    pub const BUILT_AT: &str = "built_at";
    pub const SOURCE_REV: &str = "source_rev";
    pub const CO_CHANGE_HEAD: &str = "co_change_head";
    pub const FILE_COUNT: &str = "file_count";
    pub const SYMBOL_COUNT: &str = "symbol_count";
    pub const EDGE_COUNT: &str = "edge_count";
    pub const PARSE_ERROR_COUNT: &str = "parse_error_count";
    pub const EDGE_CALLS: &str = "edge_calls";
    pub const EDGE_IMPORTS: &str = "edge_imports";
    pub const EDGE_INHERITS: &str = "edge_inherits";
    pub const UNRESOLVED_CALLEE_COUNT: &str = "unresolved_callee_count";
    pub const EDGE_CALLS_SRC_FILES: &str = "edge_calls_src_files";
    pub const EDGE_IMPORTS_SRC_FILES: &str = "edge_imports_src_files";
    pub const EDGE_INHERITS_SRC_FILES: &str = "edge_inherits_src_files";
    pub const EDGE_ALL_SRC_FILES: &str = "edge_all_src_files";
}

/// Build-time meta counters with their fallback SQL (R7 L4): one (key, SQL)
/// pair per counter, shared by `eg stats` (insights) and the no-op build
/// line (build), so a new counter is registered once and both readers stay
/// in sync. The fallback COUNT keeps pre-counter indexes working. Kind
/// filters render through the enum so the vocabularies stay single-sourced.
/// Fallback SQL queries for build-time meta counters (pre-counter index).
pub(crate) fn meta_count(conn: &Connection, key: &str) -> Result<i64> {
    Ok(meta_get(conn, key)
        .and_then(|v| v.parse::<i64>().ok())
        .unwrap_or(0))
}

/// Build a `git` command with every `GIT_*` environment variable stripped so a
/// caller running inside a git hook or nested worktree cannot hijack `root`.
pub(crate) fn clean_git_command(root: Option<&Path>, args: &[&str]) -> std::process::Command {
    let mut command = std::process::Command::new("git");
    for (key, _) in std::env::vars_os() {
        if key.to_string_lossy().starts_with("GIT_") {
            command.env_remove(&key);
        }
    }
    command.env("GIT_OPTIONAL_LOCKS", "0").args(args);
    if let Some(dir) = root {
        command.current_dir(dir);
    }
    command
}

pub(crate) fn git_cmd(root: &Path, args: &[&str]) -> Option<std::process::Output> {
    clean_git_command(Some(root), args)
        .output()
        .ok()
        .filter(|o| o.status.success())
}

/// Probe whether the source repo's git working tree has uncommitted changes.
/// `None` when the probe itself fails (not a repository, no `git` binary), so a
/// caller can omit the line instead of claiming a clean tree it never read.
/// Callers inside a SQLite write transaction should compute this before `BEGIN`.
pub fn source_dirty(root: &Path) -> Option<bool> {
    git_cmd(root, &["status", "--porcelain"]).map(|o| !o.stdout.is_empty())
}

/// The repository's current revision via `git rev-parse HEAD`, or `"unknown"`.
pub fn read_head_sha(root: &Path) -> String {
    git_cmd(root, &["rev-parse", "HEAD"])
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "unknown".to_string())
}

/// Nanosecond-precision mtime from already-captured metadata; `None` when
/// the platform cannot report it. The single copy of the fast-path/staleness
/// arithmetic: the walk stamps `WalkedFile.mtime` through this function and
/// every later comparison goes through `stat_mtime`, so both sides of a
/// comparison share one implementation and cannot drift.
pub fn metadata_mtime(metadata: &std::fs::Metadata) -> Option<i64> {
    metadata
        .modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_nanos() as i64)
}

/// Nanosecond-precision stat mtime as i64 (fast-path and staleness key).
/// Nanoseconds close the same-second, same-size edit hole that silently kept
/// a stale index.
pub fn stat_mtime(path: &Path) -> Option<i64> {
    fs::metadata(path).ok().and_then(|m| metadata_mtime(&m))
}

// ---------------------------------------------------------------------------
// Project memory store (`.engram/memory.db`) — companion design:
// docs/architecture/memory-store.md. All memory.db
// lifecycle lives here so the write-confinement allowlist stays unchanged.
// Pragma regime (deliberately NOT the index build's OFF/OFF/EXCLUSIVE — the
// design's Storage note): default rollback journal, synchronous = FULL, and a
// busy_timeout, because memory is primary data with concurrent agent writers.
// ---------------------------------------------------------------------------
