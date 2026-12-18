//! Fail-closed pure-Rust `.git/index` (DIRC v2/v3) scanner for
//! `reject_tracked_eg_dir`. Any unsupported layout (DIRC v4, split-index,
//! SHA-256 object format, > 32 MiB index, symlink, or truncated trailer)
//! returns `None` so callers fall back to `git ls-files`.

use std::fs;
use std::path::{Path, PathBuf};

use super::paths::eg_dir;

const MAX_GIT_INDEX_BYTES: u64 = 32 * 1024 * 1024;
const SHA1_TRAILER_LEN: usize = 20;

#[derive(Clone, Debug)]
pub(crate) struct DircEntry {
    pub path: String,
    pub mtime_sec: u32,
    pub mtime_nsec: u32,
    pub size: u32,
}

pub(crate) fn index_file_path(root: &Path) -> Option<PathBuf> {
    crate::repo::resolve_git_dirs(root).map(|(git_dir, _)| git_dir.join("index"))
}

fn is_sha256_repo(root: &Path) -> Option<bool> {
    let (_, common_dir) = crate::repo::resolve_git_dirs(root)?;
    let raw = crate::walk::read_capped(&common_dir.join("config"), 256 * 1024)?;
    for line in raw.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') || trimmed.starts_with(';') {
            continue;
        }
        if let Some((k, v)) = trimmed.split_once('=') {
            if k.trim().eq_ignore_ascii_case("objectformat") {
                return Some(!v.trim().eq_ignore_ascii_case("sha1"));
            }
        }
    }
    Some(false)
}

fn is_tracked_eg_entry(
    root: &Path,
    entry_path: &[u8],
    canonical_eg: &mut Option<Option<PathBuf>>,
) -> bool {
    let first = entry_path
        .split(|&b| b == b'/')
        .next()
        .unwrap_or(entry_path);
    if first == b".engram" {
        return true;
    }
    if first.eq_ignore_ascii_case(b".engram") {
        let expected = canonical_eg.get_or_insert_with(|| fs::canonicalize(eg_dir(root)).ok());
        if expected.is_some() {
            let variant = root.join(String::from_utf8_lossy(first).as_ref());
            return fs::canonicalize(&variant).ok().as_ref() == expected.as_ref();
        }
    }
    false
}

/// Probe `<git_dir>/index` directly for tracked `.engram` entries.
/// Returns `Some(true)` if tracked, `Some(false)` if proven untracked,
/// or `None` to fall back to `git ls-files`.
pub(crate) fn probe_tracked_engram_dirc(root: &Path, index_path: &Path) -> Option<bool> {
    if is_sha256_repo(root) != Some(false) {
        return None;
    }
    let meta = match fs::symlink_metadata(index_path) {
        Ok(m) => m,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            return index_path
                .parent()
                .is_some_and(|p| p.is_dir())
                .then_some(false);
        }
        Err(_) => return None,
    };
    if meta.file_type().is_symlink() || !meta.is_file() || meta.len() > MAX_GIT_INDEX_BYTES {
        return None;
    }
    let bytes = fs::read(index_path).ok()?;
    parse_dirc_bytes(root, &bytes)
}

pub(crate) fn parse_dirc_bytes(root: &Path, bytes: &[u8]) -> Option<bool> {
    if bytes.len() < 12 + SHA1_TRAILER_LEN || &bytes[0..4] != b"DIRC" {
        return None;
    }
    let version = u32::from_be_bytes(bytes[4..8].try_into().ok()?);
    if !matches!(version, 2 | 3) {
        return None;
    }
    let num_entries = u32::from_be_bytes(bytes[8..12].try_into().ok()?) as usize;
    let payload_end = bytes.len() - SHA1_TRAILER_LEN;
    let mut pos = 12usize;
    let mut canonical_eg: Option<Option<PathBuf>> = None;

    for _ in 0..num_entries {
        if pos.checked_add(62)? > payload_end {
            return None;
        }
        let flags = u16::from_be_bytes(bytes[pos + 60..pos + 62].try_into().ok()?);
        let header_len = if version == 3 && (flags & 0x4000) != 0 {
            64usize
        } else {
            62usize
        };
        let path_start = pos.checked_add(header_len)?;
        if path_start >= payload_end {
            return None;
        }
        let path_len = bytes[path_start..payload_end]
            .iter()
            .position(|&b| b == 0)?;
        let entry_path = &bytes[path_start..path_start + path_len];
        if is_tracked_eg_entry(root, entry_path, &mut canonical_eg) {
            return Some(true);
        }
        let raw_len = header_len.checked_add(path_len)?.checked_add(1)?;
        let padded = (raw_len.checked_add(7)?) & !7;
        pos = pos.checked_add(padded)?;
        if pos > payload_end {
            return None;
        }
    }

    while pos < payload_end {
        if pos.checked_add(8)? > payload_end {
            return None;
        }
        let sig = &bytes[pos..pos + 4];
        if sig == b"link" || !sig.iter().all(|b| b.is_ascii_alphabetic()) {
            return None;
        }
        let ext_len = u32::from_be_bytes(bytes[pos + 4..pos + 8].try_into().ok()?) as usize;
        pos = pos.checked_add(8)?.checked_add(ext_len)?;
        if pos > payload_end {
            return None;
        }
    }

    (pos == payload_end).then_some(false)
}

/// Read `(index_mtime_sec, entries)` from `<git_dir>/index` using the same
/// fail-closed DIRC v2/v3 validator. Returns `None` for unborn/missing index,
/// DIRC v4, split-index, SHA-256, or any non-standard layout.
pub(crate) fn read_dirc_entries(root: &Path) -> Option<(i64, Vec<DircEntry>)> {
    if is_sha256_repo(root) != Some(false) {
        return None;
    }
    let index_path = index_file_path(root)?;
    let meta = fs::symlink_metadata(&index_path).ok()?;
    if meta.file_type().is_symlink() || !meta.is_file() || meta.len() > MAX_GIT_INDEX_BYTES {
        return None;
    }
    let idx_mtime_sec = super::metadata_mtime(&meta).map(|ns| ns / 1_000_000_000)?;
    let bytes = fs::read(&index_path).ok()?;
    if bytes.len() < 12 + SHA1_TRAILER_LEN || &bytes[0..4] != b"DIRC" {
        return None;
    }
    let version = u32::from_be_bytes(bytes[4..8].try_into().ok()?);
    if !matches!(version, 2 | 3) {
        return None;
    }
    let num_entries = u32::from_be_bytes(bytes[8..12].try_into().ok()?) as usize;
    let payload_end = bytes.len() - SHA1_TRAILER_LEN;
    let mut pos = 12usize;
    let mut entries = Vec::with_capacity(num_entries.min(65536));

    for _ in 0..num_entries {
        if pos.checked_add(62)? > payload_end {
            return None;
        }
        let mtime_sec = u32::from_be_bytes(bytes[pos + 8..pos + 12].try_into().ok()?);
        let mtime_nsec = u32::from_be_bytes(bytes[pos + 12..pos + 16].try_into().ok()?);
        let size = u32::from_be_bytes(bytes[pos + 36..pos + 40].try_into().ok()?);
        let flags = u16::from_be_bytes(bytes[pos + 60..pos + 62].try_into().ok()?);
        let header_len = if version == 3 && (flags & 0x4000) != 0 {
            64usize
        } else {
            62usize
        };
        let path_start = pos.checked_add(header_len)?;
        if path_start >= payload_end {
            return None;
        }
        let path_len = bytes[path_start..payload_end]
            .iter()
            .position(|&b| b == 0)?;
        let entry_path = std::str::from_utf8(&bytes[path_start..path_start + path_len]).ok()?;
        entries.push(DircEntry {
            path: entry_path.to_string(),
            mtime_sec,
            mtime_nsec,
            size,
        });
        let raw_len = header_len.checked_add(path_len)?.checked_add(1)?;
        let padded = (raw_len.checked_add(7)?) & !7;
        pos = pos.checked_add(padded)?;
        if pos > payload_end {
            return None;
        }
    }

    while pos < payload_end {
        if pos.checked_add(8)? > payload_end {
            return None;
        }
        let sig = &bytes[pos..pos + 4];
        if sig == b"link" || !sig.iter().all(|b| b.is_ascii_alphabetic()) {
            return None;
        }
        let ext_len = u32::from_be_bytes(bytes[pos + 4..pos + 8].try_into().ok()?) as usize;
        pos = pos.checked_add(8)?.checked_add(ext_len)?;
        if pos > payload_end {
            return None;
        }
    }

    (pos == payload_end).then_some((idx_mtime_sec, entries))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::test_support::{make_dir_all, remove_tree, stripped_git, temp_root, write_file};

    #[test]
    fn dirc_probe_handles_fresh_untracked_tracked_and_worktree() {
        let root = temp_root("dirc-probe");
        let main = root.join("main");
        make_dir_all(&main).unwrap();
        assert!(stripped_git()
            .current_dir(&main)
            .args(["init", "-q"])
            .status()
            .unwrap()
            .success());

        // Fresh repo before any git add: no index file yet -> Some(false).
        let idx = index_file_path(&main).unwrap();
        assert_eq!(probe_tracked_engram_dirc(&main, &idx), Some(false));

        // Track normal source file and commit so a worktree can be created.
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
        assert_eq!(probe_tracked_engram_dirc(&main, &idx), Some(false));

        // Linked worktree resolves its own gitdir/index cleanly.
        let wt = root.join("wt");
        assert!(stripped_git()
            .current_dir(&main)
            .args(["worktree", "add", "-q", "-b", "wt-b"])
            .arg(&wt)
            .status()
            .unwrap()
            .success());
        let wt_idx = index_file_path(&wt).unwrap();
        assert_eq!(probe_tracked_engram_dirc(&wt, &wt_idx), Some(false));

        // Tracking .engram/index.db is detected immediately in both repos.
        make_dir_all(wt.join(".engram")).unwrap();
        write_file(wt.join(".engram/index.db"), b"x").unwrap();
        assert!(stripped_git()
            .current_dir(&wt)
            .args(["add", "-f", ".engram/index.db"])
            .status()
            .unwrap()
            .success());
        assert_eq!(probe_tracked_engram_dirc(&wt, &wt_idx), Some(true));

        remove_tree(&root);
    }

    #[test]
    fn dirc_parser_returns_none_for_v4_and_split_index_link_extension() {
        let root = temp_root("dirc-fallback");
        // Synthetic DIRC v4 header (0 entries + 20-byte trailer).
        let mut v4 = Vec::from(*b"DIRC\x00\x00\x00\x04\x00\x00\x00\x00");
        v4.extend_from_slice(&[0u8; 20]);
        assert_eq!(parse_dirc_bytes(&root, &v4), None);

        // Synthetic DIRC v2 with 0 entries and a `link` split-index extension.
        let mut split = Vec::from(*b"DIRC\x00\x00\x00\x02\x00\x00\x00\x00link\x00\x00\x00\x00");
        split.extend_from_slice(&[0u8; 20]);
        assert_eq!(parse_dirc_bytes(&root, &split), None);
        remove_tree(&root);
    }
}
