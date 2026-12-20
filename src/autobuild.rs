//! Opt-in lazy index build and refresh: one synchronous
//! [`crate::build::run_build`] when a query finds no `.engram/index.db`, or when
//! the answer shows the index is behind the working tree (a result file changed
//! since the build, or a supported source file is not indexed yet). Gated by
//! `EG_AUTO_BUILD` so a human shell never writes state implicitly, and bounded
//! by `EG_AUTO_BUILD_MAX_FILES` so a pathological tree cannot turn a query into
//! a long indexing job.
//!
//! Contract: the caller invokes this after an [`EgError::NoIndex`] failure
//! ([`build_if_missing`]) or after a stale or unindexed answer
//! ([`refresh_if_stale`]), the attempt happens once per invocation, and every
//! build failure is swallowed (the original answer stands). No daemon, no
//! watcher, no hook: the build is synchronous and makes no network access.

use std::path::Path;

use crate::error::Result;

/// Opt-in gate. Unset, `0`, empty, or any other value keeps today's behaviour.
const GATE_ENV: &str = "EG_AUTO_BUILD";

/// Upper bound on indexed files for a lazy build. Larger trees keep the
/// fast exit-1 answer instead of paying an unbounded indexing cost.
const CAP_ENV: &str = "EG_AUTO_BUILD_MAX_FILES";

const DEFAULT_FILE_CAP: usize = 50_000;

/// Proactive TTL (seconds) before an index-backed query runs a fast
/// stat-only incremental refresh (`0` disables TTL checks).
const TTL_ENV: &str = "EG_AUTO_BUILD_TTL_SECS";
const DEFAULT_TTL_SECS: u64 = 300;

/// Parse-error-rate abort identical to the CLI default, so an auto-build cannot
/// publish an index a manual `eg build` would have rejected.
const MAX_PARSE_ERROR_RATE: f64 = 0.05;

fn gate_value(raw: Option<&str>, agent_env: bool) -> bool {
    match raw {
        Some("1") | Some("true") => true,
        Some(_) => false,
        None => agent_env,
    }
}

fn cap_value(raw: Option<&str>) -> usize {
    raw.and_then(|v| v.trim().parse::<usize>().ok())
        .filter(|n| *n > 0)
        .unwrap_or(DEFAULT_FILE_CAP)
}

fn ttl_value(raw: Option<&str>) -> u64 {
    raw.and_then(|v| v.trim().parse::<u64>().ok())
        .unwrap_or(DEFAULT_TTL_SECS)
}

fn ttl_secs() -> u64 {
    ttl_value(std::env::var(TTL_ENV).ok().as_deref())
}

/// True when the process was started with the lazy-build gate enabled, or
/// implicitly inside a coding-agent context unless opted out (`0`).
pub fn enabled() -> bool {
    gate_value(
        std::env::var(GATE_ENV).ok().as_deref(),
        crate::journal::has_agent_context(),
    )
}

fn file_cap() -> usize {
    cap_value(std::env::var(CAP_ENV).ok().as_deref())
}

/// Build the index for `root_arg` when it is missing, inside the size cap.
///
/// Returns `true` only when a fresh index is on disk and the caller should retry
/// its query. Every other outcome (gate off, root unresolved, tree too large,
/// lock busy, build failure) returns `false` without touching stdout/stderr.
pub fn build_if_missing(root_arg: Option<&Path>) -> bool {
    if !enabled() {
        return false;
    }
    let Ok(root) = crate::walk::discover_root(root_arg) else {
        return false;
    };
    // Cheap pre-check: a concurrent process may have published the index since
    // the failed query, and a present-but-skewed index must stay exit 5.
    if crate::db::db_path(&root).exists() {
        return false;
    }
    let Ok(stats) = crate::walk::walk(&root, &crate::walk::source_exts()) else {
        return false;
    };
    if stats.files.len() > file_cap() {
        return false;
    }
    let Ok(()) = build(&root) else {
        return false;
    };
    true
}

/// True when the rendered answer says result files changed since the build.
pub fn answer_is_stale(stdout: &str, stderr: &str) -> bool {
    const MARKER: &str = "result files changed since build";
    stdout.contains(MARKER) || stderr.contains(MARKER)
}

/// True for a miss that a fresher index could turn into a hit: a supported
/// source file the index has not seen (`path '<file>' not indexed`), or a
/// symbol the index does not know (`symbol '<name>' not in index`), which is
/// often a function written after the last build. The refresh is one stat-only
/// no-op when nothing changed, so a genuinely unknown name stays cheap.
pub fn is_refreshable_miss(err: &crate::error::EgError) -> bool {
    let crate::error::EgError::NoResults(msg) = err else {
        return false;
    };
    if msg.starts_with("symbol '") && msg.contains("' not in index") {
        return true;
    }
    let Some(raw) = extract_unindexed_path(msg) else {
        return false;
    };
    let file = strip_line_suffix(raw);
    Path::new(file)
        .extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| crate::walk::source_exts().contains(&ext))
}

fn extract_unindexed_path(msg: &str) -> Option<&str> {
    if let Some(file) = msg
        .strip_prefix("path '")
        .and_then(|rest| rest.strip_suffix("' not indexed"))
    {
        return Some(file);
    }
    if let Some(file) = msg
        .strip_prefix("path is not indexed: ")
        .and_then(|rest| rest.strip_suffix("; run eg build"))
    {
        return Some(file);
    }
    msg.strip_prefix("path not found/not indexed: ")
}

fn strip_line_suffix(raw: &str) -> &str {
    match raw.rsplit_once(':') {
        Some((file, line))
            if !file.is_empty() && !line.is_empty() && line.chars().all(|c| c.is_ascii_digit()) =>
        {
            file
        }
        _ => raw,
    }
}

/// Run one incremental build when an index already exists. `true` only when
/// the build finished and the caller should retry its query.
///
/// An absent index is [`build_if_missing`]'s job, and a corrupt one stays an
/// error: the refresh only repairs staleness.
pub fn refresh_if_stale(root_arg: Option<&Path>) -> bool {
    if !enabled() {
        return false;
    }
    let Ok(root) = crate::walk::discover_root(root_arg) else {
        return false;
    };
    if !crate::db::db_path(&root).exists() {
        return false;
    }
    let Ok(stats) = crate::walk::walk(&root, &crate::walk::source_exts()) else {
        return false;
    };
    if stats.files.len() > file_cap() {
        return false;
    }
    build(&root).is_ok()
}

/// Run one incremental build when the last build timestamp (`build.lock`
/// mtime, falling back to `index.db`) is older than `EG_AUTO_BUILD_TTL_SECS`.
pub fn refresh_if_expired(root_arg: Option<&Path>) -> bool {
    let ttl = ttl_secs();
    if ttl == 0 || !enabled() {
        return false;
    }
    let Ok(root) = crate::walk::discover_root(root_arg) else {
        return false;
    };
    let db = crate::db::db_path(&root);
    if !db.exists() {
        return false;
    }
    let stamp = crate::db::eg_dir(&root).join("build.lock");
    let mtime = std::fs::metadata(&stamp)
        .or_else(|_| std::fs::metadata(&db))
        .and_then(|m| m.modified())
        .ok();
    let Some(mtime) = mtime else {
        return false;
    };
    if !mtime.elapsed().is_ok_and(|d| d.as_secs() >= ttl) {
        return false;
    }
    let Ok(stats) = crate::walk::walk(&root, &crate::walk::source_exts()) else {
        return false;
    };
    if stats.files.len() > file_cap() {
        return false;
    }
    build(&root).is_ok()
}

/// Replace a schema-skewed or corrupt `.engram/index.db` when `EG_AUTO_BUILD`
/// is enabled. Uses `force = true` so the DB is replaced atomically without
/// probing.
pub fn rebuild_index_force(root_arg: Option<&Path>) -> bool {
    if !enabled() {
        return false;
    }
    let Ok(root) = crate::walk::discover_root(root_arg) else {
        return false;
    };
    if !crate::db::db_path(&root).exists() {
        return false;
    }
    let Ok(stats) = crate::walk::walk(&root, &crate::walk::source_exts()) else {
        return false;
    };
    if stats.files.len() > file_cap() {
        return false;
    }
    build_with_force(&root, true).is_ok()
}

fn build(root: &Path) -> Result<()> {
    build_with_force(root, false)
}

fn build_with_force(root: &Path, force: bool) -> Result<()> {
    crate::build::run_build_quiet(Some(root), force, MAX_PARSE_ERROR_RATE)?;
    // The MCP process caches read-only connections; drop any entry stamped
    // before this build so the retry opens the new file.
    crate::db::evict_mcp_cache(Some(root));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gate_accepts_only_the_documented_values() {
        assert!(gate_value(Some("1"), false));
        assert!(gate_value(Some("true"), false));
        assert!(!gate_value(None, false));
        assert!(gate_value(None, true));
        assert!(!gate_value(Some("0"), true));
        assert!(!gate_value(Some("0"), false));
        assert!(!gate_value(Some("yes"), true));
        assert!(!gate_value(Some(""), true));
    }

    #[test]
    fn refreshable_misses_are_new_sources_and_unknown_symbols_only() {
        use crate::error::EgError;
        assert!(is_refreshable_miss(&EgError::not_indexed("src/new.rs")));
        assert!(is_refreshable_miss(&EgError::not_indexed("a/b/page.tsx")));
        assert!(!is_refreshable_miss(&EgError::not_indexed("data.bin")));
        assert!(!is_refreshable_miss(&EgError::not_indexed("Makefile")));
        let unknown = EgError::NoResults("symbol 'fresh' not in index".into());
        assert!(is_refreshable_miss(&unknown));
        assert!(is_refreshable_miss(&EgError::NoResults(
            "path is not indexed: src/new.py; run eg build".into()
        )));
        assert!(!is_refreshable_miss(&EgError::NoResults(
            "path is not indexed: data.bin; run eg build".into()
        )));
        assert!(is_refreshable_miss(&EgError::NoResults(
            "path not found/not indexed: src/new.py:12".into()
        )));
        assert!(is_refreshable_miss(&EgError::NoResults(
            "path not found/not indexed: src/new.py".into()
        )));
        assert!(!is_refreshable_miss(&EgError::NoResults(
            "path not found/not indexed: notes.txt:3".into()
        )));
        let other = EgError::NoResults("no callers".into());
        assert!(!is_refreshable_miss(&other));
    }

    #[test]
    fn stale_marker_is_found_on_either_stream() {
        let header = "eg: 1 of 2 result files changed since build — run eg build";
        assert!(answer_is_stale(header, ""));
        assert!(answer_is_stale("", header));
        assert!(!answer_is_stale("src/a.rs:1 f", "eg: 3ms"));
    }

    #[test]
    fn cap_falls_back_on_absent_or_invalid_values() {
        assert_eq!(cap_value(None), DEFAULT_FILE_CAP);
        assert_eq!(cap_value(Some("10")), 10);
        assert_eq!(cap_value(Some(" 7 ")), 7);
        assert_eq!(cap_value(Some("0")), DEFAULT_FILE_CAP);
        assert_eq!(cap_value(Some("-3")), DEFAULT_FILE_CAP);
        assert_eq!(cap_value(Some("many")), DEFAULT_FILE_CAP);
    }

    #[test]
    fn ttl_falls_back_on_absent_or_invalid_values() {
        assert_eq!(ttl_value(None), DEFAULT_TTL_SECS);
        assert_eq!(ttl_value(Some("0")), 0);
        assert_eq!(ttl_value(Some(" 60 ")), 60);
        assert_eq!(ttl_value(Some("-5")), DEFAULT_TTL_SECS);
        assert_eq!(ttl_value(Some("bad")), DEFAULT_TTL_SECS);
    }
}
