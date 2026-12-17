//! `reuse --deep` verdict cache with 4 MiB deduplicated compaction.

use std::collections::HashMap;
use std::path::Path;

const MAX_CACHE_BYTES: u64 = 4 * 1024 * 1024;

/// Load `key -> verdict JSON` from `.engram/judge-cache.jsonl`.
/// Best-effort by contract: missing or malformed lines are skipped.
pub(crate) fn load_judge_cache(root: &Path) -> HashMap<String, String> {
    let mut cache = HashMap::new();
    if crate::db::reject_symlink(&crate::db::eg_dir(root), ".engram directory").is_err() {
        return cache;
    }
    let path = super::judge_cache_path(root);
    if crate::db::reject_symlink(&path, "judge cache").is_err() {
        return cache;
    }
    let Some(raw) = crate::walk::read_capped(&path, super::ROTATE_BYTES) else {
        return cache;
    };
    for line in raw.lines() {
        let Ok(value) = serde_json::from_str::<serde_json::Value>(line) else {
            continue;
        };
        let (Some(key), Some(verdict)) = (
            value.get("key").and_then(|v| v.as_str()),
            value.get("verdict").and_then(|v| v.as_str()),
        ) else {
            continue;
        };
        cache.insert(key.to_string(), verdict.to_string());
    }
    cache
}

/// Append freshly judged verdicts, compacting deduplicated entries past 4 MiB.
pub(crate) fn store_judge_cache(root: &Path, entries: &[(String, String)]) {
    if entries.is_empty() || crate::db::reject_tracked_eg_dir(root).is_err() {
        return;
    }
    let Ok(dir) = crate::db::ensure_eg_dir(root) else {
        return;
    };
    let path = dir.join("judge-cache.jsonl");
    let mut text = String::new();
    for (key, verdict) in entries {
        let Ok(line) = serde_json::to_string(&serde_json::json!({"key": key, "verdict": verdict}))
        else {
            continue;
        };
        text.push_str(&line);
        text.push('\n');
    }
    super::append_line(&path, &text);
    let size = crate::db::file_size(&path);
    if size > MAX_CACHE_BYTES {
        compact_judge_cache(root, &path);
    }
}

fn compact_judge_cache(root: &Path, path: &Path) {
    let map = load_judge_cache(root);
    if map.is_empty() {
        return;
    }
    let mut keys: Vec<&String> = map.keys().collect();
    keys.sort();
    let mut bytes = Vec::new();
    for key in keys {
        if let Some(verdict) = map.get(key) {
            if let Ok(line) =
                serde_json::to_string(&serde_json::json!({"key": key, "verdict": verdict}))
            {
                bytes.extend_from_slice(line.as_bytes());
                bytes.push(b'\n');
            }
        }
    }
    let _ = super::atomic_write_file(path, &bytes);
}
