//! Git diff execution and unified-diff hunk parsing for `eg impact --diff`.

use crate::error::{EgError, Result};
use std::path::Path;
use std::process::Command;

#[derive(Clone, Copy, Debug)]
pub(super) struct HunkRange {
    pub(super) start: i64,
    pub(super) end: i64,
}

#[derive(Debug)]
pub(super) struct DiffFileHunks {
    pub(super) rel_path: String,
    pub(super) deleted: bool,
    pub(super) old_ranges: Vec<HunkRange>,
    pub(super) new_ranges: Vec<HunkRange>,
}

pub(super) fn run_git_diff(root: &Path, staged: bool) -> Result<String> {
    let mut cmd = Command::new("git");
    cmd.current_dir(root);
    cmd.args([
        "diff",
        "-U0",
        "--no-ext-diff",
        "--src-prefix=a/",
        "--dst-prefix=b/",
    ]);
    if staged {
        cmd.arg("--cached");
    }
    cmd.arg("HEAD");
    let out = cmd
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

pub(super) fn parse_diff_hunks(diff_text: &str) -> Vec<DiffFileHunks> {
    let mut files: Vec<DiffFileHunks> = Vec::new();
    let mut pending_old: Option<String> = None;
    let mut current: Option<DiffFileHunks> = None;

    for line in diff_text.lines() {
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
        } else if line.starts_with("@@ ") {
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
