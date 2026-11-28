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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::test_support::{make_dir_all, remove_tree, temp_root, write_file};

    fn git_root(name: &str) -> PathBuf {
        let root = temp_root(name);
        make_dir_all(root.join(".git")).unwrap();
        root
    }

    #[test]
    fn subdirectory_resolves_to_its_git_root() {
        let root = git_root("repo-subdir");
        let nested = root.join("a").join("b");
        make_dir_all(&nested).unwrap();

        let from_sub = RepoRef::resolve(Some(&nested)).unwrap();
        let from_root = RepoRef::resolve(Some(&root)).unwrap();
        assert_eq!(from_sub.root(), from_root.root());
        assert_eq!(from_sub.name(), from_root.name());

        remove_tree(&root);
    }

    #[test]
    fn directory_outside_a_work_tree_is_its_own_repository() {
        let dir = temp_root("repo-plain");
        let resolved = RepoRef::resolve(Some(&dir)).unwrap();
        assert!(resolved.journal_repo().is_some());
        assert!(resolved.root().to_string_lossy().contains("repo-plain"));
        assert!(!resolved.is_worktree());

        remove_tree(&dir);
    }

    #[test]
    fn filesystem_root_is_refused() {
        let err = RepoRef::resolve(Some(Path::new("/"))).unwrap_err();
        assert_eq!(err.exit_code(), 2);
    }

    #[test]
    fn linked_worktree_is_flagged() {
        let root = temp_root("repo-wt");
        // A linked worktree carries `.git` as a file, not a directory.
        write_file(root.join(".git"), b"gitdir: /elsewhere\n").unwrap();

        let resolved = RepoRef::resolve(Some(&root)).unwrap();
        assert!(resolved.is_worktree());

        remove_tree(&root);
    }

    fn worktree_fixture(name: &str) -> (PathBuf, PathBuf) {
        // Synthetic linked-worktree layout without spawning git: a main repo
        // with a `.git` directory and a worktree whose pointer names the
        // main-side admin directory.
        let main = temp_root(name);
        make_dir_all(main.join(".git/worktrees/wt")).unwrap();
        let wt = temp_root(&format!("{name}-wt"));
        let pointer = format!("gitdir: {}/.git/worktrees/wt\n", main.display());
        write_file(wt.join(".git"), pointer.as_bytes()).unwrap();
        (main, wt)
    }

    #[test]
    fn linked_worktree_resolves_to_its_main_repository() {
        let (main, wt) = worktree_fixture("wt-resolve");
        // The answer is canonical: temp roots spell /var/folders while the
        // journal records /private/var/folders on macOS.
        let expected = std::fs::canonicalize(&main).unwrap_or_else(|_| main.clone());
        assert_eq!(worktree_main_root(&wt), Some(expected.clone()));
        assert_eq!(cached_worktree_main_root(&wt), Some(expected));
        remove_tree(&main);
        remove_tree(&wt);
    }

    #[test]
    fn relative_pointer_resolves_against_the_worktree() {
        let (main, wt) = worktree_fixture("wt-relative");
        // git may store the pointer relative to the worktree root.
        let rel = format!(
            "gitdir: ../{}/.git/worktrees/wt\n",
            main.file_name().unwrap().to_string_lossy()
        );
        write_file(wt.join(".git"), rel.as_bytes()).unwrap();
        let expected = std::fs::canonicalize(&main).unwrap_or_else(|_| main.clone());
        assert_eq!(worktree_main_root(&wt), Some(expected));
        remove_tree(&main);
        remove_tree(&wt);
    }

    #[test]
    fn submodule_pointer_is_not_a_worktree() {
        let (main, wt) = worktree_fixture("wt-submodule");
        // Submodules point into `.git/modules/<name>`, not `.git/worktrees/`.
        let modules = main.join(".git/modules/sub");
        make_dir_all(&modules).unwrap();
        let pointer = format!("gitdir: {}\n", modules.display());
        write_file(wt.join(".git"), pointer.as_bytes()).unwrap();
        assert_eq!(worktree_main_root(&wt), None);
        remove_tree(&main);
        remove_tree(&wt);
    }

    #[test]
    fn ordinary_repository_and_dangling_pointer_are_not_worktrees() {
        let (main, wt) = worktree_fixture("wt-ordinary");
        // The main side has `.git` as a directory: not a worktree.
        assert_eq!(worktree_main_root(&main), None);
        // A pointer to a removed admin directory is dead.
        remove_tree(main.join(".git/worktrees/wt"));
        assert_eq!(worktree_main_root(&wt), None);
        remove_tree(&main);
        remove_tree(&wt);
    }

    #[test]
    fn worktree_pointer_with_dotdot_after_worktrees_is_rejected() {
        // `gitdir: <victim>/.git/worktrees/..` passes the lexical worktrees
        // and `.git` segment checks; canonicalizing first collapses the `..`
        // onto `<victim>/.git`, whose parent segment is not `worktrees`, so
        // the spoof resolves to no main repository.
        let victim = git_root("wt-spoof-victim");
        make_dir_all(victim.join(".git/worktrees")).unwrap();
        let spoof = temp_root("wt-spoof");
        let pointer = format!("gitdir: {}/.git/worktrees/..\n", victim.display());
        write_file(spoof.join(".git"), pointer.as_bytes()).unwrap();
        assert_eq!(worktree_main_root(&spoof), None);
        remove_tree(&victim);
        remove_tree(&spoof);
    }

    #[test]
    fn oversized_pointer_is_rejected() {
        // A pointer larger than the 4 KiB read cap is malformed, not a worktree.
        let root = temp_root("wt-pointer-huge");
        let body = format!("gitdir: {}\n", "x".repeat(6000));
        write_file(root.join(".git"), body.as_bytes()).unwrap();
        assert_eq!(worktree_main_root(&root), None);
        remove_tree(&root);
    }

    #[test]
    fn relative_root_uses_the_absolute_repository_path() {
        // `.` resolves against the process working tree, which is this repo.
        let from_dot = RepoRef::resolve(Some(Path::new("."))).unwrap();
        assert!(from_dot.journal_repo().is_some());
        assert!(from_dot.root().is_absolute());
    }

    #[test]
    fn nested_store_keeps_its_own_root() {
        // A directory with its own `.engram/` inside a work tree is its own
        // repository; resolving it must not redirect writes to the enclosing one.
        let outer = git_root("repo-nested-outer");
        let inner = outer.join("tools").join("nested");
        make_dir_all(inner.join(".engram")).unwrap();

        let resolved = RepoRef::resolve(Some(&inner)).unwrap();
        let enclosing = RepoRef::resolve(Some(&outer)).unwrap();
        assert_ne!(resolved.root(), enclosing.root());
        assert!(resolved.root().ends_with("nested"));

        remove_tree(&outer);
    }
}
