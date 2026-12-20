//! Git diff execution and unified-diff hunk parsing for `eg impact --diff`.

use crate::error::{EgError, Result};
use std::path::Path;

#[derive(Clone, Copy, Debug)]
pub(crate) struct HunkRange {
    pub(crate) start: i64,
    pub(crate) end: i64,
}

#[derive(Debug)]
pub(crate) struct DiffFileHunks {
    pub(crate) rel_path: String,
    pub(crate) deleted: bool,
    pub(crate) old_ranges: Vec<HunkRange>,
    pub(crate) new_ranges: Vec<HunkRange>,
}

pub(super) fn validate_git_ref(raw: &str) -> Result<&str> {
    let trimmed = raw.trim();
    if trimmed.is_empty()
        || trimmed.len() > 256
        || trimmed.starts_with('-')
        || trimmed.contains("..")
        || trimmed.contains(':')
        || trimmed.chars().any(|c| c.is_whitespace() || c.is_control())
    {
        return Err(EgError::Usage(format!("invalid git base ref '{raw}'")));
    }
    Ok(trimmed)
}

pub(super) fn resolve_merge_base(root: &Path, base_ref: &str) -> Result<String> {
    let valid = validate_git_ref(base_ref)?;
    let out = crate::repo::clean_git_command(Some(root), &["merge-base", valid, "HEAD"])
        .output()
        .map_err(|e| EgError::Internal(format!("failed to run git merge-base: {e}")))?;
    if out.status.success() {
        let sha = String::from_utf8_lossy(&out.stdout).trim().to_string();
        if !sha.is_empty() {
            return Ok(sha);
        }
    }
    Err(EgError::Usage(format!(
        "git merge-base failed for '{valid}'"
    )))
}

pub(super) fn read_git_file_at_ref(root: &Path, rev: &str, rel_path: &str) -> Option<Vec<u8>> {
    if !crate::query::staleness::safe_index_path(rel_path) {
        return None;
    }
    let spec = format!("{rev}:{rel_path}");
    let out = crate::repo::clean_git_command(Some(root), &["show", &spec])
        .output()
        .ok()?;
    if !out.status.success() || out.stdout.len() > crate::walk::MAX_FILE_SIZE as usize {
        return None;
    }
    Some(out.stdout)
}

pub(crate) fn run_git_diff(root: &Path, staged: bool, merge_base: Option<&str>) -> Result<String> {
    if !staged && merge_base.is_none() {
        if let Some(cached) = super::git_cache::cached_git_diff_head(root, None)? {
            return Ok(cached);
        }
    }
    let range = merge_base.map(|b| format!("{b}..HEAD"));
    let mut args = vec![
        "diff",
        "-U0",
        "--no-ext-diff",
        "--src-prefix=a/",
        "--dst-prefix=b/",
    ];
    if let Some(ref r) = range {
        args.push(r.as_str());
    } else {
        if staged {
            args.push("--cached");
        }
        args.push("HEAD");
    }
    let out = crate::repo::clean_git_command(Some(root), &args)
        .output()
        .map_err(|e| EgError::Internal(format!("failed to run git diff: {e}")))?;
    if !out.status.success() {
        let stderr = String::from_utf8_lossy(&out.stderr);
        return Err(EgError::Usage(format!(
            "git diff failed: {}",
            stderr.trim()
        )));
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

fn strip_diff_prefix(raw: &str, prefix: &str) -> Option<String> {
    let trimmed = raw.trim().trim_matches('"');
    trimmed.strip_prefix(prefix).map(|s| s.replace('\\', "/"))
}

pub(crate) fn parse_diff_hunks(diff_text: &str) -> Vec<DiffFileHunks> {
    let mut files: Vec<DiffFileHunks> = Vec::new();
    let mut pending_old: Option<String> = None;
    let mut current: Option<DiffFileHunks> = None;
    let mut in_header = true;

    for line in diff_text.lines() {
        if line.starts_with("diff --git ") {
            if let Some(prev) = current.take() {
                files.push(prev);
            }
            pending_old = None;
            in_header = true;
            continue;
        }
        if in_header {
            if let Some(rest) = line.strip_prefix("--- ") {
                if let Some(prev) = current.take() {
                    files.push(prev);
                }
                pending_old = strip_diff_prefix(rest, "a/");
            } else if let Some(rest) = line.strip_prefix("+++ ") {
                let trimmed = rest.trim();
                if trimmed == "/dev/null" {
                    if let Some(old_path) = pending_old.take() {
                        current = Some(DiffFileHunks {
                            rel_path: old_path,
                            deleted: true,
                            old_ranges: Vec::new(),
                            new_ranges: Vec::new(),
                        });
                    }
                } else if let Some(new_path) = strip_diff_prefix(trimmed, "b/") {
                    pending_old = None;
                    current = Some(DiffFileHunks {
                        rel_path: new_path,
                        deleted: false,
                        old_ranges: Vec::new(),
                        new_ranges: Vec::new(),
                    });
                }
            }
        }
        if line.starts_with("@@ ") {
            in_header = false;
            if let (Some(file), Some((old_r, new_r))) = (current.as_mut(), parse_hunk_range(line)) {
                file.old_ranges.push(old_r);
                file.new_ranges.push(new_r);
            }
        }
    }
    if let Some(prev) = current.take() {
        files.push(prev);
    }
    files
}

fn parse_hunk_side(token: &str, prefix: char) -> Option<HunkRange> {
    let body = token.strip_prefix(prefix)?;
    let (start_s, count_s) = match body.split_once(',') {
        Some((s, c)) => (s, Some(c)),
        None => (body, None),
    };
    let start: i64 = start_s.parse().ok()?;
    let count: i64 = match count_s {
        Some(c) => c.parse().ok()?,
        None => 1,
    };
    let s = start.max(1);
    let e = if count <= 0 { s } else { start + count - 1 };
    Some(HunkRange { start: s, end: e })
}

fn parse_hunk_range(header: &str) -> Option<(HunkRange, HunkRange)> {
    let rest = header.strip_prefix("@@ ")?;
    let end_marker = rest.find(" @@")?;
    let coords = &rest[..end_marker];
    let mut parts = coords.split_whitespace();
    let old_r = parse_hunk_side(parts.next()?, '-')?;
    let new_r = parse_hunk_side(parts.next()?, '+')?;
    Some((old_r, new_r))
}
