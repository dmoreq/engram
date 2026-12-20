//! Process-local DIRC working-tree stat cache and diff cache shared by
//! `impact --diff` and `reuse` YAGNI diff-scoping. Fails closed to `None`
//! on untracked files, racy-git timestamps, unborn HEAD, DIRC v4, or
//! directory/ignore changes so callers fall back to `git` seamlessly.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

use crate::db::DircEntry;
use crate::error::{EgError, Result};

struct CachedDircState {
    root: PathBuf,
    head_oid: String,
    idx_mtime_ns: i64,
    idx_mtime_sec: i64,
    entries: HashMap<String, DircEntry>,
    staged: HashSet<String>,
    ignore_stamps: Vec<(PathBuf, Option<(u64, i64)>)>,
    dir_mtimes: Vec<(PathBuf, i64)>,
    clean_tree_verified: bool,
}

struct CachedDiffText {
    root: PathBuf,
    head_oid: String,
    idx_mtime_ns: i64,
    dirty_stamps: Vec<(String, u64, i64)>,
    text: String,
}

static DIRC_STATE_CACHE: OnceLock<Mutex<Option<CachedDircState>>> = OnceLock::new();
static DIFF_TEXT_CACHE: OnceLock<Mutex<Option<CachedDiffText>>> = OnceLock::new();

fn path_stamp(path: &Path) -> Option<(u64, i64)> {
    let meta = std::fs::symlink_metadata(path).ok()?;
    let mtime = crate::db::metadata_mtime(&meta)?;
    Some((meta.len(), mtime))
}

fn collect_ignore_stamps(
    canon_root: &Path,
    dirs: &[(PathBuf, i64)],
) -> Vec<(PathBuf, Option<(u64, i64)>)> {
    let mut out = Vec::with_capacity(dirs.len() + 1);
    for (d, _) in dirs {
        let ig = d.join(".gitignore");
        if ig.exists() || d == canon_root {
            out.push((ig.clone(), path_stamp(&ig)));
        }
    }
    if let Some((_, common_dir)) = crate::repo::resolve_git_dirs(canon_root) {
        let excl = common_dir.join("info/exclude");
        out.push((excl.clone(), path_stamp(&excl)));
    }
    out
}

fn collect_dir_mtimes(canon_root: &Path) -> Option<Vec<(PathBuf, i64)>> {
    let mut builder = ignore::WalkBuilder::new(canon_root);
    builder.hidden(false);
    builder.filter_entry(|entry| {
        let name = entry.file_name().to_str().unwrap_or("");
        name != ".git" && name != ".engram"
    });
    let mut out = Vec::new();
    for entry in builder.build() {
        let Ok(e) = entry else {
            return None;
        };
        if e.file_type().is_some_and(|ft| ft.is_dir()) {
            let p = e.into_path();
            let mtime = crate::db::stat_mtime(&p)?;
            out.push((p, mtime));
        }
    }
    Some(out)
}

fn load_staged_paths(root: &Path) -> Option<HashSet<String>> {
    let out = crate::repo::git_cmd(
        root,
        &["diff-index", "--cached", "--name-only", "-z", "HEAD"],
    )?;
    Some(
        String::from_utf8_lossy(&out.stdout)
            .split('\0')
            .filter(|s| !s.is_empty())
            .map(|s| s.replace('\\', "/"))
            .collect(),
    )
}

fn with_dirc_state<T>(root: &Path, f: impl FnOnce(&CachedDircState) -> Option<T>) -> Option<T> {
    let canon_root = std::fs::canonicalize(root).ok()?;
    let head_oid = crate::repo::resolve_head_oid(&canon_root)?;
    let idx_path = crate::db::index_file_path(&canon_root)?;
    let idx_mtime_ns = crate::db::stat_mtime(&idx_path)?;
    let cell = DIRC_STATE_CACHE.get_or_init(|| Mutex::new(None));
    {
        let guard = cell.lock().ok()?;
        if let Some(state) = guard.as_ref() {
            if state.root == canon_root
                && state.head_oid == head_oid
                && state.idx_mtime_ns == idx_mtime_ns
            {
                return f(state);
            }
        }
    }

    let (idx_mtime_sec, raw_entries) = crate::db::read_dirc_entries(&canon_root)?;
    let staged = load_staged_paths(&canon_root)?;
    let mut entries = HashMap::with_capacity(raw_entries.len());
    for e in raw_entries {
        entries.insert(e.path.clone(), e);
    }
    let dir_mtimes = collect_dir_mtimes(&canon_root)?;
    let ignore_stamps = collect_ignore_stamps(&canon_root, &dir_mtimes);
    let state = CachedDircState {
        root: canon_root,
        head_oid,
        idx_mtime_ns,
        idx_mtime_sec,
        entries,
        staged,
        ignore_stamps,
        dir_mtimes,
        clean_tree_verified: false,
    };
    let res = f(&state);
    if let Ok(mut guard) = cell.lock() {
        *guard = Some(state);
    }
    res
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum DircDirtyState {
    Clean,
    Racy,
    Dirty,
}

fn classify_entry(state: &CachedDircState, path: &str, entry: &DircEntry) -> DircDirtyState {
    if state.staged.contains(path) {
        return DircDirtyState::Dirty;
    }
    let Ok(meta) = std::fs::symlink_metadata(state.root.join(path)) else {
        return DircDirtyState::Dirty;
    };
    if meta.file_type().is_symlink() || !meta.is_file() || meta.len() != entry.size as u64 {
        return DircDirtyState::Dirty;
    }
    let Some(mtime_ns) = crate::db::metadata_mtime(&meta) else {
        return DircDirtyState::Dirty;
    };
    let sec = (mtime_ns / 1_000_000_000) as u32;
    let nsec = (mtime_ns % 1_000_000_000) as u32;
    if sec != entry.mtime_sec || nsec != entry.mtime_nsec {
        return DircDirtyState::Dirty;
    }
    // Same second as .git/index (or smudged size==0): stat alone cannot prove
    // cleanliness, so flag as racy rather than definitively dirty.
    if (entry.mtime_sec as i64) >= state.idx_mtime_sec || entry.size == 0 {
        return DircDirtyState::Racy;
    }
    DircDirtyState::Clean
}

fn entry_is_dirty(state: &CachedDircState, path: &str, entry: &DircEntry) -> bool {
    classify_entry(state, path, entry) != DircDirtyState::Clean
}

/// Fast working-tree dirty boolean for `engine.index.working_tree_dirty`.
/// Uses the pure-Rust DIRC stat fast path in steady state (0 subprocesses),
/// and verifies only racy-git entries via `git --literal-pathspecs diff-index
/// --quiet HEAD -- <paths>` when written in the same second as `.git/index`.
pub(crate) fn has_dirty_tracked_paths(root: &Path) -> Option<bool> {
    let outcome = with_dirc_state(root, |state| {
        for path in &state.staged {
            if crate::parse::Lang::from_rel(path).is_some()
                && !state.entries.contains_key(path.as_str())
            {
                return Some((true, Vec::new()));
            }
        }
        let mut racy = Vec::new();
        for (path, entry) in &state.entries {
            if crate::parse::Lang::from_rel(path).is_none() {
                continue;
            }
            match classify_entry(state, path, entry) {
                DircDirtyState::Dirty => return Some((true, Vec::new())),
                DircDirtyState::Racy => racy.push(path.clone()),
                DircDirtyState::Clean => {}
            }
        }
        Some((false, racy))
    })?;
    if outcome.0 {
        return Some(true);
    }
    if outcome.1.is_empty() {
        return Some(false);
    }
    for chunk in outcome.1.chunks(200) {
        let mut cmd = crate::repo::clean_git_command(
            Some(root),
            &["--literal-pathspecs", "diff-index", "--quiet", "HEAD", "--"],
        );
        cmd.args(chunk);
        match cmd.status() {
            Ok(status) if status.code() == Some(0) => {}
            Ok(status) if status.code() == Some(1) => return Some(true),
            _ => return None,
        }
    }
    Some(false)
}

/// Fast working-tree dirty-file probe over DIRC entries.
/// When `filter_paths` is `None`, only checks tracked files (never untracked);
/// when `Some(paths)`, returns `None` if any requested path is not in DIRC.
pub(crate) fn dirty_tracked_paths_fast(
    root: &Path,
    filter_paths: Option<&[String]>,
) -> Option<Vec<String>> {
    with_dirc_state(root, |state| {
        if let Some(paths) = filter_paths {
            let mut dirty = Vec::new();
            for p in paths {
                let entry = state.entries.get(p.as_str())?;
                if entry_is_dirty(state, p, entry) {
                    dirty.push(p.clone());
                }
            }
            return Some(dirty);
        }

        let mut dirty = Vec::new();
        for (path, entry) in &state.entries {
            if crate::parse::Lang::from_rel(path).is_some() && entry_is_dirty(state, path, entry) {
                dirty.push(path.clone());
            }
        }
        for path in &state.staged {
            if crate::parse::Lang::from_rel(path).is_some()
                && !state.entries.contains_key(path.as_str())
            {
                dirty.push(path.clone());
            }
        }
        dirty.sort();
        dirty.dedup();
        Some(dirty)
    })
}

/// True only when a prior `git status` in this process proved 0 dirty/untracked
/// files AND `.git/index`, `HEAD`, ignore files, and all tracked dirs match.
pub(crate) fn is_verified_clean_tree(root: &Path) -> bool {
    let Some(canon_root) = std::fs::canonicalize(root).ok() else {
        return false;
    };
    let Some(head_oid) = crate::repo::resolve_head_oid(&canon_root) else {
        return false;
    };
    let Some(idx_path) = crate::db::index_file_path(&canon_root) else {
        return false;
    };
    let Some(idx_mtime_ns) = crate::db::stat_mtime(&idx_path) else {
        return false;
    };
    let cell = DIRC_STATE_CACHE.get_or_init(|| Mutex::new(None));
    let Ok(guard) = cell.lock() else {
        return false;
    };
    let Some(state) = guard.as_ref() else {
        return false;
    };
    if !state.clean_tree_verified
        || state.root != canon_root
        || state.head_oid != head_oid
        || state.idx_mtime_ns != idx_mtime_ns
    {
        return false;
    }
    for (p, expected) in &state.ignore_stamps {
        if path_stamp(p) != *expected {
            return false;
        }
    }
    for (d, expected) in &state.dir_mtimes {
        if crate::db::stat_mtime(d) != Some(*expected) {
            return false;
        }
    }
    !state.entries.iter().any(|(path, entry)| {
        crate::parse::Lang::from_rel(path).is_some() && entry_is_dirty(state, path, entry)
    })
}

pub(crate) fn mark_clean_tree_verified(root: &Path) {
    let _ = with_dirc_state(root, |_| Some(()));
    let Ok(canon_root) = std::fs::canonicalize(root) else {
        return;
    };
    let cell = DIRC_STATE_CACHE.get_or_init(|| Mutex::new(None));
    if let Ok(mut guard) = cell.lock() {
        if let Some(state) = guard.as_mut() {
            if state.root == canon_root {
                state.clean_tree_verified = true;
            }
        }
    }
}

/// Cached `git diff -U0 --no-ext-diff --src-prefix=a/ --dst-prefix=b/ HEAD`
/// for `impact --diff` and `reuse` YAGNI diff-scoping.
pub(crate) fn cached_git_diff_head(
    root: &Path,
    filter_paths: Option<&[String]>,
) -> Result<Option<String>> {
    let Some(dirty) = dirty_tracked_paths_fast(root, filter_paths) else {
        return Ok(None);
    };
    if dirty.is_empty() {
        return Ok(Some(String::new()));
    }
    let Some((canon_root, head_oid, idx_mtime_ns)) = with_dirc_state(root, |s| {
        Some((s.root.clone(), s.head_oid.clone(), s.idx_mtime_ns))
    }) else {
        return Ok(None);
    };
    let mut dirty_stamps = Vec::with_capacity(dirty.len());
    for p in &dirty {
        let stamp = path_stamp(&canon_root.join(p)).unwrap_or((u64::MAX, -1));
        dirty_stamps.push((p.clone(), stamp.0, stamp.1));
    }

    let cell = DIFF_TEXT_CACHE.get_or_init(|| Mutex::new(None));
    if let Ok(guard) = cell.lock() {
        if let Some(cached) = guard.as_ref() {
            if cached.root == canon_root
                && cached.head_oid == head_oid
                && cached.idx_mtime_ns == idx_mtime_ns
                && cached.dirty_stamps == dirty_stamps
            {
                return Ok(Some(cached.text.clone()));
            }
        }
    }

    let mut text = String::new();
    for chunk in dirty.chunks(200) {
        let mut cmd = crate::repo::clean_git_command(
            Some(&canon_root),
            &[
                "--literal-pathspecs",
                "diff",
                "-U0",
                "--no-ext-diff",
                "--src-prefix=a/",
                "--dst-prefix=b/",
                "HEAD",
                "--",
            ],
        );
        cmd.args(chunk);
        let out = cmd
            .output()
            .map_err(|e| EgError::Internal(format!("failed to run git diff: {e}")))?;
        if !out.status.success() {
            return Ok(None);
        }
        text.push_str(&String::from_utf8_lossy(&out.stdout));
    }

    if let Ok(mut guard) = cell.lock() {
        *guard = Some(CachedDiffText {
            root: canon_root,
            head_oid,
            idx_mtime_ns,
            dirty_stamps,
            text: text.clone(),
        });
    }
    Ok(Some(text))
}

#[cfg(test)]
mod tests {
    use super::dirty_tracked_paths_fast;
    use crate::db::test_support::{remove_tree, stripped_git, temp_root, write_file};

    #[test]
    fn dirty_tracked_paths_fast_detects_clean_and_edited_files() {
        let root = temp_root("git-cache-dirc");
        assert!(stripped_git()
            .current_dir(&root)
            .args(["init", "-q"])
            .status()
            .unwrap()
            .success());
        write_file(root.join("a.py"), b"def f():\n    return 1\n").unwrap();
        assert!(stripped_git()
            .current_dir(&root)
            .args(["add", "a.py"])
            .status()
            .unwrap()
            .success());
        assert!(stripped_git()
            .current_dir(&root)
            .args([
                "-c",
                "user.name=t",
                "-c",
                "user.email=t@e",
                "commit",
                "-q",
                "-m",
                "init",
            ])
            .status()
            .unwrap()
            .success());

        // Right after commit, either clean or racy-git (same-second mtime).
        let probe = dirty_tracked_paths_fast(&root, Some(&[String::from("a.py")]));
        assert!(probe.is_some());

        write_file(root.join("a.py"), b"def f():\n    return 222\n").unwrap();
        let dirty = dirty_tracked_paths_fast(&root, Some(&[String::from("a.py")]));
        assert_eq!(dirty, Some(vec![String::from("a.py")]));

        // Untracked file returns None to trigger git status fallback.
        write_file(root.join("untracked.py"), b"x = 1\n").unwrap();
        assert_eq!(
            dirty_tracked_paths_fast(&root, Some(&[String::from("untracked.py")])),
            None
        );

        // Staged deletion is still reported by dirty_tracked_paths_fast(root, None).
        assert!(stripped_git()
            .current_dir(&root)
            .args(["rm", "-f", "-q", "a.py"])
            .status()
            .unwrap()
            .success());
        let all_dirty = dirty_tracked_paths_fast(&root, None).unwrap();
        assert!(all_dirty.contains(&String::from("a.py")), "{all_dirty:?}");

        remove_tree(&root);
    }
}
