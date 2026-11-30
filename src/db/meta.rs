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
fn fallback_counter_sql(key: &str) -> &'static str {
    match key {
        meta_keys::FILE_COUNT => "SELECT COUNT(*) FROM files",
        meta_keys::SYMBOL_COUNT => "SELECT COUNT(*) FROM symbols",
        meta_keys::EDGE_COUNT => "SELECT COUNT(*) FROM edges",
        meta_keys::EDGE_CALLS => "SELECT COUNT(*) FROM edges WHERE kind = 'calls'",
        meta_keys::EDGE_IMPORTS => "SELECT COUNT(*) FROM edges WHERE kind = 'imports'",
        meta_keys::EDGE_INHERITS => "SELECT COUNT(*) FROM edges WHERE kind = 'inherits'",
        meta_keys::PARSE_ERROR_COUNT => "SELECT COALESCE(SUM(parse_status != 'ok'), 0) FROM files",
        meta_keys::UNRESOLVED_CALLEE_COUNT => "SELECT COALESCE(SUM(unresolved), 0) FROM files",
        _ => "SELECT 0",
    }
}

/// Counter value for `key`: the build-time meta entry when present, else the
/// registered fallback COUNT (pre-counter index).
pub(crate) fn meta_count(conn: &Connection, key: &str) -> Result<i64> {
    if let Some(v) = meta_get(conn, key).and_then(|v| v.parse::<i64>().ok()) {
        return Ok(v);
    }
    let sql = fallback_counter_sql(key);
    Ok(conn.query_row(sql, [], |r| r.get(0))?)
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

/// Upper bound on the `.git/HEAD` read: the file holds one short line, and a
/// larger file is not a git HEAD this reader trusts.
const MAX_HEAD_BYTES: u64 = 4096;
/// Upper bound on one ref file read (a 40- or 64-character object name plus a
/// newline; the cap leaves room for CRLF and whitespace).
const MAX_REF_BYTES: u64 = 128;

/// True for a full object name: 40 hex characters (SHA-1) or 64 (SHA-256).
fn is_object_name(value: &str) -> bool {
    matches!(value.len(), 40 | 64) && value.bytes().all(|b| b.is_ascii_hexdigit())
}

/// A `ref:` target must stay inside the repository's ref storage. Refuse
/// traversal, absolute paths, Windows separators, and empty segments before any
/// join, so a hostile HEAD cannot redirect the read outside the `.git`
/// directory.
fn safe_refname(rel: &str) -> bool {
    rel.starts_with("refs/")
        && !rel.contains('\\')
        && rel
            .split('/')
            .all(|seg| !seg.is_empty() && seg != "." && seg != "..")
}

/// Read the object name from one loose ref file, confined to `<base>/refs`.
/// The canonicalized target must stay under the canonicalized refs root, so a
/// symlinked ref that points elsewhere answers `None`.
fn loose_ref_sha(base: &Path, rel: &str) -> Option<String> {
    // The refs root itself must be a real directory: a symlinked `refs/` could
    // redirect every contained ref outside the repository.
    let refs = base.join("refs");
    let symlinked = fs::symlink_metadata(&refs)
        .map(|m| m.file_type().is_symlink())
        .unwrap_or(true);
    if symlinked {
        return None;
    }
    let refs_root = fs::canonicalize(&refs).ok()?;
    let real = fs::canonicalize(base.join(rel)).ok()?;
    if !real.starts_with(&refs_root) {
        return None;
    }
    crate::walk::read_capped(&real, MAX_REF_BYTES)
        .map(|s| s.trim().to_string())
        .filter(|s| is_object_name(s))
}

/// Resolve `HEAD` from the git directory layout without spawning a process.
/// `None` for a missing/oversized/symlinked HEAD, a malformed `ref:` line, a
/// packed or unborn ref, or a submodule pointer.
fn head_from_git_dirs(root: &Path) -> Option<String> {
    let (git_dir, common_dir) = crate::repo::resolve_git_dirs(root)?;
    let head = crate::walk::read_capped(&git_dir.join("HEAD"), MAX_HEAD_BYTES)?;
    let head = head.trim();
    if is_object_name(head) {
        // Detached HEAD: the file already holds the object name.
        return Some(head.to_string());
    }
    let rel = head.strip_prefix("ref:")?.trim();
    if !safe_refname(rel) {
        return None;
    }
    // Worktree-local ref storage lives beside the worktree's HEAD; everything
    // else resolves against the shared common directory.
    let base = if rel.starts_with("refs/bisect/") || rel.starts_with("refs/worktree/") {
        git_dir.as_path()
    } else {
        common_dir.as_path()
    };
    loose_ref_sha(base, rel)
}

/// The repository's current revision: the object name named by `.git/HEAD`,
/// read directly (no `git` process) and falling back to `git rev-parse HEAD`
/// for packed refs, unborn branches, submodules, and non-repositories.
/// `"unknown"` when git cannot answer at all.
pub fn read_head_sha(root: &Path) -> String {
    if let Some(sha) = head_from_git_dirs(root) {
        return sha;
    }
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::test_support::{make_dir_all, remove_tree, stripped_git, temp_root, write_file};

    const SHA_A: &str = "1111111111111111111111111111111111111111";
    const SHA_B: &str = "2222222222222222222222222222222222222222";

    /// One synthetic loose ref: `.git/HEAD` names `refs/heads/main`, which
    /// holds `sha`.
    fn loose_repo(name: &str, sha: &str) -> std::path::PathBuf {
        let root = temp_root(name);
        let dir = root.join(".git");
        make_dir_all(dir.join("refs/heads")).unwrap();
        write_file(dir.join("HEAD"), b"ref: refs/heads/main\n").unwrap();
        write_file(dir.join("refs/heads/main"), format!("{sha}\n").as_bytes()).unwrap();
        root
    }

    fn git_in(dir: &Path, args: &[&str]) -> String {
        let out = stripped_git()
            .current_dir(dir)
            .args([
                "-c",
                "user.name=fixture",
                "-c",
                "user.email=fixture@example.invalid",
            ])
            .args(args)
            .output()
            .unwrap();
        assert!(out.status.success(), "git {args:?} failed: {out:?}");
        String::from_utf8_lossy(&out.stdout).trim().to_string()
    }

    #[test]
    fn read_head_sha_worktree_detached_packed_non_git() {
        // Ordinary repository: a `ref:` HEAD resolved through the loose ref.
        let root = loose_repo("head-ordinary", SHA_A);
        assert_eq!(read_head_sha(&root), SHA_A);

        // Detached HEAD: the file already holds the object name.
        write_file(root.join(".git/HEAD"), format!("{SHA_A}\n").as_bytes()).unwrap();
        assert_eq!(read_head_sha(&root), SHA_A);
        remove_tree(&root);

        // Linked worktree: HEAD lives in the private admin directory while the
        // shared ref storage lives in the common directory.
        let main = temp_root("head-wt-main");
        let admin = main.join(".git/worktrees/wt");
        make_dir_all(&admin).unwrap();
        make_dir_all(main.join(".git/refs/heads")).unwrap();
        write_file(admin.join("HEAD"), b"ref: refs/heads/main\n").unwrap();
        write_file(
            main.join(".git/refs/heads/main"),
            format!("{SHA_B}\n").as_bytes(),
        )
        .unwrap();
        let wt = temp_root("head-wt");
        write_file(
            wt.join(".git"),
            format!("gitdir: {}\n", admin.display()).as_bytes(),
        )
        .unwrap();
        assert_eq!(read_head_sha(&wt), SHA_B);
        remove_tree(&main);
        remove_tree(&wt);

        // Packed ref: no loose ref file exists, so the direct reader declines
        // and the git fallback answers the same object name.
        let packed = temp_root("head-packed");
        git_in(&packed, &["init", "-q"]);
        write_file(packed.join("a.txt"), b"x\n").unwrap();
        git_in(&packed, &["add", "."]);
        git_in(&packed, &["commit", "-q", "-m", "one"]);
        git_in(&packed, &["pack-refs", "--all"]);
        let expected = git_in(&packed, &["rev-parse", "HEAD"]);
        assert!(is_object_name(&expected), "{expected}");
        assert!(
            head_from_git_dirs(&packed).is_none(),
            "a packed ref has no loose file; the direct reader must decline"
        );
        assert_eq!(read_head_sha(&packed), expected);
        remove_tree(&packed);

        // Non-repository: no git answer at all.
        let plain = temp_root("head-plain");
        assert_eq!(read_head_sha(&plain), "unknown");
        remove_tree(&plain);
    }

    #[test]
    fn head_reader_refuses_traversal_and_symlinked_files() {
        let root = loose_repo("head-hostile", SHA_A);
        // Traversal out of the refs tree: refused before any path join.
        write_file(root.join(".git/HEAD"), b"ref: ../../etc/passwd\n").unwrap();
        assert!(head_from_git_dirs(&root).is_none());
        // Absolute path: refused.
        write_file(root.join(".git/HEAD"), b"ref: /etc/passwd\n").unwrap();
        assert!(head_from_git_dirs(&root).is_none());

        // Symlinked HEAD: refused, even when the target holds a valid name.
        let target = root.join("elsewhere");
        write_file(&target, format!("{SHA_A}\n").as_bytes()).unwrap();
        let head = root.join(".git/HEAD");
        crate::db::test_support::unlink_fixture(&head).unwrap();
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(&target, &head).unwrap();
            assert!(head_from_git_dirs(&root).is_none());
        }
        remove_tree(&root);
    }

    #[test]
    fn dangling_and_submodule_pointers_decline() {
        // A `.git` pointer into `.git/modules/<name>` is a submodule, not a
        // worktree the reader understands.
        let main = temp_root("head-submodule");
        make_dir_all(main.join(".git/modules/sub")).unwrap();
        let sub = temp_root("head-submodule-wt");
        write_file(
            sub.join(".git"),
            format!("gitdir: {}\n", main.join(".git/modules/sub").display()).as_bytes(),
        )
        .unwrap();
        assert!(head_from_git_dirs(&sub).is_none());
        remove_tree(&main);
        remove_tree(&sub);
    }
}
