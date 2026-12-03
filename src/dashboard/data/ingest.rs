//! Journal ingest and repository validation shared across dashboard panels.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};

use crate::journal::{read_usage_log, UsageEntry};

use super::types::DataError;

pub(super) struct ValidRepo {
    pub label: String,
    pub root: PathBuf,
}

pub(super) fn collect_valid_repos(
    root: Option<&Path>,
    entries: &[UsageEntry],
    db_rel: &str,
    reserve_global: bool,
) -> (Vec<ValidRepo>, Vec<DataError>) {
    let mut repos: HashMap<String, PathBuf> = HashMap::new();
    if let Some(r) = root {
        if r.join(".engram").join(db_rel).is_file() {
            repos.insert(r.to_string_lossy().into_owned(), r.to_path_buf());
        }
    } else {
        for e in entries {
            let Some(r) = e.repo.as_deref() else {
                continue;
            };
            let (bucket, _) = crate::repo::canonical_repo_bucket(r, e.worktree);
            if repos.contains_key(&bucket) {
                continue;
            }
            let p = PathBuf::from(&bucket);
            if p.join(".engram").join(db_rel).is_file() {
                repos.insert(bucket, p);
            }
        }
        if let Ok(cwd) = std::env::current_dir() {
            if cwd.join(".engram").join(db_rel).is_file() {
                let key = cwd.to_string_lossy().into_owned();
                repos.entry(key).or_insert(cwd);
            }
        }
    }

    let mut sorted: Vec<(String, PathBuf)> = repos.into_iter().collect();
    sorted.sort_by(|a, b| a.0.cmp(&b.0));

    let mut taken = HashSet::new();
    if reserve_global {
        taken.insert("global".to_string());
    }

    let mut valid = Vec::new();
    let mut errors = Vec::new();
    for (_key, repo_root) in sorted {
        let label = display_name_for(&repo_root, &mut taken);
        let gate = crate::db::reject_symlink(&repo_root.join(".engram"), ".engram directory")
            .and_then(|()| crate::db::reject_tracked_eg_dir(&repo_root));
        match gate {
            Ok(()) => valid.push(ValidRepo {
                label,
                root: repo_root,
            }),
            Err(err) => errors.push(DataError {
                source: label,
                stage: "security".to_string(),
                message: err.to_string(),
            }),
        }
    }
    (valid, errors)
}

fn display_name_for(path: &Path, taken: &mut HashSet<String>) -> String {
    let comps: Vec<String> = path
        .components()
        .filter_map(|c| c.as_os_str().to_str())
        .map(str::to_string)
        .collect();
    for depth in 1..=comps.len() {
        let label = comps[comps.len() - depth..].join("/");
        if taken.insert(label.clone()) {
            return label;
        }
    }
    let full = path.to_string_lossy().into_owned();
    taken.insert(full.clone());
    full
}

type GenStamp = (u64, u128);

fn generation_stamp(path: &Path) -> Option<GenStamp> {
    let meta = std::fs::symlink_metadata(path).ok()?;
    if !meta.is_file() {
        return None;
    }
    let mtime = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    Some((meta.len(), mtime))
}

struct EntryCache {
    path: PathBuf,
    stamps: (Option<GenStamp>, Option<GenStamp>),
    entries: Arc<Vec<UsageEntry>>,
}

fn entry_cache() -> &'static Mutex<Option<EntryCache>> {
    static CACHE: OnceLock<Mutex<Option<EntryCache>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(None))
}

pub(super) fn read_usage_entries_cached(log_path: &Path) -> Arc<Vec<UsageEntry>> {
    let parent = log_path.parent().unwrap_or_else(|| Path::new("."));
    let rotated_path = parent.join("usage.log.1");
    let stamps = (generation_stamp(&rotated_path), generation_stamp(log_path));
    if let Ok(guard) = entry_cache().lock() {
        if let Some(cached) = guard.as_ref() {
            if cached.path == log_path && cached.stamps == stamps {
                return Arc::clone(&cached.entries);
            }
        }
    }
    let arc = Arc::new(read_usage_log(log_path).unwrap_or_default());
    if (generation_stamp(&rotated_path), generation_stamp(log_path)) == stamps {
        if let Ok(mut guard) = entry_cache().lock() {
            *guard = Some(EntryCache {
                path: log_path.to_path_buf(),
                stamps,
                entries: Arc::clone(&arc),
            });
        }
    }
    arc
}
