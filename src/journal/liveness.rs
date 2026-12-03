//! Staleness and scratch-root rules for usage-journal entries.
//!
//! `repo_is_live` requires an absolute path (never `/`) that still exists as a
//! real directory (symlinks rejected: a symlinked path aliases another repo).
//! `repo_is_ephemeral` detects scratch repositories under OS temp trees,
//! resolving linked worktrees to their main root first.

use std::path::{Path, PathBuf};
use std::sync::OnceLock;

fn judgeable_root(repo: &str) -> bool {
    !repo.is_empty() && Path::new(repo).is_absolute() && Path::new(repo) != Path::new("/")
}

fn temp_prefixes() -> &'static [PathBuf] {
    static PREFIXES: OnceLock<Vec<PathBuf>> = OnceLock::new();
    PREFIXES.get_or_init(|| {
        let mut prefixes = vec![std::env::temp_dir()];
        #[cfg(unix)]
        prefixes.extend(["/tmp", "/var/tmp"].map(PathBuf::from));
        let canonical: Vec<PathBuf> = prefixes
            .iter()
            .filter_map(|p| std::fs::canonicalize(p).ok())
            .collect();
        prefixes.extend(canonical);
        prefixes.sort();
        prefixes.dedup();
        prefixes
    })
}

pub(crate) fn repo_is_ephemeral(repo: &str) -> bool {
    if !judgeable_root(repo) {
        return false;
    }
    let effective = crate::repo::cached_worktree_main_root(Path::new(repo))
        .unwrap_or_else(|| PathBuf::from(repo));
    temp_prefixes()
        .iter()
        .any(|prefix| effective.starts_with(prefix))
}

pub(crate) fn repo_is_live(repo: Option<&str>) -> bool {
    let Some(repo) = repo.filter(|r| judgeable_root(r)) else {
        return false;
    };
    std::fs::symlink_metadata(Path::new(repo))
        .map(|meta| meta.is_dir())
        .unwrap_or(false)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::test_support::{make_dir_all, make_symlink, remove_tree, temp_root, write_file};

    #[test]
    fn repo_liveness_handles_existing_missing_file_and_relative_roots() {
        let root = temp_root("liveness-live");
        let file = root.join("not-a-repo");
        write_file(&file, b"x").unwrap();

        assert!(repo_is_live(Some(root.to_string_lossy().as_ref())));
        assert!(!repo_is_live(Some(file.to_string_lossy().as_ref())));
        for bad in [
            None,
            Some(""),
            Some("/"),
            Some(".tmp/verify/repo1"),
            Some("/nonexistent-eg-liveness/deleted"),
        ] {
            assert!(!repo_is_live(bad), "expected non-live for {bad:?}");
        }
        remove_tree(&root);
    }

    #[cfg(unix)]
    #[test]
    fn symlinked_repo_path_is_not_live() {
        let root = temp_root("liveness-symlink");
        let target = root.join("real-repo");
        make_dir_all(&target).unwrap();
        let link = root.join("alias");
        make_symlink(&target, &link).unwrap();

        assert!(!repo_is_live(Some(link.to_string_lossy().as_ref())));
        assert!(repo_is_live(Some(target.to_string_lossy().as_ref())));
        remove_tree(&root);
    }

    #[test]
    fn ephemeral_classification_and_worktree_folding() {
        let temp = std::env::temp_dir().join("eg-probe");
        assert!(repo_is_ephemeral(&temp.to_string_lossy()));
        assert!(repo_is_ephemeral("/tmp/eg-probe"));
        assert!(repo_is_ephemeral("/var/tmp/eg-probe"));
        assert!(!repo_is_ephemeral("/tmpfoo/eg-probe"));
        assert!(!repo_is_ephemeral(env!("CARGO_MANIFEST_DIR")));
        assert!(!repo_is_ephemeral(".tmp/verify/repo1"));
        assert!(!repo_is_ephemeral("/"));

        let main = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("target")
            .join(format!("eg-liveness-wt-{}", std::process::id()));
        remove_tree(&main);
        make_dir_all(main.join(".git/worktrees/wt")).unwrap();
        let wt = temp_root("liveness-wt-checkout");
        write_file(
            wt.join(".git"),
            format!("gitdir: {}/.git/worktrees/wt\n", main.display()).as_bytes(),
        )
        .unwrap();
        assert!(!repo_is_ephemeral(&wt.to_string_lossy()));
        remove_tree(&main);
        remove_tree(&wt);
    }
}
