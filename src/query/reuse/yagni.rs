//! Diff-scoped target resolution and diff-only YAGNI bloat detectors.

use std::collections::{HashMap, HashSet};
use std::path::Path;

use super::target::ResolvedScope;
use super::*;

pub(crate) struct DiffScope {
    pub(super) scope: ResolvedScope,
    pub(super) untracked_files: HashSet<String>,
    pub(super) added_lines: HashMap<String, Vec<(i64, i64)>>,
    pub(super) unindexed_sources: Vec<String>,
}

impl DiffScope {
    pub(super) fn is_newly_added(&self, file: &str, line_start: i64) -> bool {
        if self.untracked_files.contains(file) {
            return true;
        }
        self.added_lines.get(file).is_some_and(|ranges| {
            ranges
                .iter()
                .any(|&(s, e)| line_start >= s && line_start <= e)
        })
    }
}

fn collect_status_candidates(root: &Path) -> (Vec<String>, HashSet<String>) {
    filter_status_entries(crate::repo::git_status_source_entries(root))
}

fn collect_status_candidates_for_paths(
    root: &Path,
    paths: &[String],
) -> (Vec<String>, HashSet<String>) {
    filter_status_entries(crate::repo::git_status_source_entries_for_paths(
        root, paths,
    ))
}

fn filter_status_entries(
    entries: Vec<crate::repo::GitStatusEntry>,
) -> (Vec<String>, HashSet<String>) {
    let mut candidate_paths = Vec::new();
    let mut untracked_raw = HashSet::new();
    for entry in entries {
        if entry.deleted
            || entry.path.starts_with("bench/corpus/")
            || entry.path.starts_with("tests/fixtures/")
            || crate::parse::Lang::from_rel(&entry.path).is_none()
        {
            continue;
        }
        if entry.untracked {
            untracked_raw.insert(entry.path.clone());
        }
        candidate_paths.push(entry.path);
    }
    candidate_paths.sort();
    candidate_paths.dedup();
    (candidate_paths, untracked_raw)
}

pub(crate) fn resolve_diff_scope(ctx: &QueryCtx<'_>) -> Result<DiffScope> {
    if crate::query::impact::git_cache::is_verified_clean_tree(ctx.root) {
        return Ok(empty_diff_scope());
    }
    let (candidate_paths, untracked_raw) = collect_status_candidates(ctx.root);
    if candidate_paths.is_empty() {
        crate::query::impact::git_cache::mark_clean_tree_verified(ctx.root);
        return Ok(empty_diff_scope());
    }
    build_diff_scope(ctx, candidate_paths, untracked_raw)
}

fn build_diff_scope(
    ctx: &QueryCtx<'_>,
    candidate_paths: Vec<String>,
    untracked_raw: HashSet<String>,
) -> Result<DiffScope> {
    if candidate_paths.is_empty() {
        return Ok(empty_diff_scope());
    }
    let indexed_set = load_indexed_paths(ctx.conn, &candidate_paths)?;
    let mut indexed_files = Vec::new();
    let mut unindexed_sources = Vec::new();
    let mut tracked = Vec::new();
    let mut untracked = HashSet::new();
    for path in candidate_paths {
        if !indexed_set.contains(&path) {
            unindexed_sources.push(path);
            continue;
        }
        if untracked_raw.contains(&path) {
            untracked.insert(path.clone());
        } else {
            tracked.push(path.clone());
        }
        indexed_files.push(path);
    }
    let added_lines = if tracked.is_empty() {
        HashMap::new()
    } else {
        parse_git_diff_added_lines(ctx.root, &tracked)
    };
    let path_matches = indexed_files.len();
    Ok(DiffScope {
        scope: ResolvedScope {
            paths: indexed_files.clone(),
            symbols: HashSet::new(),
            files: indexed_files,
            path_matches,
        },
        untracked_files: untracked,
        added_lines,
        unindexed_sources,
    })
}

pub(crate) fn resolve_diff_scope_for_files_fast(
    root: &Path,
    files: &[String],
) -> Option<Option<DiffScope>> {
    if files.is_empty() {
        return Some(None);
    }
    let dirty = crate::query::impact::git_cache::dirty_tracked_paths_fast(root, Some(files))?;
    let mut filtered: Vec<String> = dirty
        .into_iter()
        .filter(|p| {
            !p.starts_with("bench/corpus/")
                && !p.starts_with("tests/fixtures/")
                && crate::parse::Lang::from_rel(p).is_some()
                && root.join(p).is_file()
        })
        .collect();
    if filtered.is_empty() {
        return Some(None);
    }
    let added_lines = parse_git_diff_added_lines(root, &filtered);
    filtered.retain(|p| added_lines.contains_key(p));
    if filtered.is_empty() {
        return Some(None);
    }
    let path_matches = filtered.len();
    Some(Some(DiffScope {
        scope: ResolvedScope {
            paths: filtered.clone(),
            symbols: HashSet::new(),
            files: filtered,
            path_matches,
        },
        untracked_files: HashSet::new(),
        added_lines,
        unindexed_sources: Vec::new(),
    }))
}

pub(crate) fn resolve_diff_scope_for_files(
    ctx: &QueryCtx<'_>,
    files: &[String],
) -> Result<Option<DiffScope>> {
    if let Some(fast) = resolve_diff_scope_for_files_fast(ctx.root, files) {
        return Ok(fast);
    }
    let (candidate_paths, untracked_raw) = collect_status_candidates_for_paths(ctx.root, files);
    if candidate_paths.is_empty() {
        return Ok(None);
    }
    let allowed: HashSet<&str> = files.iter().map(String::as_str).collect();
    let filtered: Vec<String> = candidate_paths
        .into_iter()
        .filter(|p| allowed.contains(p.as_str()))
        .collect();
    if filtered.is_empty() {
        return Ok(None);
    }
    let diff = build_diff_scope(ctx, filtered, untracked_raw)?;
    Ok((!diff.scope.files.is_empty()).then_some(diff))
}

fn load_indexed_paths(conn: &Connection, paths: &[String]) -> Result<HashSet<String>> {
    let mut indexed = HashSet::new();
    crate::db::for_each_chunk(conn, paths, |conn, placeholders, chunk| {
        let sql = format!("SELECT path FROM files WHERE path IN ({placeholders})");
        let mut stmt = conn.prepare(&sql)?;
        let mut rows = stmt.query(rusqlite::params_from_iter(chunk.iter()))?;
        while let Some(r) = rows.next()? {
            indexed.insert(r.get::<_, String>(0)?);
        }
        Ok(())
    })?;
    Ok(indexed)
}

fn empty_diff_scope() -> DiffScope {
    DiffScope {
        scope: ResolvedScope {
            paths: Vec::new(),
            symbols: HashSet::new(),
            files: Vec::new(),
            path_matches: 0,
        },
        untracked_files: HashSet::new(),
        added_lines: HashMap::new(),
        unindexed_sources: Vec::new(),
    }
}

pub(crate) fn parse_git_diff_added_lines(
    root: &Path,
    files: &[String],
) -> HashMap<String, Vec<(i64, i64)>> {
    let mut map: HashMap<String, Vec<(i64, i64)>> = HashMap::new();
    let has_head = crate::repo::has_head_commit(root);
    if has_head {
        if let Ok(Some(cached)) =
            crate::query::impact::git_cache::cached_git_diff_head(root, Some(files))
        {
            collect_added_ranges(&cached, &mut map);
            return map;
        }
    }
    let diff_args: &[&str] = if has_head {
        &["--literal-pathspecs", "diff", "-U0", "HEAD", "--"]
    } else {
        &["--literal-pathspecs", "diff", "-U0", "--cached", "--"]
    };
    for chunk in files.chunks(200) {
        let mut cmd = crate::repo::clean_git_command(Some(root), diff_args);
        cmd.args(chunk);
        let Ok(out) = cmd.output() else {
            continue;
        };
        if !out.status.success() {
            continue;
        }
        collect_added_ranges(&String::from_utf8_lossy(&out.stdout), &mut map);
    }
    map
}

/// Accumulate the `+start,count` hunk ranges of a `-U0` diff per `+++ b/` file.
fn collect_added_ranges(text: &str, map: &mut HashMap<String, Vec<(i64, i64)>>) {
    let mut current_file: Option<&str> = None;
    for line in text.lines() {
        if let Some(rest) = line.strip_prefix("+++ b/") {
            current_file = Some(rest);
            continue;
        }
        let (Some(file), Some(hunk)) = (current_file, line.strip_prefix("@@ ")) else {
            continue;
        };
        if let Some((start, count)) = parse_hunk_plus(hunk).filter(|&(_, count)| count > 0) {
            map.entry(file.to_string())
                .or_default()
                .push((start, start + count - 1));
        }
    }
}

fn parse_hunk_plus(hunk: &str) -> Option<(i64, i64)> {
    let plus = hunk.split_whitespace().find(|p| p.starts_with('+'))?;
    let body = plus.strip_prefix('+')?;
    match body.split_once(',') {
        Some((s, c)) => Some((s.parse().ok()?, c.parse().ok()?)),
        None => Some((body.parse().ok()?, 1)),
    }
}

fn make_yagni_candidate(detector: DetectorId, row: DiffSymbolRow, callers: i64) -> ReuseCandidate {
    let lang = guards::language_family_for(&row.file, row.flags);
    ReuseCandidate {
        detector,
        symbol: row.qualname.clone(),
        file: row.file.clone(),
        line: row.line,
        line_end: row.line_end,
        canonical: row.qualname,
        canonical_file: row.file,
        canonical_line: row.line,
        canonical_line_end: row.line_end,
        canonical_callers: callers,
        overlap_pct: None,
        shared_items: Vec::new(),
        raw_client: None,
        confidence: ReuseConfidence::Medium,
        reasons: Vec::new(),
        lang,
        judge_similarity: None,
    }
}

struct DiffSymbolRow {
    id: i64,
    kind: String,
    name: String,
    qualname: String,
    file: String,
    line: i64,
    line_end: i64,
    flags: u32,
}

fn load_diff_yagni_symbols(
    ctx: &QueryCtx<'_>,
    diff: &DiffScope,
) -> Result<(Vec<DiffSymbolRow>, Vec<DiffSymbolRow>)> {
    let mut fn_rows = Vec::new();
    let mut trait_rows = Vec::new();
    crate::db::for_each_chunk(ctx.conn, &diff.scope.files, |conn, placeholders, chunk| {
        let sql = format!(
            "SELECT s.id, s.kind, s.name, s.qualname, s.file_path, s.line_start, s.line_end, s.ast_flags
             FROM symbols s
             WHERE s.file_path IN ({placeholders}) AND s.is_test = 0
               AND s.kind IN ('function', 'trait', 'interface')
             ORDER BY s.file_path, s.line_start, s.qualname"
        );
        let mut stmt = conn.prepare(&sql)?;
        let mut rows = stmt.query(rusqlite::params_from_iter(chunk.iter()))?;
        while let Some(r) = rows.next()? {
            let row = DiffSymbolRow {
                id: r.get(0)?,
                kind: r.get(1)?,
                name: r.get(2)?,
                qualname: r.get(3)?,
                file: r.get(4)?,
                line: r.get(5)?,
                line_end: r.get(6)?,
                flags: r.get::<_, i64>(7)? as u32,
            };
            if (row.flags & crate::extract::fingerprint::AST_FLAG_ROOT_PUBLIC_EXPORT) != 0
                || (row.flags & crate::extract::fingerprint::AST_FLAG_CALLBACK_REF) != 0
                || !diff.is_newly_added(&row.file, row.line)
            {
                continue;
            }
            if !diff.scope.symbols.is_empty()
                && !diff.scope.symbols.contains(&row.qualname)
                && !diff.scope.symbols.contains(&row.name)
            {
                continue;
            }
            if row.kind == "function" && row.name != "main" {
                fn_rows.push(row);
            } else if matches!(row.kind.as_str(), "trait" | "interface") {
                trait_rows.push(row);
            }
        }
        Ok(())
    })?;
    Ok((fn_rows, trait_rows))
}

fn load_edge_counts(
    conn: &Connection,
    ids: &[i64],
    kind: &str,
    exclude_self: bool,
) -> Result<HashMap<i64, i64>> {
    let mut counts = HashMap::new();
    let self_clause = if exclude_self {
        " AND src_id != dst_id"
    } else {
        ""
    };
    crate::db::for_each_chunk(conn, ids, |conn, placeholders, chunk| {
        let sql = format!(
            "SELECT dst_id, COUNT(DISTINCT src_id)
             FROM edges
             WHERE dst_id IN ({placeholders}) AND kind = ?{self_clause}
             GROUP BY dst_id"
        );
        let mut params = Vec::with_capacity(chunk.len() + 1);
        params.extend(chunk.iter().map(|&id| rusqlite::types::Value::from(id)));
        params.push(rusqlite::types::Value::from(kind.to_string()));
        let mut stmt = conn.prepare(&sql)?;
        let mut rows = stmt.query(rusqlite::params_from_iter(params.iter()))?;
        while let Some(r) = rows.next()? {
            counts.insert(r.get::<_, i64>(0)?, r.get::<_, i64>(1)?);
        }
        Ok(())
    })?;
    Ok(counts)
}

pub(super) fn collect_yagni_diff_candidates_into(
    ctx: &QueryCtx<'_>,
    pool: &mut Vec<ReuseCandidate>,
    diff: &DiffScope,
) -> Result<()> {
    if diff.scope.files.is_empty() {
        return Ok(());
    }
    let (fn_rows, trait_rows) = load_diff_yagni_symbols(ctx, diff)?;
    if !fn_rows.is_empty() {
        let fn_ids: Vec<i64> = fn_rows.iter().map(|r| r.id).collect();
        let caller_counts = load_edge_counts(ctx.conn, &fn_ids, "calls", true)?;
        let cached = super::cache::load_cached_corpus(ctx.root, ctx.conn)?;
        for row in fn_rows {
            if caller_counts.get(&row.id).copied().unwrap_or(0) == 0
                && !cached.unresolved_call_names.contains(&row.name)
            {
                pool.push(make_yagni_candidate(DetectorId::YagniOrphan, row, 0));
            }
        }
    }
    if !trait_rows.is_empty() {
        let trait_ids: Vec<i64> = trait_rows.iter().map(|r| r.id).collect();
        let impl_counts = load_edge_counts(ctx.conn, &trait_ids, "inherits", false)?;
        for row in trait_rows {
            let impls = impl_counts.get(&row.id).copied().unwrap_or(0);
            if impls <= 1 {
                pool.push(make_yagni_candidate(
                    DetectorId::YagniSingleImpl,
                    row,
                    impls,
                ));
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::parse_git_diff_added_lines;
    use crate::db::test_support::{remove_tree, stripped_git, temp_root, write_file};

    #[test]
    fn parse_git_diff_added_lines_chunks_over_200_files() {
        let root = temp_root("yagni-diff-chunk");
        assert!(stripped_git()
            .current_dir(&root)
            .args(["init", "-q"])
            .status()
            .unwrap()
            .success());
        let mut files = Vec::with_capacity(215);
        for i in 0..215usize {
            let rel = format!("f_{i:03}.py");
            write_file(root.join(&rel), b"def f():\n    return 1\n").unwrap();
            files.push(rel);
        }
        assert!(stripped_git()
            .current_dir(&root)
            .args(["add", "."])
            .status()
            .unwrap()
            .success());
        assert!(stripped_git()
            .current_dir(&root)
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

        write_file(
            root.join("f_210.py"),
            b"def f():\n    return 1\n\ndef extra():\n    return 2\n",
        )
        .unwrap();
        let added = parse_git_diff_added_lines(&root, &files);
        assert!(added.contains_key("f_210.py"), "{added:?}");
        remove_tree(&root);
    }

    #[test]
    fn parse_git_diff_added_lines_falls_back_to_cached_on_unborn_head() {
        let root = temp_root("yagni-unborn-head");
        assert!(stripped_git()
            .current_dir(&root)
            .args(["init", "-q"])
            .status()
            .unwrap()
            .success());
        write_file(root.join("a.py"), b"def staged_fn():\n    return 1\n").unwrap();
        assert!(stripped_git()
            .current_dir(&root)
            .args(["add", "a.py"])
            .status()
            .unwrap()
            .success());
        let added = parse_git_diff_added_lines(&root, &[String::from("a.py")]);
        assert_eq!(added.get("a.py"), Some(&vec![(1, 2)]));
        remove_tree(&root);
    }
}
