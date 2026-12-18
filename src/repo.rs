//! Canonical repository identity.
//!
//! Every surface used to derive a repository label on its own: the journal took
//! `root.file_name()`, the dashboard fell back to `"workspace"`, the monitor to
//! `"workspace"`, the reuse panel to `"repo"`. That produced one row per spelling
//! and let a subdirectory stand in for a repository.
//!
//! One resolver now answers "which repository is this?", and consumers read the
//! answer instead of guessing. The identity is the canonical absolute path; the
//! name is only a label.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

use crate::error::{EgError, Result};
use crate::walk::{discover_root, find_git_root};

/// Bucket for calls that resolved no repository at all.
pub const UNATTRIBUTED: &str = "(unattributed)";

/// One resolved repository: canonical root, aggregation key, display label.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RepoRef {
    root: PathBuf,
    name: String,
    worktree: bool,
}

impl RepoRef {
    /// Resolve the repository for one invocation.
    ///
    /// An explicit path inside a git work tree belongs to that repository, so a
    /// subdirectory resolves to its git root instead of inventing a repository
    /// named after the directory. A directory outside any work tree is its own
    /// repository, which keeps a plain temp root usable. The filesystem root is
    /// refused upstream by `discover_root`.
    pub fn resolve(explicit: Option<&Path>) -> Result<Self> {
        let start = discover_root(explicit)?;
        // Walk from an absolute path: a relative start makes the git-root walk
        // terminate on the empty path, which is not a root at all.
        let start = std::path::absolute(&start).unwrap_or(start);
        // A directory that already carries its own `.engram/` is a repository in
        // its own right, even when it sits inside a larger work tree: a nested
        // project or a test fixture must not have its writes redirected to the
        // enclosing repository.
        let root = if start.join(".engram").is_dir() {
            start
        } else {
            find_git_root(&start).unwrap_or(start)
        };
        if root.parent().is_none() {
            return Err(EgError::Usage(format!(
                "{} is the filesystem root — pass --root <repository>",
                root.display()
            )));
        }
        // A symlinked workspace is one repository under its real path; a path
        // that no longer exists keeps its literal form.
        Ok(Self::from_root(&root))
    }

    pub fn from_root(root: &Path) -> Self {
        let root = std::fs::canonicalize(root).unwrap_or_else(|_| root.to_path_buf());
        let name = root
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| UNATTRIBUTED.to_string());
        let worktree = root.join(".git").is_file();
        Self {
            root,
            name,
            worktree,
        }
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Display label. Consumers disambiguate collisions; the journal keeps the
    /// plain basename.
    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn is_worktree(&self) -> bool {
        self.worktree
    }

    /// `repo` for the journal line: the canonical path, or `None` when the
    /// invocation resolved no repository.
    pub fn journal_repo(&self) -> Option<String> {
        if self.root.as_os_str().is_empty() {
            None
        } else {
            Some(self.root.to_string_lossy().into_owned())
        }
    }
}

/// Read the `.git` pointer file of a linked worktree or submodule and return
/// its canonical `gitdir`. `None` when `.git` is not a regular file, the
/// pointer is malformed or oversized, or the target no longer exists.
fn read_git_pointer(root: &Path) -> Option<PathBuf> {
    let pointer = root.join(".git");
    // The pointer is one short line; `read_capped` refuses symlinks and
    // non-regular files and caps the read.
    const MAX_POINTER_BYTES: u64 = 4096;
    let content = crate::walk::read_capped(&pointer, MAX_POINTER_BYTES)?;
    let gitdir = PathBuf::from(content.strip_prefix("gitdir:")?.trim());
    let gitdir = if gitdir.is_absolute() {
        gitdir
    } else {
        root.join(gitdir)
    };
    // Canonicalize before any layout check: a spoofed pointer like
    // `<victim>/.git/worktrees/..` passes every lexical segment check but
    // canonically resolves to `<victim>/.git`, whose parent segment is not
    // `worktrees`. A dangling gitdir is not a usable pointer either.
    std::fs::canonicalize(&gitdir).ok()
}

/// `(git_dir, common_dir)` for one repository root, read without spawning git.
///
/// An ordinary repository carries `.git` as a directory, so both answers are
/// that directory. A linked worktree carries `.git` as a `gitdir:` pointer
/// into the main repository's `.git/worktrees/<name>`: its private directory
/// holds `HEAD` and worktree-local refs, while the shared `refs/` storage
/// lives in the common directory named by its `commondir` file. Submodule
/// pointers (`.git/modules/...`), malformed pointers, and non-repositories
/// answer `None`, so callers fall back to invoking git.
pub fn resolve_git_dirs(root: &Path) -> Option<(PathBuf, PathBuf)> {
    let pointer = root.join(".git");
    match std::fs::symlink_metadata(&pointer).ok()? {
        meta if meta.is_dir() => {
            // Canonical answers: the containment checks on ref reads compare
            // real directories, and macOS spells temp paths /private/var.
            let git_dir = std::fs::canonicalize(&pointer).ok()?;
            Some((git_dir.clone(), git_dir))
        }
        meta if meta.is_file() => {
            let git_dir = read_git_pointer(root)?;
            // Layout: <main>/.git/worktrees/<name>. A `modules` segment means
            // a submodule pointer, which this reader does not understand.
            let worktrees = git_dir.parent()?;
            if worktrees.file_name()? != "worktrees" || !git_dir.is_dir() {
                return None;
            }
            let main_git = worktrees.parent()?;
            if main_git.file_name()? != ".git" {
                return None;
            }
            // A present `commondir` must name the main repository's `.git`;
            // anything else is not a layout this reader understands. A missing
            // one falls back to the layout-derived main side, which is what
            // git itself records for `.git/worktrees/<name>` pointers.
            let common = if git_dir.join("commondir").exists() {
                common_dir_of(&git_dir, main_git)?
            } else {
                main_git.to_path_buf()
            };
            Some((git_dir, common))
        }
        _ => None,
    }
}

/// Common directory recorded by `<git_dir>/commondir` (`../..` for a linked
/// worktree). The commondir file is read through the shared capped reader, so
/// a symlinked file answers `None`, and the canonicalized result must be the
/// expected main-repository git directory.
fn common_dir_of(git_dir: &Path, expected: &Path) -> Option<PathBuf> {
    const MAX_COMMONDIR_BYTES: u64 = 4096;
    let raw = crate::walk::read_capped(&git_dir.join("commondir"), MAX_COMMONDIR_BYTES)?;
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    let canonical = std::fs::canonicalize(git_dir.join(trimmed)).ok()?;
    canonical
        .is_dir()
        .then_some(canonical)
        .filter(|c| c == expected)
}

/// Main repository root for a linked git worktree, read from its `.git`
/// pointer (`gitdir: <main>/.git/worktrees/<name>`). `None` for ordinary
/// repositories (`.git` is a directory), submodules (the pointer lands under
/// `.git/modules/`), and dangling or malformed pointers. The dashboard folds a
/// worktree's telemetry into its main repository with this answer, so the
/// answer is read from the pointer file without spawning git.
pub fn worktree_main_root(root: &Path) -> Option<PathBuf> {
    let (git_dir, common_dir) = resolve_git_dirs(root)?;
    // Ordinary repositories answer (git_dir, git_dir): not a worktree.
    if git_dir == common_dir || common_dir.file_name()? != ".git" {
        return None;
    }
    let main = common_dir.parent()?.to_path_buf();
    // Relative pointers leave `..` segments in the derived root; the journal
    // records canonical paths, so the answer must be canonical too.
    let main = std::fs::canonicalize(&main).unwrap_or(main);
    if main == root || !main.join(".git").is_dir() || !git_dir.is_dir() {
        return None;
    }
    Some(main)
}

/// Upper bound on remembered worktree verdicts; mirrors the liveness cache.
const WORKTREE_CACHE_CAP: usize = 512;

/// Cached `worktree_main_root`. The dashboard evaluates one journal entry per
/// line on every poll and the pointer file never changes within a session, so
/// one verdict per distinct root per process is enough; the map clears when it
/// hits the cap instead of growing without limit.
pub fn cached_worktree_main_root(root: &Path) -> Option<PathBuf> {
    static CACHE: OnceLock<Mutex<HashMap<PathBuf, Option<PathBuf>>>> = OnceLock::new();
    let cell = CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    let key = root.to_path_buf();
    let mut guard = match cell.lock() {
        Ok(g) => g,
        Err(poisoned) => poisoned.into_inner(),
    };
    if !guard.contains_key(&key) && guard.len() >= WORKTREE_CACHE_CAP {
        guard.clear();
    }
    if let Some(hit) = guard.get(&key) {
        return hit.clone();
    }
    let verdict = worktree_main_root(root);
    guard.insert(key, verdict.clone());
    verdict
}

/// Canonical aggregation bucket for a journaled repository path: folds a
/// linked git worktree into its main repository root when `worktree_hint` is
/// true and the `.git` pointer resolves. Returns `(bucket_key, folded)`.
pub fn canonical_repo_bucket(repo: &str, worktree_hint: bool) -> (String, bool) {
    if worktree_hint {
        if let Some(main) = cached_worktree_main_root(Path::new(repo)) {
            return (main.to_string_lossy().into_owned(), true);
        }
    }
    (repo.to_string(), false)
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

/// Resolve `HEAD` to its 40/64-char hex commit OID in pure Rust via
/// `.git/HEAD` + loose/packed refs. Returns `None` on unborn `HEAD`, non-git
/// directories, or unreadable/exotic ref layouts.
pub(crate) fn resolve_head_oid(root: &Path) -> Option<String> {
    let (git_dir, common_dir) = resolve_git_dirs(root)?;
    let raw = crate::walk::read_capped(&git_dir.join("HEAD"), 1024)?;
    let trimmed = raw.trim();
    if let Some(ref_name) = trimmed.strip_prefix("ref:") {
        let ref_name = ref_name.trim();
        if !ref_name.starts_with("refs/") || ref_name.contains("..") {
            return None;
        }
        for base in [&git_dir, &common_dir] {
            if let Some(oid) = crate::walk::read_capped(&base.join(ref_name), 256) {
                let s = oid.trim();
                if (s.len() == 40 || s.len() == 64) && s.bytes().all(|b| b.is_ascii_hexdigit()) {
                    return Some(s.to_string());
                }
            }
        }
        let packed = crate::walk::read_capped(&common_dir.join("packed-refs"), 4 * 1024 * 1024)?;
        for line in packed.lines() {
            if line.starts_with('#') || line.starts_with('^') {
                continue;
            }
            let mut parts = line.split_whitespace();
            if let (Some(oid), Some(name)) = (parts.next(), parts.next()) {
                if name == ref_name
                    && (oid.len() == 40 || oid.len() == 64)
                    && oid.bytes().all(|b| b.is_ascii_hexdigit())
                {
                    return Some(oid.to_string());
                }
            }
        }
        return None;
    }
    if (trimmed.len() == 40 || trimmed.len() == 64)
        && trimmed.bytes().all(|b| b.is_ascii_hexdigit())
    {
        return Some(trimmed.to_string());
    }
    None
}

/// True when `HEAD` resolves to an existing commit (pure-Rust `.git/HEAD` +
/// loose/packed ref check with `git rev-parse` fallback). Returns `false` on
/// an unborn `HEAD` right after `git init`.
pub(crate) fn has_head_commit(root: &Path) -> bool {
    if resolve_git_dirs(root).is_some() {
        if resolve_head_oid(root).is_some() {
            return true;
        }
        // Unborn HEAD (symbolic ref to missing refs/heads/...) returns false
        // without spawning git.
        if let Some((git_dir, _)) = resolve_git_dirs(root) {
            if crate::walk::read_capped(&git_dir.join("HEAD"), 1024)
                .is_some_and(|raw| raw.trim().starts_with("ref: refs/"))
            {
                return false;
            }
        }
    }
    git_cmd(root, &["rev-parse", "--verify", "HEAD"]).is_some_and(|o| o.status.success())
}

/// True when `root` is the main git working tree (not a linked worktree or
/// non-git directory), determined by comparing `--git-dir` and `--git-common-dir`.
pub fn is_main_git_repo(root: &Path) -> bool {
    let Some(out) = git_cmd(root, &["rev-parse", "--git-dir", "--git-common-dir"])
        .filter(|o| o.status.success())
    else {
        return false;
    };
    let text = String::from_utf8_lossy(&out.stdout);
    let mut lines = text.lines();
    let (Some(git_dir), Some(common_dir)) = (lines.next(), lines.next()) else {
        return false;
    };
    let resolve = |raw: &str| {
        let p = Path::new(raw.trim());
        let joined = if p.is_absolute() {
            p.to_path_buf()
        } else {
            root.join(p)
        };
        std::fs::canonicalize(joined).ok()
    };
    matches!((resolve(git_dir), resolve(common_dir)), (Some(g), Some(c)) if g == c)
}

/// One working-tree entry from `git status --porcelain=v1 -z -uall` involving a
/// supported source file.
#[derive(Debug, Clone)]
pub(crate) struct GitStatusEntry {
    pub path: String,
    pub deleted: bool,
    pub untracked: bool,
}

/// Enumerate git-visible working-tree changes (`-uall` expands untracked
/// directories) filtered to supported source extensions (including renames from
/// a supported source file to a non-source extension).
pub(crate) fn git_status_source_entries(root: &Path) -> Vec<GitStatusEntry> {
    let Ok(out) =
        clean_git_command(Some(root), &["status", "--porcelain=v1", "-z", "-uall"]).output()
    else {
        return Vec::new();
    };
    if !out.status.success() || out.stdout.is_empty() {
        return Vec::new();
    }
    parse_git_status_source_entries(&out.stdout)
}

/// Scoped variant of [`git_status_source_entries`] restricting `git status`
/// to `paths` (chunked by 200) to avoid a full working-tree walk.
pub(crate) fn git_status_source_entries_for_paths(
    root: &Path,
    paths: &[String],
) -> Vec<GitStatusEntry> {
    if paths.is_empty() {
        return Vec::new();
    }
    let mut entries = Vec::new();
    for chunk in paths.chunks(200) {
        let mut cmd = clean_git_command(
            Some(root),
            &["status", "--porcelain=v1", "-z", "-uall", "--"],
        );
        cmd.args(chunk);
        let Ok(out) = cmd.output() else {
            continue;
        };
        if out.status.success() && !out.stdout.is_empty() {
            entries.extend(parse_git_status_source_entries(&out.stdout));
        }
    }
    entries
}

fn parse_git_status_source_entries(stdout: &[u8]) -> Vec<GitStatusEntry> {
    let mut entries = Vec::new();
    let mut parts = stdout.split(|&b| b == 0);
    while let Some(raw) = parts.next() {
        if raw.len() < 4 {
            continue;
        }
        let x = raw[0] as char;
        let y = raw[1] as char;
        let path = String::from_utf8_lossy(&raw[3..]).replace('\\', "/");
        let old_path = matches!(x, 'R' | 'C')
            .then(|| parts.next())
            .flatten()
            .map(|p| String::from_utf8_lossy(p).replace('\\', "/"));
        let keep = crate::parse::Lang::from_rel(&path).is_some()
            || old_path
                .as_deref()
                .is_some_and(|p| crate::parse::Lang::from_rel(p).is_some());
        if keep && !path.starts_with(".engram/") {
            entries.push(GitStatusEntry {
                path,
                deleted: x == 'D' || y == 'D',
                untracked: x == '?' && y == '?',
            });
        }
    }
    entries
}

#[cfg(test)]
mod tests {
    use super::is_main_git_repo;
    use crate::db::test_support::{make_dir_all, remove_tree, stripped_git, temp_root, write_file};

    #[test]
    fn is_main_git_repo_distinguishes_main_worktree_and_plain_dir() {
        let root = temp_root("repo-main-wt");
        assert!(!is_main_git_repo(&root));

        let main = root.join("main");
        make_dir_all(&main).unwrap();
        assert!(stripped_git()
            .current_dir(&main)
            .args(["init", "-q"])
            .status()
            .unwrap()
            .success());
        write_file(main.join("a.py"), b"def f():\n    return 1\n").unwrap();
        assert!(stripped_git()
            .current_dir(&main)
            .args(["add", "a.py"])
            .status()
            .unwrap()
            .success());
        assert!(stripped_git()
            .current_dir(&main)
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
        assert!(is_main_git_repo(&main));

        let wt = root.join("wt");
        assert!(stripped_git()
            .current_dir(&main)
            .args(["worktree", "add", "-q", "-b", "wt-b"])
            .arg(&wt)
            .status()
            .unwrap()
            .success());
        assert!(!is_main_git_repo(&wt));
        remove_tree(&root);
    }
}
