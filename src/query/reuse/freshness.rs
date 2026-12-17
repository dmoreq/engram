//! Binary Fresh/Stale evaluation for `eg reuse`, sharing `staleness.rs`.

use std::collections::{HashMap, HashSet};

use super::target::ResolvedScope;
use super::*;
use crate::query::staleness::{
    fetch_file_meta, file_meta_changed_budgeted, safe_index_path, HASH_BUDGET,
};

#[derive(Default)]
pub(crate) struct FreshnessReport {
    pub(super) stale: bool,
    pub(super) changed_files: usize,
    pub(super) checked_files: usize,
    changed_paths: HashSet<String>,
    checked_paths: HashSet<String>,
}

impl FreshnessReport {
    pub(super) fn merge(&mut self, other: Self) {
        self.changed_paths.extend(other.changed_paths);
        self.checked_paths.extend(other.checked_paths);
        self.changed_files = self.changed_paths.len();
        self.checked_files = self.checked_paths.len();
        self.stale = self.changed_files > 0;
    }

    pub(super) fn headers(&self) -> Vec<String> {
        if self.changed_files > 0 {
            vec![format!(
                "eg: {} of {} result files changed since build — run eg build",
                self.changed_files, self.checked_files
            )]
        } else {
            Vec::new()
        }
    }
}

pub(super) fn evaluate(
    ctx: &QueryCtx<'_>,
    scope: &ResolvedScope,
    candidates: &mut [ReuseCandidate],
) -> Result<FreshnessReport> {
    let mut files: HashSet<String> = scope.files.iter().cloned().collect();
    for c in candidates.iter() {
        files.insert(c.file.clone());
        files.insert(c.canonical_file.clone());
    }
    if files.is_empty() {
        return Ok(FreshnessReport::default());
    }

    let mut path_list: Vec<String> = files.into_iter().collect();
    path_list.sort();
    let refs: Vec<&str> = path_list.iter().map(String::as_str).collect();
    let meta_map: HashMap<String, (i64, i64, i64)> =
        fetch_file_meta(ctx.conn, &refs)?.into_iter().collect();

    let mut remaining_bytes = HASH_BUDGET;
    let mut changed_files = 0usize;
    let mut unsafe_files = HashSet::new();
    let mut stale_files = HashSet::new();

    for path in &path_list {
        if !safe_index_path(path) {
            unsafe_files.insert(path.clone());
            stale_files.insert(path.clone());
            changed_files += 1;
            continue;
        }
        let is_stale = meta_map.get(path.as_str()).is_some_and(|&stored| {
            file_meta_changed_budgeted(ctx.root, path, stored, &mut remaining_bytes)
        });
        if is_stale {
            stale_files.insert(path.clone());
            changed_files += 1;
        }
    }

    for candidate in candidates.iter_mut() {
        let file_stale = stale_files.contains(&candidate.file);
        let canon_stale = stale_files.contains(&candidate.canonical_file);
        if !file_stale && !canon_stale {
            continue;
        }
        let reason = if (file_stale && unsafe_files.contains(&candidate.file))
            || (canon_stale && unsafe_files.contains(&candidate.canonical_file))
        {
            ReasonCode::UnsafePath
        } else {
            ReasonCode::StaleIndex
        };
        if !candidate.reasons.contains(&reason) {
            candidate.reasons.push(reason);
            candidate.reasons.sort_by_key(|r| r.as_str());
        }
        candidate.confidence = ReuseConfidence::Low;
    }

    Ok(FreshnessReport {
        stale: changed_files > 0,
        changed_files: stale_files.len(),
        checked_files: path_list.len(),
        changed_paths: stale_files,
        checked_paths: path_list.into_iter().collect(),
    })
}
