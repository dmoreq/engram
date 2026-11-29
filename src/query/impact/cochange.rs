//! Git co-change query helper for `eg impact --co-change`.

use super::*;
use std::collections::{HashMap, HashSet};

pub(crate) const CO_CHANGE_LIMIT: usize = 10;

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct CoChangeHit {
    pub dst_path: String,
    pub co_count: i64,
    pub prob: f64,
}

/// Query `co_changes` for `src_paths`, excluding any file already in
/// `excluded` or `src_paths`, ordered by `prob DESC, co_count DESC, dst_path ASC`,
/// capped at `limit`.
pub(crate) fn query_co_changes(
    conn: &Connection,
    src_paths: &[String],
    excluded: &HashSet<String>,
    limit: usize,
) -> Result<Vec<CoChangeHit>> {
    if src_paths.is_empty() || limit == 0 {
        return Ok(Vec::new());
    }
    let mut best: HashMap<String, (f64, i64)> = HashMap::new();
    crate::db::for_each_chunk(conn, src_paths, |conn, placeholders, chunk| {
        let sql = format!(
            "SELECT dst_path, MAX(prob) AS max_prob, MAX(co_count) AS max_count
             FROM co_changes
             WHERE src_path IN ({placeholders})
             GROUP BY dst_path"
        );
        let mut stmt = conn.prepare(&sql)?;
        let mut rows = stmt.query(rusqlite::params_from_iter(chunk.iter()))?;
        while let Some(r) = rows.next()? {
            let dst: String = r.get(0)?;
            let prob: f64 = r.get(1)?;
            let co_count: i64 = r.get(2)?;
            best.entry(dst)
                .and_modify(|e| {
                    if prob > e.0 || (prob == e.0 && co_count > e.1) {
                        *e = (prob, co_count);
                    }
                })
                .or_insert((prob, co_count));
        }
        Ok(())
    })?;

    let mut out: Vec<CoChangeHit> = best
        .into_iter()
        .filter(|(dst, _)| !excluded.contains(dst) && !src_paths.contains(dst))
        .map(|(dst_path, (prob, co_count))| CoChangeHit {
            dst_path,
            co_count,
            prob,
        })
        .collect();
    out.sort_by(|a, b| {
        b.prob
            .total_cmp(&a.prob)
            .then(b.co_count.cmp(&a.co_count))
            .then(a.dst_path.cmp(&b.dst_path))
    });
    out.truncate(limit);
    Ok(out)
}

pub(crate) fn format_co_change_section(hits: &[CoChangeHit], lines: &mut Vec<String>) {
    if hits.is_empty() {
        return;
    }
    lines.push("co-changed (git history):".to_string());
    for hit in hits {
        lines.push(format!(
            "  {} (P={:.2}, n={})",
            sanitize(&hit.dst_path),
            hit.prob,
            hit.co_count
        ));
    }
}
