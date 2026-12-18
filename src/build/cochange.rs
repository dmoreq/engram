//! Build-time git co-change mining (`co_changes` table) and `HEAD` carry-forward.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::Path;

const COMMIT_MARKER: &str = "---COMMIT---";
const COCHANGE_WINDOW_COMMITS: &str = "500";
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
) -> (Vec<CoChangeRow>, HashMap<String, i64>) {
    if !force {
        if let Some(old_conn) = old {
            let old_head = crate::db::meta_get(old_conn, crate::db::meta_keys::CO_CHANGE_HEAD);
            if old_head.as_deref() == Some(source_rev) {
                if let (Ok(rows), Ok(churn)) =
                    (load_old_co_changes(old_conn), load_old_file_churn(old_conn))
                {
                    return (rows, churn);
                }
            }
        }
    }
    mine_co_changes(root, indexed_files)
}

fn load_old_file_churn(conn: &rusqlite::Connection) -> crate::error::Result<HashMap<String, i64>> {
    let mut stmt = conn.prepare("SELECT path, churn FROM files WHERE churn > 0")?;
    let rows = stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)))?;
    let mut map = HashMap::new();
    for row in rows {
        let (path, churn) = row?;
        map.insert(path, churn);
    }
    Ok(map)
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

/// Run read-only `git log -n 500` and aggregate co-change pairs plus per-file
/// churn over indexed files. Non-git directories or empty repos succeed cleanly.
fn mine_co_changes(
    root: &Path,
    indexed_files: &HashSet<&str>,
) -> (Vec<CoChangeRow>, HashMap<String, i64>) {
    let Some(out) = crate::repo::git_cmd(
        root,
        &[
            "log",
            "-n",
            COCHANGE_WINDOW_COMMITS,
            "--name-only",
            "--pretty=format:---COMMIT---",
        ],
    ) else {
        return (Vec::new(), HashMap::new());
    };
    let text = String::from_utf8_lossy(&out.stdout);
    parse_git_log(&text, indexed_files)
}

fn record_commit_files<'a>(
    commit_files: &[&'a str],
    indexed_files: &HashSet<&str>,
    file_churn: &mut HashMap<String, i64>,
    src_commits: &mut HashMap<&'a str, i64>,
    pair_counts: &mut HashMap<(&'a str, &'a str), i64>,
) {
    let present: Vec<&str> = commit_files
        .iter()
        .copied()
        .filter(|p| indexed_files.contains(p))
        .collect();
    for &p in &present {
        *file_churn.entry(p.to_string()).or_insert(0) += 1;
    }
    if commit_files.len() > MAX_COMMIT_FILES {
        return;
    }
    for &src in &present {
        *src_commits.entry(src).or_insert(0) += 1;
        for &dst in &present {
            if src != dst {
                *pair_counts.entry((src, dst)).or_insert(0) += 1;
            }
        }
    }
}

fn parse_git_log(
    log_text: &str,
    indexed_files: &HashSet<&str>,
) -> (Vec<CoChangeRow>, HashMap<String, i64>) {
    let mut file_churn: HashMap<String, i64> = HashMap::new();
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
        record_commit_files(
            &files,
            indexed_files,
            &mut file_churn,
            &mut src_commits,
            &mut pair_counts,
        );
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
    (rows, file_churn)
}
