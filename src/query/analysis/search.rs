//! FTS5 symbol search: the exact-identity fast path, the bm25-ranked page,
//! and their deduplicated merge.

use super::*;

/// Cardinality of the exact ∪ FTS result set by symbol identity, computed
/// as `fts_total + exact_total - exact_in_fts` by probing only exact symbol
/// IDs against `symbols_fts`.
fn search_union_total(
    conn: &Connection,
    exact_name: &str,
    fts_expr: &str,
    fts_total: usize,
    exact_total: usize,
) -> Result<usize> {
    if fts_total == 0 {
        return Ok(exact_total);
    }
    let mut stmt = conn.prepare(&format!(
        "SELECT s.id FROM symbols s WHERE {EXACT_IDENTITY_PREDICATE}"
    ))?;
    let exact_ids: Vec<i64> = stmt
        .query_map([exact_name], |r| r.get::<_, i64>(0))?
        .collect::<std::result::Result<_, _>>()?;
    let mut exact_in_fts = 0usize;
    crate::db::for_each_chunk(conn, &exact_ids, |conn, placeholders, chunk| {
        let sql = format!(
            "SELECT COUNT(*) FROM symbols_fts
             WHERE symbols_fts MATCH ? AND rowid IN ({placeholders})"
        );
        let mut params = Vec::with_capacity(1 + chunk.len());
        params.push(rusqlite::types::Value::from(fts_expr.to_string()));
        params.extend(id_params(chunk));
        let n: i64 = conn.query_row(&sql, rusqlite::params_from_iter(params.iter()), |r| {
            r.get(0)
        })?;
        exact_in_fts += n as usize;
        Ok(())
    })?;
    Ok(fts_total + exact_total - exact_in_fts)
}

/// Bound the OR expression (R6f Important 7): FTS5 cost is quadratic in the
/// number of prefix terms under OR.
const SEARCH_MAX_TERMS: usize = 32;

/// Build the FTS5 prefix expression with tiered precision:
/// 1) adjacent phrase when qualified (`.`, `/`, `::`),
/// 2) `"t1"* AND "t2"* ...` for multi-token queries,
/// 3) `"t1"* OR "t2"* ...` fallback only when AND yields 0 hits.
fn search_expr(conn: &Connection, terms: &str) -> Result<(Vec<String>, String, Option<String>)> {
    let mut toks: Vec<String> = crate::extract::split_ident(terms)
        .split_whitespace()
        .map(|t| t.to_string())
        .collect();
    let mut terms_cap = None;
    if toks.len() > SEARCH_MAX_TERMS {
        toks.truncate(SEARCH_MAX_TERMS);
        terms_cap = Some(format!("[eg] search terms capped at {SEARCH_MAX_TERMS}"));
    }
    if toks.is_empty() {
        return Err(EgError::Usage("empty search terms".to_string()));
    }
    let quoted: Vec<String> = toks
        .iter()
        .map(|tok| format!("\"{}\"*", tok.replace('"', "")))
        .collect();
    let fts_has_hits = |expr: &str| -> Result<bool> {
        let mut stmt =
            conn.prepare_cached("SELECT 1 FROM symbols_fts WHERE symbols_fts MATCH ?1 LIMIT 1")?;
        Ok(stmt.exists([expr])?)
    };
    if terms.contains('.') || terms.contains('/') || terms.contains("::") {
        let phrase = format!("\"{}\"", toks.join(" ").replace('"', ""));
        if fts_has_hits(&phrase)? {
            return Ok((toks, phrase, terms_cap));
        }
    }
    if toks.len() > 1 {
        let and_expr = quoted.join(" AND ");
        if fts_has_hits(&and_expr)? {
            return Ok((toks, and_expr, terms_cap));
        }
    }
    let expr = quoted.join(" OR ");
    Ok((toks, expr, terms_cap))
}

/// Columns of a search page row, in `search_pointer` order: file, line,
/// line_end, kind, qualname, stored one-line signature, callers count. The
/// callers subquery is `db::CALLER_COUNT_SQL` so the "number of callers"
/// definition has one home (search ranking and reuse calibration share it).
pub(super) fn search_page_columns() -> String {
    format!(
        "s.file_path, s.line_start, s.line_end, s.kind, s.qualname, s.signature, {} AS callers",
        db::CALLER_COUNT_SQL
    )
}

/// Build an interface card pointer from unpacked search columns.
pub(super) fn search_pointer(
    file: &str,
    line: i64,
    line_end: i64,
    kind: &str,
    qualname: &str,
    signature: &str,
    callers: i64,
) -> Pointer {
    let lines = (line_end - line + 1).max(1);
    let detail = if signature.is_empty() {
        format!("{kind} {qualname} [{lines}L] [callers={callers}]")
    } else {
        format!("{kind} {qualname} {signature} [{lines}L] [callers={callers}]")
    };
    Pointer {
        file: file.to_string(),
        line,
        tag: "",
        detail,
        section: "",
    }
}

fn row_to_search_pointer(r: &rusqlite::Row<'_>) -> rusqlite::Result<Pointer> {
    let file: String = r.get(0)?;
    let line: i64 = r.get(1)?;
    let line_end: i64 = r.get(2)?;
    let kind: String = r.get(3)?;
    let qualname: String = r.get(4)?;
    let signature: String = r.get(5)?;
    let callers: i64 = r.get(6)?;
    Ok(search_pointer(
        &file, line, line_end, &kind, &qualname, &signature, callers,
    ))
}

pub(super) struct FtsCandidate {
    #[cfg(feature = "judge")]
    pub(super) symbol_id: i64,
    pub(super) pointer: Pointer,
    pub(super) lex_score: f64,
    pub(super) qualname: String,
    pub(super) file_path: String,
    pub(super) line_start: i64,
    #[cfg(feature = "judge")]
    pub(super) callers: i64,
    #[cfg(feature = "judge")]
    pub(super) pagerank: f64,
}

/// FTS candidate page and total.
fn search_fts_candidates(
    conn: &Connection,
    expr: &str,
    limit: usize,
) -> Result<(Vec<FtsCandidate>, usize)> {
    let total: usize = conn.query_row(
        "SELECT COUNT(*) FROM symbols_fts WHERE symbols_fts MATCH ?1",
        [expr],
        |r| r.get::<_, i64>(0),
    )? as usize;
    if total == 0 || limit == 0 {
        return Ok((Vec::new(), total));
    }
    let fetch_limit = (limit * 2).clamp(50, crate::query::MAX_LIMIT);
    let mut stmt = conn.prepare(
        "SELECT s.file_path, s.line_start, s.line_end, s.kind, s.qualname, s.signature, sub.bm25_score, s.pagerank, s.id
         FROM (
             SELECT ft.rowid AS id, bm25(symbols_fts) AS bm25_score
             FROM symbols_fts ft
             JOIN symbols s ON s.id = ft.rowid
             WHERE symbols_fts MATCH ?1
             ORDER BY bm25(symbols_fts), s.qualname, s.file_path, s.line_start LIMIT ?2
         ) sub
         JOIN symbols s ON s.id = sub.id",
    )?;
    struct RawFtsRow {
        id: i64,
        file_path: String,
        line_start: i64,
        line_end: i64,
        kind: String,
        qualname: String,
        signature: String,
        bm25_score: f64,
        pagerank: f64,
    }
    let raw_rows: Vec<RawFtsRow> = stmt
        .query_map(rusqlite::params![expr, fetch_limit as i64], |r| {
            Ok(RawFtsRow {
                file_path: r.get(0)?,
                line_start: r.get(1)?,
                line_end: r.get(2)?,
                kind: r.get(3)?,
                qualname: r.get(4)?,
                signature: r.get(5)?,
                bm25_score: r.get(6)?,
                pagerank: r.get(7)?,
                id: r.get(8)?,
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;

    let mut callers_map: std::collections::HashMap<i64, i64> =
        std::collections::HashMap::with_capacity(raw_rows.len());
    if !raw_rows.is_empty() {
        let ids: Vec<i64> = raw_rows.iter().map(|r| r.id).collect();
        crate::db::for_each_chunk(conn, &ids, |conn, placeholders, chunk| {
            let sql = format!(
                "SELECT e.dst_id, COUNT(DISTINCT e.src_id)
                 FROM edges e
                 JOIN symbols src ON src.id = e.src_id
                 JOIN symbols dst ON dst.id = e.dst_id
                 WHERE e.kind = 'calls'
                   AND e.dst_id IN ({placeholders})
                   AND e.src_id != e.dst_id
                   AND src.is_test = dst.is_test
                 GROUP BY e.dst_id"
            );
            let mut cstmt = conn.prepare(&sql)?;
            let crows = cstmt
                .query_map(rusqlite::params_from_iter(id_params(chunk).iter()), |r| {
                    Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?))
                })?;
            for cr in crows {
                let (dst_id, cnt) = cr?;
                callers_map.insert(dst_id, cnt);
            }
            Ok(())
        })?;
    }

    let candidates = raw_rows
        .into_iter()
        .map(|r| {
            let callers = callers_map.get(&r.id).copied().unwrap_or(0);
            let pointer = search_pointer(
                &r.file_path,
                r.line_start,
                r.line_end,
                &r.kind,
                &r.qualname,
                &r.signature,
                callers,
            );
            let lex_score = r.bm25_score
                - 0.25 * (1.0 + callers as f64).ln()
                - 0.15 * (1.0 + r.pagerank.max(0.0)).ln();
            FtsCandidate {
                #[cfg(feature = "judge")]
                symbol_id: r.id,
                pointer,
                lex_score,
                qualname: r.qualname,
                file_path: r.file_path,
                line_start: r.line_start,
                #[cfg(feature = "judge")]
                callers,
                #[cfg(feature = "judge")]
                pagerank: r.pagerank,
            }
        })
        .collect();
    Ok((candidates, total))
}

pub(super) fn sort_fts_refs(candidates: &mut [&FtsCandidate]) {
    candidates.sort_by(|a, b| {
        a.lex_score
            .partial_cmp(&b.lex_score)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| a.qualname.cmp(&b.qualname))
            .then_with(|| a.file_path.cmp(&b.file_path))
            .then_with(|| a.line_start.cmp(&b.line_start))
    });
}

fn rank_fts_only(candidates: Vec<FtsCandidate>, limit: usize) -> Vec<Pointer> {
    let mut refs: Vec<&FtsCandidate> = candidates.iter().collect();
    sort_fts_refs(&mut refs);
    refs.into_iter()
        .take(limit)
        .map(|c| c.pointer.clone())
        .collect()
}

/// Exact-identity page and total, empty when the exact set has no rows.
fn search_exact_page(
    conn: &Connection,
    exact_name: &str,
    limit: usize,
) -> Result<(Vec<Pointer>, usize)> {
    let exact_total: usize = conn.query_row(
        &format!(
            "SELECT COUNT(*) FROM symbols s
             WHERE {EXACT_IDENTITY_PREDICATE}"
        ),
        [exact_name],
        |r| r.get::<_, i64>(0),
    )? as usize;
    if exact_total == 0 || limit == 0 {
        return Ok((Vec::new(), exact_total));
    }
    let mut stmt = conn.prepare(&format!(
        "SELECT {}
         FROM symbols s
         WHERE {EXACT_IDENTITY_PREDICATE}
         ORDER BY callers DESC, s.file_path, s.line_start, s.qualname LIMIT ?2",
        search_page_columns(),
    ))?;
    let ptrs = stmt
        .query_map(
            rusqlite::params![exact_name, limit as i64],
            row_to_search_pointer,
        )?
        .collect::<std::result::Result<_, _>>()?;
    Ok((ptrs, exact_total))
}

/// Exact identities first, then the deduplicated FTS page.
fn merge_search_pointers(exact: Vec<Pointer>, fts: Vec<Pointer>) -> Vec<Pointer> {
    let mut seen: std::collections::HashSet<(String, i64, String)> =
        std::collections::HashSet::new();
    let mut merged = Vec::with_capacity(exact.len() + fts.len());
    for p in exact {
        seen.insert((p.file.clone(), p.line, p.detail.clone()));
        merged.push(p);
    }
    for p in fts {
        if seen.insert((p.file.clone(), p.line, p.detail.clone())) {
            merged.push(p);
        }
    }
    merged
}

/// Symbol-level search (Amendment 12b): FTS5 `bm25()` over split identifier
/// tokens. Hits are symbol identities — the tier field position stays empty
/// (only call-edge pointers carry ` [ambiguous]`). Reuses `collect_output`
/// for cap and post-cap staleness.
pub fn search(
    ctx: &QueryCtx<'_>,
    terms: &str,
    limit: usize,
    max_bytes: Option<usize>,
) -> Result<LineQuery> {
    search_with_opts(ctx, terms, limit, max_bytes, false)
}

pub fn search_with_opts(
    ctx: &QueryCtx<'_>,
    terms: &str,
    limit: usize,
    max_bytes: Option<usize>,
    semantic: bool,
) -> Result<LineQuery> {
    let mut none_session = None;
    search_with_session(ctx, terms, limit, max_bytes, semantic, &mut none_session)
}

pub fn search_with_session(
    ctx: &QueryCtx<'_>,
    terms: &str,
    limit: usize,
    max_bytes: Option<usize>,
    semantic: bool,
    judge: &mut Option<crate::query::reuse::judge::JudgeSession>,
) -> Result<LineQuery> {
    let QueryCtx { conn, .. } = *ctx;
    let limit = clamp_limit(limit)?;
    let (_, expr, terms_cap) = search_expr(conn, terms)?;
    let (fts_candidates, fts_total) = search_fts_candidates(conn, &expr, limit)?;
    let exact_name = terms.trim();
    let (exact_ptrs, exact_total) = if exact_name.is_empty() {
        (Vec::new(), 0)
    } else {
        search_exact_page(conn, exact_name, limit)?
    };
    let use_hybrid = semantic || (exact_total == 0 && fts_total == 0);
    let fts_ptrs = if use_hybrid {
        super::search_semantic::hybrid_rrf_pointers(conn, terms, &fts_candidates, limit, judge)?
    } else {
        rank_fts_only(fts_candidates, limit)
    };
    let (pointers, total) = if exact_total > 0 {
        let union = search_union_total(conn, exact_name, &expr, fts_total, exact_total)?;
        let merged = merge_search_pointers(exact_ptrs, fts_ptrs);
        let count = union.max(merged.len());
        (merged, count)
    } else if use_hybrid {
        let count = fts_total.max(fts_ptrs.len());
        (fts_ptrs, count)
    } else {
        (fts_ptrs, fts_total)
    };
    if total == 0 {
        return Err(EgError::NoResults(format!(
            "0 symbols matched '{terms}' — try fewer or broader terms"
        )));
    }
    let out = collect_output(
        ctx,
        pointers.into_iter().map(Ok::<_, rusqlite::Error>),
        limit,
        total,
    )?;
    let src_files: Vec<String> = out.pointers.iter().map(|p| p.file.clone()).collect();
    crate::journal::set_src_bytes(sum_src_bytes(ctx.conn, &src_files));
    if let Some(budget) = clamp_max_bytes(max_bytes) {
        let headers: Vec<String> = out
            .header
            .iter()
            .flat_map(|h| h.lines().map(str::to_string))
            .collect();
        let ptr_lines: Vec<String> = out.pointers.iter().map(Pointer::render).collect();
        let (lines, kept, capped) = cap_lines_by_bytes(&headers, &ptr_lines, budget, |k, _| {
            format!("[budget capped: {k} of {} results]", out.total)
        });
        if capped {
            crate::journal::record_result(
                crate::journal::OutcomeCounts::of(kept, out.total),
                out.stale,
                0,
            );
            let stderr = terms_cap.map(|n| format!("{n}\n")).unwrap_or_default();
            let mut lq = LineQuery::new(lines, stderr, kept);
            lq.truncated = true;
            return Ok(lq);
        }
    }
    let mut result = search_lines(out)?;
    if let Some(notice) = terms_cap {
        result.stderr = format!("{notice}\n{}", result.stderr);
    }
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fts_batch_callers_match_exact_caller_count_on_self_and_test_calls() {
        let root = crate::db::test_support::temp_root("search-caller-parity");
        crate::db::test_support::write_file(
            root.join("app.py"),
            b"def target_fn():\n    return target_fn()\n\ndef prod_caller():\n    return target_fn()\n",
        )
        .unwrap();
        crate::db::test_support::write_file(
            root.join("test_app.py"),
            b"from app import target_fn\n\ndef test_target():\n    return target_fn()\n",
        )
        .unwrap();
        crate::build::run_build(Some(&root), false, 0.05).unwrap();
        let conn = crate::db::open_for_query(&root).unwrap();
        let ctx = QueryCtx {
            conn: &conn,
            root: &root,
        };
        let out = search(&ctx, "target_fn", 10, None).unwrap();
        let matches: Vec<&String> = out
            .lines
            .iter()
            .filter(|l| l.contains("app.target_fn"))
            .collect();
        assert_eq!(
            matches.len(),
            1,
            "exact and FTS must dedup: {:?}",
            out.lines
        );
        assert!(
            matches[0].contains("[callers=1]"),
            "self-call and test caller must be excluded: {}",
            matches[0]
        );
    }
}
