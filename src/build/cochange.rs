//! Build-time git co-change mining (`co_changes` table) and `HEAD` carry-forward.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::Path;

const COMMIT_MARKER: &str = "---COMMIT---";
const MAX_COMMIT_FILES: usize = 20;
const MIN_CO_COUNT: i64 = 3;
const MIN_PROB: f64 = 0.35;

/// One directed co-change pair `(src_path -> dst_path)` above the support and
/// confidence thresholds.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct CoChangeRow {
    pub src_path: String,
    pub dst_path: String,
    pub co_count: i64,
    pub src_commits: i64,
    pub prob: f64,
}

/// Decide whether to reuse `co_changes` from the previous index (when
/// `meta.co_change_head == source_rev`) or mine `git log` fresh.
/// Runs before any SQLite write transaction opens.
pub(super) fn plan_co_changes(
    root: &Path,
    old: Option<&rusqlite::Connection>,
    force: bool,
    source_rev: &str,
    indexed_files: &HashSet<&str>,
) -> Vec<CoChangeRow> {
    if !force {
        if let Some(old_conn) = old {
            let old_head = crate::db::meta_get(old_conn, crate::db::meta_keys::CO_CHANGE_HEAD);
            if old_head.as_deref() == Some(source_rev) {
                if let Ok(rows) = load_old_co_changes(old_conn) {
                    return rows;
                }
            }
        }
    }
    mine_co_changes(root, indexed_files)
}

fn load_old_co_changes(conn: &rusqlite::Connection) -> crate::error::Result<Vec<CoChangeRow>> {
    let mut stmt = conn.prepare(
        "SELECT src_path, dst_path, co_count, src_commits, prob FROM co_changes ORDER BY src_path, dst_path",
    )?;
    let rows = stmt
        .query_map([], |r| {
            Ok(CoChangeRow {
                src_path: r.get(0)?,
                dst_path: r.get(1)?,
                co_count: r.get(2)?,
                src_commits: r.get(3)?,
                prob: r.get(4)?,
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(rows)
}

/// Run read-only `git log -n 200` and aggregate co-change pairs over indexed
/// files. Non-git directories or empty repos succeed cleanly with 0 rows.
fn mine_co_changes(root: &Path, indexed_files: &HashSet<&str>) -> Vec<CoChangeRow> {
    let Some(out) = crate::db::git_cmd(
        root,
        &[
            "log",
            "-n",
            "200",
            "--name-only",
            "--pretty=format:---COMMIT---",
        ],
    ) else {
        return Vec::new();
    };
    let text = String::from_utf8_lossy(&out.stdout);
    parse_git_log(&text, indexed_files)
}

fn record_commit_files<'a>(
    commit_files: &[&'a str],
    indexed_files: &HashSet<&str>,
    src_commits: &mut HashMap<&'a str, i64>,
    pair_counts: &mut HashMap<(&'a str, &'a str), i64>,
) {
    if commit_files.len() > MAX_COMMIT_FILES {
        return;
    }
    let present: Vec<&str> = commit_files
        .iter()
        .copied()
        .filter(|p| indexed_files.contains(p))
        .collect();
    for &src in &present {
        *src_commits.entry(src).or_insert(0) += 1;
        for &dst in &present {
            if src != dst {
                *pair_counts.entry((src, dst)).or_insert(0) += 1;
            }
        }
    }
}

fn parse_git_log(log_text: &str, indexed_files: &HashSet<&str>) -> Vec<CoChangeRow> {
    let mut src_commits: HashMap<&str, i64> = HashMap::new();
    let mut pair_counts: HashMap<(&str, &str), i64> = HashMap::new();

    for block in log_text.split(COMMIT_MARKER) {
        let unique: BTreeSet<&str> = block
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty())
            .collect();
        if unique.is_empty() {
            continue;
        }
        let files: Vec<&str> = unique.into_iter().collect();
        record_commit_files(&files, indexed_files, &mut src_commits, &mut pair_counts);
    }

    let mut rows: Vec<CoChangeRow> = pair_counts
        .into_iter()
        .filter_map(|((src, dst), co_count)| {
            if co_count < MIN_CO_COUNT {
                return None;
            }
            let sc = *src_commits.get(src)?;
            let prob = co_count as f64 / sc as f64;
            if prob < MIN_PROB {
                return None;
            }
            Some(CoChangeRow {
                src_path: src.to_string(),
                dst_path: dst.to_string(),
                co_count,
                src_commits: sc,
                prob,
            })
        })
        .collect();

    rows.sort_by(|a, b| {
        a.src_path
            .cmp(&b.src_path)
            .then(a.dst_path.cmp(&b.dst_path))
    });
    rows
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_git_log_filters_mega_commits_and_thresholds() {
        let mut log = String::new();
        // 3 commits touching a.rs and b.rs (prob 3/4 = 0.75 for a->b, 3/3 = 1.0 for b->a)
        for _ in 0..3 {
            log.push_str("---COMMIT---\na.rs\nb.rs\na.rs\nunindexed.txt\n");
        }
        // 1 solo commit touching a.rs
        log.push_str("---COMMIT---\na.rs\n");
        // 3 mega-commits touching 21 files including a.rs and c.rs -> must be skipped
        for _ in 0..3 {
            log.push_str("---COMMIT---\na.rs\nc.rs\n");
            for i in 0..19 {
                log.push_str(&format!("extra_{i}.rs\n"));
            }
        }

        let indexed: HashSet<&str> = ["a.rs", "b.rs", "c.rs"].into_iter().collect();
        let rows = parse_git_log(&log, &indexed);
        assert_eq!(rows.len(), 2, "{rows:?}");
        assert_eq!(rows[0].src_path, "a.rs");
        assert_eq!(rows[0].dst_path, "b.rs");
        assert_eq!(rows[0].co_count, 3);
        assert_eq!(rows[0].src_commits, 4);
        assert!((rows[0].prob - 0.75).abs() < 1e-9);
        assert_eq!(rows[1].src_path, "b.rs");
        assert_eq!(rows[1].dst_path, "a.rs");
        assert_eq!(rows[1].co_count, 3);
        assert_eq!(rows[1].src_commits, 3);
        assert!((rows[1].prob - 1.0).abs() < 1e-9);
    }

    #[test]
    fn plan_co_changes_reuses_old_rows_when_head_matches() {
        let dir = crate::db::test_support::temp_root("cochange-plan");
        let conn = crate::db::create_fresh(&dir).unwrap();
        crate::db::set_meta(&conn, crate::db::meta_keys::CO_CHANGE_HEAD, "abc123").unwrap();
        conn.execute(
            "INSERT INTO co_changes(src_path, dst_path, co_count, src_commits, prob) VALUES ('a.rs', 'b.rs', 3, 4, 0.75)",
            [],
        )
        .unwrap();
        let indexed: HashSet<&str> = HashSet::new();

        let reused = plan_co_changes(&dir, Some(&conn), false, "abc123", &indexed);
        assert_eq!(reused.len(), 1);
        assert_eq!(reused[0].src_path, "a.rs");
        assert!(plan_co_changes(&dir, Some(&conn), true, "abc123", &indexed).is_empty());
        assert!(plan_co_changes(&dir, Some(&conn), false, "def456", &indexed).is_empty());
        drop(conn);
        crate::db::test_support::remove_tree(&dir);
    }
}
