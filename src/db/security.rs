//! Confinement hardening: owner-only POSIX modes and the git-provenance gate
//! for repo-local `.engram/` state. No write primitives live here — directory
//! creation stays in `db.rs`, and this module only adjusts modes and inspects
//! git-tracked status.

use super::*;

/// Restrict a confinement directory or file (`0700` dir, `0600` file) on Unix
/// so a permissive umask does not expose private notes or telemetry.
#[cfg(unix)]
pub(crate) fn harden_mode(path: &Path, mode: u32) -> Result<()> {
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(path, fs::Permissions::from_mode(mode))?;
    Ok(())
}

#[cfg(not(unix))]
pub(crate) fn harden_mode(_: &Path, _: u32) -> Result<()> {
    Ok(())
}

/// Reject a symlinked path before any write or open: a symlink can redirect
/// every later operation outside the intended confinement root.
pub(crate) fn reject_symlink(path: &Path, label: &str) -> Result<()> {
    // Strip trailing path separators so `/tmp/sym/` checks the symlink itself,
    // not the directory it resolves to.
    let target = strip_trailing_seps(path);
    if let Ok(meta) = fs::symlink_metadata(target) {
        if meta.file_type().is_symlink() {
            return Err(EgError::Internal(format!(
                "refusing symlinked {label}: {}",
                target.display()
            )));
        }
    }
    Ok(())
}

fn strip_trailing_seps(path: &Path) -> &Path {
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStrExt;
        let bytes = path.as_os_str().as_bytes();
        let trimmed = match bytes.iter().rposition(|&b| b != b'/') {
            Some(pos) => &bytes[..=pos],
            None => bytes, // all slashes ("/")
        };
        Path::new(std::ffi::OsStr::from_bytes(trimmed))
    }
    #[cfg(not(unix))]
    {
        path
    }
}

/// Reject a symlinked or non-regular journal file. `File::open` follows a
/// symlink; local usage/dashboard/monitor reads must not render another
/// repository's journal through one.
pub(crate) fn reject_unsafe_journal(root: &Path) -> Result<()> {
    let dir = eg_dir(root);
    reject_symlink(&dir, ".engram directory")?;
    for name in [
        "usage.log",
        "usage.log.1",
        "usage.lock",
        "usage.rollup.jsonl",
    ] {
        reject_unsafe_journal_file(&dir.join(name))?;
    }
    reject_tracked_eg_dir(root)
}

pub(crate) fn reject_unsafe_journal_file(path: &Path) -> Result<()> {
    if let Some(parent) = path.parent() {
        reject_symlink(parent, ".engram directory")?;
    }
    if let Ok(meta) = fs::symlink_metadata(path) {
        if meta.file_type().is_symlink() || !meta.is_file() {
            return Err(EgError::Internal(format!(
                "refusing unsafe journal file: {}",
                path.display()
            )));
        }
    }
    Ok(())
}

/// Create or validate the machine-wide confinement directory and keep it
/// owner-only. The repo-local `.engram/` is left at the project's own mode:
/// several developers can share one working tree.
pub(crate) fn ensure_global_dir(path: &Path) -> Result<()> {
    ensure_dir_validated(path, "global .engram directory", true)?;
    harden_mode(path, 0o700)
}

/// Provenance gate for repo-local state. A repository that commits `.engram/`
/// hands every querying agent attacker-authored memories and index rows, so a
/// tracked confinement directory is rejected (exit 2) instead of trusted.
///
/// Uses a short-lived process-local cache (5s TTL, 64-entry cap) keyed by
/// canonicalized `root` and invalidated by `.git/index` mtime so `git add`,
/// checkout, or a branch switch takes effect immediately without spawning `git`
/// on every query. A failed probe still means "not tracked" (a broken git must
/// not brick local queries).
pub(crate) fn reject_tracked_eg_dir(root: &Path) -> Result<()> {
    use std::collections::HashMap;
    use std::sync::{Mutex, OnceLock};
    use std::time::{Duration, Instant};

    const TTL: Duration = Duration::from_secs(5);
    const MAX_ENTRIES: usize = 64;
    type CacheEntry = (Instant, Option<i64>, bool);
    static CACHE: OnceLock<Mutex<HashMap<PathBuf, CacheEntry>>> = OnceLock::new();

    let dir = eg_dir(root);
    if !dir.exists() {
        return Ok(());
    }

    let key = fs::canonicalize(root).unwrap_or_else(|_| root.to_path_buf());
    let index_path = super::git_index::index_file_path(&key);
    let idx_mtime = index_path.as_deref().and_then(stat_mtime);
    let cache = CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    if let Ok(guard) = cache.lock() {
        if let Some((at, cached_mtime, tracked)) = guard.get(&key) {
            let valid = if idx_mtime.is_some() {
                *cached_mtime == idx_mtime
            } else {
                at.elapsed() < TTL && cached_mtime.is_none()
            };
            if valid {
                return if *tracked {
                    Err(EgError::Security(tracked_detail()))
                } else {
                    Ok(())
                };
            }
        }
    }

    let tracked = index_path
        .as_deref()
        .and_then(|p| super::git_index::probe_tracked_engram_dirc(root, p))
        .unwrap_or_else(|| git_tracked_engram(root).is_some());
    if let Ok(mut guard) = cache.lock() {
        if guard.len() >= MAX_ENTRIES && !guard.contains_key(&key) {
            guard.retain(|_, (at, _, _)| at.elapsed() < TTL);
            if guard.len() >= MAX_ENTRIES {
                guard.clear();
            }
        }
        guard.insert(key, (Instant::now(), idx_mtime, tracked));
    }

    if tracked {
        Err(EgError::Security(tracked_detail()))
    } else {
        Ok(())
    }
}

/// `git ls-files` over the confinement directory. The `:(icase)` pathspec is
/// required on case-insensitive filesystems: a tracked `.ENGRAM/index.db`
/// resolves to the same directory as `.engram/`, but a case-sensitive
/// pathspec returns no rows and would let the planted index through.
/// No git, no repository, or a failing git means "not tracked".
///
/// Every `GIT_*` variable is stripped from the child: a caller that already
/// runs inside a git context (a hook with `GIT_DIR` set, a nested checkout)
/// would otherwise hijack this probe and attribute another repository's
/// index to `root`, rejecting unrelated directories as tracked.
fn git_tracked_engram(root: &Path) -> Option<String> {
    let mut command =
        crate::repo::clean_git_command(Some(root), &["ls-files", "-z", "--", ":(icase).engram"]);
    let out = command.output().ok()?;
    if !out.status.success() || out.stdout.is_empty() {
        return None;
    }
    // `:(icase)` also matches an unrelated `.ENGRAM/` on a case-sensitive
    // filesystem. Confirm a case variant resolves to the same directory as
    // `.engram/` before rejecting it.
    let canonical_eg = fs::canonicalize(eg_dir(root)).ok();
    for entry in out
        .stdout
        .split(|byte| *byte == 0)
        .filter(|p| !p.is_empty())
    {
        let first = entry.split(|byte| *byte == b'/').next().unwrap_or(entry);
        if first == b".engram" {
            return Some(tracked_detail());
        }
        if first.eq_ignore_ascii_case(b".engram") {
            let variant = root.join(String::from_utf8_lossy(first).as_ref());
            if canonical_eg.is_some() && fs::canonicalize(&variant).ok() == canonical_eg {
                return Some(tracked_detail());
            }
        }
    }
    None
}

fn tracked_detail() -> String {
    ".engram/ contains git-tracked files — untrack and remove to prevent malicious memory injection"
        .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::test_support::{make_dir_all, remove_tree, stripped_git, temp_root, write_file};

    #[test]
    fn tracked_cache_hits_and_invalidates_when_git_index_changes() {
        let dir = temp_root("sec-cache");
        make_dir_all(dir.join(".engram")).unwrap();
        write_file(dir.join(".engram/index.db"), b"x").unwrap();
        let init = stripped_git()
            .arg("-C")
            .arg(&dir)
            .args(["init", "-q"])
            .status();
        if !matches!(init, Ok(status) if status.success()) {
            remove_tree(&dir);
            return;
        }
        reject_tracked_eg_dir(&dir).expect("initial untracked check");
        reject_tracked_eg_dir(&dir).expect("cached untracked check");

        let add = stripped_git()
            .arg("-C")
            .arg(&dir)
            .args(["add", "-f", ".engram/index.db"])
            .status()
            .unwrap();
        assert!(add.success());
        assert!(matches!(
            reject_tracked_eg_dir(&dir),
            Err(EgError::Security(_))
        ));
        remove_tree(&dir);
    }
}
