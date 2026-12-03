//! Journal ingest for the dashboard panels: repo discovery, live-event
//! filtering, and stamp-cached bounded full reads.

use std::collections::HashMap;
use std::fs::File;
use std::io::{BufRead, BufReader, Read as _};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde_json::Value;

use super::types::DataError;

pub(super) const MAX_LINE_BYTES: usize = 256 * 1024;

pub(super) fn discover_repos(
    root: Option<&Path>,
    entries: &[Value],
    db_rel: &str,
    repos: &mut HashMap<String, PathBuf>,
) {
    if let Some(r) = root {
        if r.join(".engram").join(db_rel).is_file() {
            repos.insert(r.to_string_lossy().into_owned(), r.to_path_buf());
        }
        return;
    }
    for e in entries {
        let Some(r) = e.get("repo").and_then(Value::as_str) else {
            continue;
        };
        let worktree = e.get("worktree").and_then(Value::as_bool).unwrap_or(false);
        let (bucket, _) = crate::repo::canonical_repo_bucket(r, worktree);
        if repos.contains_key(&bucket) {
            continue;
        }
        let p = PathBuf::from(&bucket);
        if p.join(".engram").join(db_rel).is_file() {
            repos.entry(bucket).or_insert(p);
        }
    }
    if let Ok(cwd) = std::env::current_dir() {
        if cwd.join(".engram").join(db_rel).is_file() {
            let key = cwd.to_string_lossy().into_owned();
            repos.entry(key).or_insert(cwd);
        }
    }
}

pub(super) fn display_name_for(
    path: &Path,
    taken: &mut std::collections::HashSet<String>,
) -> String {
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

pub(super) fn retain_untracked(
    repos: &mut HashMap<String, PathBuf>,
    labels: &HashMap<String, String>,
) -> (Vec<DataError>, usize) {
    let mut errors = Vec::new();
    let mut blocked = 0usize;
    repos.retain(|path, repo| {
        let gate = crate::db::reject_symlink(&repo.join(".engram"), ".engram directory")
            .and_then(|()| crate::db::reject_tracked_eg_dir(repo));
        match gate {
            Ok(()) => true,
            Err(err) => {
                blocked += 1;
                let name = labels.get(path).map(String::as_str).unwrap_or(path);
                errors.push(DataError {
                    source: name.to_string(),
                    stage: "security".to_string(),
                    message: err.to_string(),
                });
                false
            }
        }
    });
    (errors, blocked)
}

pub fn live_event(trimmed: &str) -> Option<Value> {
    if trimmed.len() > MAX_LINE_BYTES {
        return None;
    }
    let val = serde_json::from_str::<Value>(trimmed).ok()?;
    crate::journal::liveness::repo_is_live(val.get("repo").and_then(Value::as_str)).then_some(val)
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

fn read_generation_capped(path: &Path, entries: &mut Vec<Value>) {
    let Ok(meta) = std::fs::symlink_metadata(path) else {
        return;
    };
    if !meta.is_file() {
        return;
    }
    let Ok(file) = File::open(path) else {
        return;
    };
    let mut reader = BufReader::new(file);
    let mut buf = Vec::new();
    loop {
        buf.clear();
        let Ok(n) = (&mut reader)
            .take((MAX_LINE_BYTES + 1) as u64)
            .read_until(b'\n', &mut buf)
        else {
            break;
        };
        if n == 0 {
            break;
        }
        if buf.len() > MAX_LINE_BYTES {
            // Drain the rest of the oversized line in bounded chunks without growing `buf`.
            if !buf.ends_with(b"\n") {
                loop {
                    let Ok(avail) = reader.fill_buf() else {
                        return;
                    };
                    if avail.is_empty() {
                        return;
                    }
                    if let Some(pos) = avail.iter().position(|&b| b == b'\n') {
                        reader.consume(pos + 1);
                        break;
                    }
                    let len = avail.len();
                    reader.consume(len);
                }
            }
            continue;
        }
        let s = String::from_utf8_lossy(&buf);
        let trimmed = s.trim();
        if !trimmed.is_empty() {
            if let Some(val) = live_event(trimmed) {
                entries.push(val);
            }
        }
    }
}

struct EntryCache {
    path: PathBuf,
    stamps: (Option<GenStamp>, Option<GenStamp>),
    entries: Arc<Vec<Value>>,
}

fn entry_cache() -> &'static std::sync::Mutex<Option<EntryCache>> {
    static CACHE: std::sync::OnceLock<std::sync::Mutex<Option<EntryCache>>> =
        std::sync::OnceLock::new();
    CACHE.get_or_init(|| std::sync::Mutex::new(None))
}

pub fn read_usage_entries(log_path: &Path) -> Vec<Value> {
    let parent = log_path.parent().unwrap_or_else(|| Path::new("."));
    let rotated_path = parent.join("usage.log.1");
    let stamps = (generation_stamp(&rotated_path), generation_stamp(log_path));
    if let Ok(guard) = entry_cache().lock() {
        if let Some(cached) = guard.as_ref() {
            if cached.path == log_path && cached.stamps == stamps {
                return (*cached.entries).clone();
            }
        }
    }
    let mut entries = Vec::new();
    read_generation_capped(&rotated_path, &mut entries);
    read_generation_capped(log_path, &mut entries);
    let arc = Arc::new(entries);
    if (generation_stamp(&rotated_path), generation_stamp(log_path)) == stamps {
        if let Ok(mut guard) = entry_cache().lock() {
            *guard = Some(EntryCache {
                path: log_path.to_path_buf(),
                stamps,
                entries: Arc::clone(&arc),
            });
        }
    }
    Arc::try_unwrap(arc).unwrap_or_else(|shared| (*shared).clone())
}
