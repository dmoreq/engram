//! Corpus loading and target selection: symbol rows, callee folding (resolved
//! and unresolved), and the deterministic target filter.

use super::guards::{cross_language, language_family_for, LangFamily};
use super::tokens::tokenize_name_sig;
use super::*;
use std::collections::HashMap;

use crate::extract::EdgeSiteKind;

pub(super) struct SymbolData {
    pub(super) id: i64,
    pub(super) name: String,
    pub(super) qualname: String,
    pub(super) file_id: i64,
    pub(super) file_path: String,
    pub(super) lang_family: LangFamily,
    pub(super) line_start: i64,
    pub(super) line_end: i64,
    pub(super) resolved_callees: HashSet<String>,
    pub(super) all_callees: HashSet<String>,
    /// Names whose call site has no resolved destination. A call resolved to a
    /// class or test symbol is not unresolved, so D1L must not suggest a
    /// same-named function as its canonical.
    pub(super) unresolved_callees: HashSet<String>,
    pub(super) callee_ids: HashSet<i64>,
    /// Precomputed `C_in(s)`: resolved project callees in the same language
    /// family whose names survived the stoplist.
    pub(super) d1_callee_ids: HashSet<i64>,
    pub(super) inbound_callers: i64,
    pub(super) pagerank_q: i64,
    pub(super) prod_callers: i64,
    pub(super) test_callers: i64,
    pub(super) ast_minhash: Vec<u8>,
    pub(super) stmt_hashes: Vec<u8>,
    pub(super) ast_nodes: u32,
    pub(super) ast_flags: u32,
    pub(super) type_tokens: HashSet<String>,
    /// Tokens from the symbol's own name, separate from its signature. Two
    /// functions that only share a parameter shape must not read as twins.
    pub(super) name_tokens: HashSet<String>,
}

pub(super) fn load_symbols(conn: &Connection) -> Result<HashMap<i64, SymbolData>> {
    // Caller counts are folded from the call edges `load_resolved_callees`
    // already reads: the previous per-row `CALLER_COUNT_SQL` subquery repeated
    // 5,000 correlated counts on large corpora.
    let mut stmt = conn.prepare(
        "SELECT s.id, s.name, s.qualname, s.file_id, f.path, s.line_start, s.line_end, s.signature,
                s.ast_minhash, s.stmt_hashes, s.ast_nodes, s.ast_flags, s.pagerank
         FROM symbols s
         JOIN files f ON f.id = s.file_id
         WHERE s.is_test = 0 AND s.kind IN ('function', 'method')",
    )?;

    let mut map = HashMap::new();
    let rows = stmt.query_map([], |r| {
        let name: String = r.get(1)?;
        let file_path: String = r.get(4)?;
        let ast_minhash: Vec<u8> = r.get(8)?;
        let stmt_hashes: Vec<u8> = r.get(9)?;
        let ast_nodes: u32 = r.get::<_, i64>(10)?.max(0) as u32;
        let ast_flags: u32 = r.get::<_, i64>(11)?.max(0) as u32;
        let pagerank: f64 = r.get(12)?;
        let lang_family = language_family_for(&file_path, ast_flags);
        let signature: String = r.get(7)?;
        let (type_tokens, name_tokens) = tokenize_name_sig(&name, &signature);
        Ok(SymbolData {
            id: r.get(0)?,
            name,
            qualname: r.get(2)?,
            file_id: r.get(3)?,
            file_path,
            lang_family,
            line_start: r.get(5)?,
            line_end: r.get(6)?,
            resolved_callees: HashSet::new(),
            all_callees: HashSet::new(),
            unresolved_callees: HashSet::new(),
            callee_ids: HashSet::new(),
            d1_callee_ids: HashSet::new(),
            inbound_callers: 0,
            pagerank_q: (pagerank * 1000.0).round() as i64,
            prod_callers: 0,
            test_callers: 0,
            ast_minhash,
            stmt_hashes,
            ast_nodes,
            ast_flags,
            type_tokens,
            name_tokens,
        })
    })?;

    for row in rows {
        let sym = row?;
        map.insert(sym.id, sym);
    }
    Ok(map)
}

pub(super) fn load_callees(
    conn: &Connection,
    symbols: &mut HashMap<i64, SymbolData>,
) -> Result<HashMap<i64, i64>> {
    let df_all = load_resolved_callees(conn, symbols)?;
    map_unresolved_callees(conn, symbols)?;
    Ok(df_all)
}

/// Precompute `d1_callee_ids` once per symbol after stoplist filtering.
pub(super) fn precompute_d1_callee_ids(symbols: &mut HashMap<i64, SymbolData>) {
    let computed: Vec<(i64, HashSet<i64>)> = symbols
        .values()
        .map(|sym| {
            let ids = sym
                .callee_ids
                .iter()
                .copied()
                .filter(|id| {
                    symbols
                        .get(id)
                        .is_some_and(|callee| !cross_language(sym, callee))
                })
                .collect();
            (sym.id, ids)
        })
        .collect();
    for (id, ids) in computed {
        if let Some(sym) = symbols.get_mut(&id) {
            sym.d1_callee_ids = ids;
        }
    }
}

fn callee_name(dst_name: &str) -> String {
    if is_raw_client(dst_name) {
        dst_name.to_string()
    } else {
        dst_name.rsplit('.').next().unwrap_or(dst_name).to_string()
    }
}

/// Fold the resolved `calls` edges into each source symbol's callee sets and
/// return `df_all_excl(c)` (distinct callers per resolved destination).
fn load_resolved_callees(
    conn: &Connection,
    symbols: &mut HashMap<i64, SymbolData>,
) -> Result<HashMap<i64, i64>> {
    let mut edge_stmt = conn.prepare(
        "SELECT e.src_id, e.dst_id, e.dst_name, COALESCE(src.is_test, 0)
         FROM edges e
         LEFT JOIN symbols src ON src.id = e.src_id
         WHERE e.kind = 'calls'",
    )?;
    let rows = edge_stmt.query_map([], |r| {
        Ok((
            r.get::<_, i64>(0)?,
            r.get::<_, Option<i64>>(1)?,
            r.get::<_, String>(2)?,
            r.get::<_, i64>(3)?,
        ))
    })?;

    let mut prod_caller_sets: HashMap<i64, HashSet<i64>> = HashMap::new();
    let mut test_caller_sets: HashMap<i64, HashSet<i64>> = HashMap::new();
    let mut all_caller_sets: HashMap<i64, HashSet<i64>> = HashMap::new();
    for row in rows {
        let (src_id, dst_id, dst_name, src_is_test) = row?;
        if let Some(did) = dst_id {
            all_caller_sets.entry(did).or_default().insert(src_id);
            if did != src_id {
                if src_is_test == 0 {
                    prod_caller_sets.entry(did).or_default().insert(src_id);
                } else {
                    test_caller_sets.entry(did).or_default().insert(src_id);
                }
            }
        }
        let resolved = dst_id.filter(|id| symbols.contains_key(id));
        if let Some(sym) = symbols.get_mut(&src_id) {
            let callee = callee_name(&dst_name);
            sym.all_callees.insert(callee.clone());
            match resolved {
                Some(did) => {
                    sym.callee_ids.insert(did);
                    sym.resolved_callees.insert(callee);
                }
                // A resolved destination outside the production corpus (class,
                // test, or other symbol kind) is still a real call site.
                None if dst_id.is_none() => {
                    sym.unresolved_callees.insert(callee);
                }
                None => {}
            }
        }
    }
    for (did, callers) in prod_caller_sets {
        if let Some(dst) = symbols.get_mut(&did) {
            let count = callers.len() as i64;
            dst.prod_callers = count;
            dst.inbound_callers = count;
        }
    }
    for (did, callers) in test_caller_sets {
        if let Some(dst) = symbols.get_mut(&did) {
            dst.test_callers = callers.len() as i64;
        }
    }
    Ok(all_caller_sets
        .into_iter()
        .map(|(k, v)| (k, v.len() as i64))
        .collect())
}

/// Attribute each unresolved call row to the innermost callable enclosing its
/// site line, so its bare name still counts as a callee of that symbol.
fn map_unresolved_callees(conn: &Connection, symbols: &mut HashMap<i64, SymbolData>) -> Result<()> {
    let mut unres_stmt = conn.prepare(&format!(
        "SELECT u.file_id, u.site_line, u.dst_name FROM unresolved_calls u WHERE u.kind = '{}'",
        EdgeSiteKind::Call.as_str()
    ))?;
    let mut unres_rows = unres_stmt.query_map([], |r| {
        Ok((
            r.get::<_, i64>(0)?,
            r.get::<_, i64>(1)?,
            r.get::<_, String>(2)?,
        ))
    })?;

    // Peek one row before building the span index: a corpus with no unresolved
    // calls (the common case in a fully resolved repo) must not pay the
    // per-file span sort. Streaming keeps the previous bounded memory profile.
    let Some(first) = unres_rows.next() else {
        return Ok(());
    };
    let spans = span_index(symbols);
    for r in std::iter::once(first).chain(unres_rows) {
        let (file_id, site_line, dst_name) = r?;
        let callee = callee_name(&dst_name);
        // Map unresolved call to the innermost callable enclosing site_line
        // (smallest span): candidates end where line_start passes the site.
        let Some(candidates) = spans.get(&file_id) else {
            continue;
        };
        let prefix = candidates.partition_point(|&(start, _, _)| start <= site_line);
        let innermost = candidates[..prefix]
            .iter()
            .filter(|&&(_, end, _)| end >= site_line)
            .min_by_key(|&&(start, end, _)| end - start)
            .map(|&(_, _, id)| id);

        if let Some(sym) = innermost.and_then(|id| symbols.get_mut(&id)) {
            sym.all_callees.insert(callee.clone());
            sym.unresolved_callees.insert(callee);
        }
    }
    Ok(())
}

/// Per-file span index `(line_start, line_end, symbol id)` sorted by
/// line_start, so the innermost-enclosing-span search touches one file's
/// line_start prefix instead of scanning the whole symbol map per unresolved
/// row.
fn span_index(symbols: &HashMap<i64, SymbolData>) -> HashMap<i64, Vec<(i64, i64, i64)>> {
    let mut spans: HashMap<i64, Vec<(i64, i64, i64)>> = HashMap::new();
    for sym in symbols.values() {
        spans
            .entry(sym.file_id)
            .or_default()
            .push((sym.line_start, sym.line_end, sym.id));
    }
    for file_spans in spans.values_mut() {
        file_spans.sort_unstable();
    }
    spans
}

pub(super) fn select_targets<'a>(
    symbols: &'a HashMap<i64, SymbolData>,
    path_filter: Option<&[String]>,
    target_names: Option<&HashSet<String>>,
) -> Vec<&'a SymbolData> {
    symbols
        .values()
        .filter(|s| {
            if let Some(names) = target_names {
                if !names.contains(&s.qualname) && !names.contains(&s.name) {
                    return false;
                }
            }
            if let Some(paths) = path_filter {
                if !super::target::path_matches(&s.file_path, paths) {
                    return false;
                }
            }
            true
        })
        .collect()
}
