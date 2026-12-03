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
