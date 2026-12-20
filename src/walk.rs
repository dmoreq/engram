//! Repository walk: `ignore` WalkBuilder from the git root discovered upward,
//! `.engram/` skipped unconditionally, per-file size cap 1 MB (skipped + counted),
//! extension allowlist per language generation.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use ignore::WalkBuilder;

use crate::error::{EgError, Result};

mod cargo_manifest;
use cargo_manifest::crate_name_for_rs_cached;

pub const MAX_FILE_SIZE: u64 = 1024 * 1024;

/// Walk allowlist (P2: Python + TypeScript/TSX + JavaScript/JSX + Rust),
/// derived from the master extension table `parse::SOURCE_EXTENSIONS` — one
/// row there adds the extension to the walk, `Lang::from_rel`, module stems,
/// and the query guards.
pub fn source_exts() -> Vec<&'static str> {
    crate::parse::source_ext_names().collect()
}

#[derive(Clone)]
pub struct WalkedFile {
    /// Absolute path on disk (for reading and stat'ing).
    pub abs: PathBuf,
    /// Repo-root-relative path with forward slashes (stored in the index).
    pub rel: String,
    pub size: u64,
    /// Nanosecond-precision stat mtime captured during the walk, so the build
    /// does not stat the same path again for classification and the files row.
    pub mtime: i64,
    /// Pre-resolved Cargo crate name for `.rs` files (`None` for non-Rust or unmanifested).
    pub crate_name: Option<String>,
}

pub struct WalkStats {
    pub files: Vec<WalkedFile>,
    /// Files skipped for exceeding the size cap (counted, per spec).
    pub skipped_large: usize,
}

pub fn discover_root(explicit: Option<&Path>) -> Result<PathBuf> {
    let root = match explicit {
        Some(p) => {
            if !p.is_dir() {
                return Err(EgError::Usage(format!(
                    "--root {} is not a directory",
                    p.display()
                )));
            }
            std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf())
        }
        None => {
            let cwd = std::env::current_dir()
                .map_err(|e| EgError::Internal(format!("cannot read cwd: {e}")))?;
            let cwd = std::fs::canonicalize(&cwd).unwrap_or(cwd);
            find_git_root(&cwd).ok_or_else(|| {
                EgError::Usage("no git root ancestor found — pass --root <path>".to_string())
            })?
        }
    };
    reject_filesystem_root(&root)?;
    Ok(root)
}

/// The filesystem root is never a project. Every surface would create its
/// `.engram/` there: an MCP client that reports `rootUri` of `/`, or a file
/// argument outside any repository, used to reach this and fail later with an
/// opaque I/O error. Refuse it at resolution time with the usage contract.
fn reject_filesystem_root(root: &Path) -> Result<()> {
    if root.parent().is_none() {
        return Err(EgError::Usage(format!(
            "{} is the filesystem root — pass --root <repository>",
            root.display()
        )));
    }
    Ok(())
}

pub(crate) fn find_git_root(start: &Path) -> Option<PathBuf> {
    let mut cur = start.to_path_buf();
    loop {
        if cur.join(".git").exists() {
            return Some(cur);
        }
        if !cur.pop() {
            return None;
        }
    }
}

/// Walk `root` collecting files whose extension is in `exts`.
///
/// When `git ls-files` succeeds, the repository-relative path list is the
/// source of truth: tracked plus untracked-unignored files, which is exactly
/// the set `git` would show. Iterating that list avoids descending ignored
/// trees (`target/`, `node_modules/`, generated output), so a huge ignored
/// corpus costs no directory traversal and an unreadable ignored directory
/// cannot fail the build. `WalkBuilder` remains the fallback when git is
/// absent or the probe fails.
pub fn walk(root: &Path, exts: &[&str]) -> Result<WalkStats> {
    if let Some(rels) = cached_git_visible_paths(root) {
        return Ok(walk_git_visible(root, &rels, exts));
    }
    if let Some(rels) = git_visible_paths(root) {
        store_walk_cache(root, &rels);
        return Ok(walk_git_visible(root, &rels, exts));
    }
    walk_fallback(root, exts)
}

struct CachedWalk {
    root: PathBuf,
    git_index_mtime: i64,
    ignore_stamps: Vec<(PathBuf, Option<(u64, i64)>)>,
    dir_mtimes: Vec<(PathBuf, i64)>,
    rels: Vec<String>,
}

static WALK_CACHE: std::sync::OnceLock<std::sync::Mutex<Option<CachedWalk>>> =
    std::sync::OnceLock::new();

fn path_stamp(path: &Path) -> Option<(u64, i64)> {
    let meta = std::fs::symlink_metadata(path).ok()?;
    let mtime = crate::db::metadata_mtime(&meta)?;
    Some((meta.len(), mtime))
}

fn collect_ignore_stamps(
    canon_root: &Path,
    dirs: &[(PathBuf, i64)],
) -> Vec<(PathBuf, Option<(u64, i64)>)> {
    let mut out = Vec::with_capacity(dirs.len() + 1);
    for (d, _) in dirs {
        let ig = d.join(".gitignore");
        if ig.exists() || d == canon_root {
            out.push((ig.clone(), path_stamp(&ig)));
        }
    }
    if let Some((_, common_dir)) = crate::repo::resolve_git_dirs(canon_root) {
        let excl = common_dir.join("info/exclude");
        out.push((excl.clone(), path_stamp(&excl)));
    }
    out
}

fn collect_dir_mtimes(canon_root: &Path) -> Option<Vec<(PathBuf, i64)>> {
    let mut builder = WalkBuilder::new(canon_root);
    builder.hidden(false);
    builder.filter_entry(|entry| {
        let name = entry.file_name().to_str().unwrap_or("");
        name != ".git" && name != ".engram"
    });
    let mut out = Vec::new();
    for entry in builder.build() {
        let Ok(e) = entry else {
            return None;
        };
        if e.file_type().is_some_and(|ft| ft.is_dir()) {
            let p = e.into_path();
            let mtime = crate::db::stat_mtime(&p)?;
            out.push((p, mtime));
        }
    }
    Some(out)
}

fn cached_git_visible_paths(root: &Path) -> Option<Vec<String>> {
    let canon_root = std::fs::canonicalize(root).ok()?;
    let idx_path = crate::db::index_file_path(&canon_root)?;
    let idx_mtime = crate::db::stat_mtime(&idx_path)?;
    let cell = WALK_CACHE.get_or_init(|| std::sync::Mutex::new(None));
    let guard = cell.lock().ok()?;
    let cached = guard.as_ref()?;
    if cached.root != canon_root || cached.git_index_mtime != idx_mtime {
        return None;
    }
    for (p, expected) in &cached.ignore_stamps {
        if path_stamp(p) != *expected {
            return None;
        }
    }
    for (d, expected) in &cached.dir_mtimes {
        if crate::db::stat_mtime(d) != Some(*expected) {
            return None;
        }
    }
    Some(cached.rels.clone())
}

fn store_walk_cache(root: &Path, rels: &[String]) {
    let Some(canon_root) = std::fs::canonicalize(root).ok() else {
        return;
    };
    let Some(idx_path) = crate::db::index_file_path(&canon_root) else {
        return;
    };
    let Some(idx_mtime) = crate::db::stat_mtime(&idx_path) else {
        return;
    };
    let Some(dir_mtimes) = collect_dir_mtimes(&canon_root) else {
        return;
    };
    let ignore_stamps = collect_ignore_stamps(&canon_root, &dir_mtimes);
    let cell = WALK_CACHE.get_or_init(|| std::sync::Mutex::new(None));
    if let Ok(mut guard) = cell.lock() {
        *guard = Some(CachedWalk {
            root: canon_root,
            git_index_mtime: idx_mtime,
            ignore_stamps,
            dir_mtimes,
            rels: rels.to_vec(),
        });
    }
}

/// `git ls-files -co --exclude-standard -z`: tracked plus untracked-unignored
/// paths, repository-relative with forward slashes. `None` when git is
/// unavailable or the command fails.
fn git_visible_paths(root: &Path) -> Option<Vec<String>> {
    let out = crate::repo::git_cmd(root, &["ls-files", "-co", "--exclude-standard", "-z"])?;
    Some(
        String::from_utf8_lossy(&out.stdout)
            .split('\0')
            .filter(|l| !l.is_empty())
            .map(|l| l.replace('\\', "/"))
            .collect(),
    )
}

/// Shared walk tail: one deterministic path order, one stats shape.
fn finish_walk(mut files: Vec<WalkedFile>, skipped_large: usize) -> WalkStats {
    files.sort_by(|a, b| a.rel.cmp(&b.rel));
    WalkStats {
        files,
        skipped_large,
    }
}

/// One candidate path's guard-chain verdict in [`walk_git_visible`]: index the
/// file with this metadata, skip it, or skip it as over-cap (counted for the
/// build report).
enum WalkVerdict {
    Index(std::fs::Metadata),
    Skip,
    OverCap,
}

/// The guard chain for one git-visible path: `.engram/` membership,
/// extension allowlist, ancestor-symlink containment, symlink leaf, non-file,
/// and size cap. The metadata is stat'ed exactly once, here.
fn walk_verdict(
    rel: &str,
    root: &Path,
    exts: &[&str],
    root_canon: &Path,
    parent_contained: &mut HashMap<PathBuf, bool>,
) -> WalkVerdict {
    // Whole-segment equality keeps application paths such as `src/engram/`
    // indexed while both confinement directories stay out of the graph.
    if rel.split('/').any(|seg| seg == ".engram") {
        return WalkVerdict::Skip;
    }
    let ext = Path::new(rel)
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("");
    if !exts.contains(&ext) {
        return WalkVerdict::Skip;
    }
    let path = root.join(rel);
    // An ancestor component can be a symlink even when the leaf is a
    // regular file. Check the canonical parent stays inside the canonical
    // root before any metadata or read, so a tracked path cannot expose
    // content outside the repository.
    let parent = path.parent().unwrap_or(root);
    let contained = *parent_contained
        .entry(parent.to_path_buf())
        .or_insert_with(|| {
            std::fs::canonicalize(parent)
                .map(|p| p.starts_with(root_canon))
                .unwrap_or(false)
        });
    if !contained {
        return WalkVerdict::Skip;
    }
    // symlink_metadata does not follow links, so a symlink to a source
    // file is skipped rather than indexed under a second path.
    let Ok(metadata) = std::fs::symlink_metadata(&path) else {
        return WalkVerdict::Skip;
    };
    if metadata.file_type().is_symlink() || !metadata.is_file() {
        return WalkVerdict::Skip;
    }
    if metadata.len() > MAX_FILE_SIZE {
        return WalkVerdict::OverCap;
    }
    WalkVerdict::Index(metadata)
}

/// Stat each git-visible path once. Missing paths (staged deletions), symlinks,
/// directories (submodules), `.engram/`, unsupported extensions, and files over
/// `MAX_FILE_SIZE` are skipped; the size cap is counted for the build report.
fn walk_git_visible(root: &Path, rels: &[String], exts: &[&str]) -> WalkStats {
    let mut files = Vec::new();
    let mut skipped_large = 0usize;
    let root_canon = std::fs::canonicalize(root).unwrap_or_else(|_| root.to_path_buf());
    let mut parent_contained: HashMap<PathBuf, bool> = HashMap::new();
    let mut crate_by_dir: HashMap<PathBuf, Option<String>> = HashMap::new();
    for rel in rels {
        let metadata = match walk_verdict(rel, root, exts, &root_canon, &mut parent_contained) {
            WalkVerdict::Index(metadata) => metadata,
            WalkVerdict::Skip => continue,
            WalkVerdict::OverCap => {
                skipped_large += 1;
                continue;
            }
        };
        // The single nanosecond arithmetic lives in db::metadata_mtime; the
        // walk passes its already-stat'ed metadata so no path is stat'ed twice.
        let mtime = crate::db::metadata_mtime(&metadata).unwrap_or(0);
        let abs = root.join(rel);
        let crate_name = crate_name_for_rs_cached(&abs, &mut crate_by_dir);
        files.push(WalkedFile {
            abs,
            rel: rel.clone(),
            size: metadata.len(),
            mtime,
            crate_name,
        });
    }
    finish_walk(files, skipped_large)
}

/// Shared "open a plain file" frame: reject symlinks and special files via
/// `symlink_metadata` before opening; a path whose metadata is unavailable
/// falls through to the open error. `Ok(None)` is a rejected non-regular
/// path; callers keep their own cap and error contract on top.
pub(crate) fn open_regular_file(path: &Path) -> std::io::Result<Option<std::fs::File>> {
    if let Ok(meta) = std::fs::symlink_metadata(path) {
        if !meta.is_file() {
            return Ok(None);
        }
    }
    std::fs::File::open(path).map(Some)
}

/// Read a file with a hard allocation bound. The walk captured the size, but
/// the file can grow or be replaced before this read. `take(MAX_FILE_SIZE + 1)`
/// prevents an unbounded allocation, and an over-cap result is an error rather
/// than a truncated parse.
pub fn read_bounded(path: &Path) -> Result<Vec<u8>> {
    use std::io::Read;
    let not_regular = || EgError::Internal(format!("not a regular file: {}", path.display()));
    let file = match open_regular_file(path)? {
        Some(file) => file,
        None => return Err(not_regular()),
    };
    let meta = file.metadata()?;
    if !meta.is_file() {
        return Err(not_regular());
    }
    if meta.len() > MAX_FILE_SIZE {
        return Err(EgError::Internal(format!(
            "file exceeds the 1 MiB cap after walk: {}",
            path.display()
        )));
    }
    let mut bytes = Vec::with_capacity(meta.len() as usize);
    let mut reader = file.take(MAX_FILE_SIZE + 1);
    reader.read_to_end(&mut bytes)?;
    if bytes.len() as u64 > MAX_FILE_SIZE {
        return Err(EgError::Internal(format!(
            "file grew past the 1 MiB cap during read: {}",
            path.display()
        )));
    }
    Ok(bytes)
}

/// Resolve a repo-relative path inside `root`, rejecting absolute paths,
/// `..` traversal, and symlink escapes outside `root`.
pub fn contained_path(root: &Path, rel: &str) -> Option<PathBuf> {
    let p = Path::new(rel);
    if p.is_absolute() || rel.split('/').any(|c| c == "..") {
        return None;
    }
    let canon_root = std::fs::canonicalize(root).ok()?;
    let canon = std::fs::canonicalize(root.join(p)).ok()?;
    canon.starts_with(&canon_root).then_some(canon)
}

/// Read a small, size-capped text file, refusing symlinks and non-regular
/// files before any open (a FIFO would block the reader) and capping the read
/// so a hostile file cannot force an unbounded allocation. Shared by the git
/// directory readers (`HEAD`, loose refs, `.git` pointers, `commondir`): each
/// holds one short line, and a larger file is not a value this reader trusts.
pub(crate) fn read_capped(path: &Path, cap: u64) -> Option<String> {
    use std::io::Read as _;
    let meta = std::fs::symlink_metadata(path).ok()?;
    if !meta.is_file() || meta.file_type().is_symlink() {
        return None;
    }
    let mut file = std::fs::File::open(path).ok()?;
    let mut raw = Vec::new();
    (&mut file).take(cap + 1).read_to_end(&mut raw).ok()?;
    if raw.len() as u64 > cap {
        return None;
    }
    String::from_utf8(raw).ok()
}

/// Fallback discovery when git cannot answer: `ignore`'s textual rules.
fn walk_fallback(root: &Path, exts: &[&str]) -> Result<WalkStats> {
    let mut builder = WalkBuilder::new(root);
    // Respect .gitignore/.ignore (node_modules and build dirs vanish here).
    // Hidden files are kept so dot-directories are governed solely by the
    // explicit confinement-directory filter below, not by ignore's hidden
    // heuristic.
    builder.hidden(false);
    builder.filter_entry(|entry| {
        let name = entry.file_name();
        name != std::ffi::OsStr::new(".engram") && name != std::ffi::OsStr::new(".git")
    });

    let mut files = Vec::new();
    let mut skipped_large = 0usize;
    for entry in builder.build() {
        let entry = entry.map_err(|e| EgError::Internal(format!("walk error: {e}")))?;
        if !entry.file_type().is_some_and(|t| t.is_file()) {
            continue;
        }
        let path = entry.path();
        let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("");
        if !exts.contains(&ext) {
            continue;
        }
        let rel = path
            .strip_prefix(root)
            .unwrap_or(path)
            .to_string_lossy()
            .replace('\\', "/");
        // An unstat-able entry (deleted mid-walk, permission race) cannot be
        // read later either; drop it instead of carrying size=0/mtime=0 rows
        // that make the incremental fast path misclassify the file.
        let Some(metadata) = entry.metadata().ok().filter(|m| m.is_file()) else {
            continue;
        };
        let size = metadata.len();
        if size > MAX_FILE_SIZE {
            skipped_large += 1;
            continue;
        }
        let mtime = crate::db::metadata_mtime(&metadata).unwrap_or(0);
        let crate_name = crate_name_for_rs_cached(path, &mut HashMap::new());
        files.push(WalkedFile {
            abs: path.to_path_buf(),
            rel,
            size,
            mtime,
            crate_name,
        });
    }
    Ok(finish_walk(files, skipped_large))
}
