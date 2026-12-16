use super::*;
use std::collections::HashMap;

/// Return all directive rows ordered newest-updated first, then by key.
pub fn memory_directive_rows(conn: &Connection) -> Result<Vec<MemRow>> {
    let cols = MEM_ROW_SQL;
    let mut stmt = conn
        .prepare(&format!(
            "SELECT {cols} FROM memories WHERE kind = 'directive' ORDER BY updated_at DESC, key ASC"
        ))
        .map_err(map_memory_err)?;
    let rows = stmt.query_map([], mem_row).map_err(map_memory_err)?;
    rows.collect::<std::result::Result<Vec<_>, _>>()
        .map_err(map_memory_err)
}

fn push_in_list(values: &mut Vec<rusqlite::types::Value>, items: &[String]) -> String {
    let mut ph = Vec::with_capacity(items.len());
    for item in items {
        values.push(item.clone().into());
        ph.push(format!("?{}", values.len()));
    }
    ph.join(",")
}

/// Return anchored gotcha/decision notes matching `files` or `symbols`,
/// ordered by `(symbol_hit DESC, updated_at DESC, key ASC)`, fetching up to `limit * 3`.
pub fn memory_anchored_for_targets(
    conn: &Connection,
    files: &[String],
    symbols: &[String],
    whole_file_syms: &[String],
    limit: usize,
) -> Result<Vec<(MemRow, Vec<MemoryRefRecord>, bool)>> {
    query_anchored_by_kinds(
        conn,
        files,
        symbols,
        whole_file_syms,
        &["gotcha", "decision"],
        limit,
    )
}

/// Return anchored `decision` / `directive` notes matching `files` or `symbols`.
pub fn memory_decisions_for_targets(
    conn: &Connection,
    files: &[String],
    symbols: &[String],
    limit: usize,
) -> Result<Vec<(MemRow, Vec<MemoryRefRecord>, bool)>> {
    query_anchored_by_kinds(conn, files, symbols, &[], &["decision", "directive"], limit)
}

fn query_anchored_by_kinds(
    conn: &Connection,
    files: &[String],
    symbols: &[String],
    whole_file_syms: &[String],
    kinds: &[&str],
    limit: usize,
) -> Result<Vec<(MemRow, Vec<MemoryRefRecord>, bool)>> {
    if limit == 0 || kinds.is_empty() || (files.is_empty() && symbols.is_empty()) {
        return Ok(Vec::new());
    }
    let mut values: Vec<rusqlite::types::Value> = Vec::new();
    let kind_strs: Vec<String> = kinds.iter().map(|k| (*k).to_string()).collect();
    let kind_in = push_in_list(&mut values, &kind_strs);
    let (where_targets, sym_case) = if !symbols.is_empty() {
        let sym_in = push_in_list(&mut values, symbols);
        if files.is_empty() {
            (
                format!("r.symbol_name IN ({sym_in})"),
                format!("MAX(CASE WHEN r.symbol_name IN ({sym_in}) THEN 1 ELSE 0 END)"),
            )
        } else {
            let file_in = push_in_list(&mut values, files);
            let sym_pred =
                format!("(r.symbol_name IN ({sym_in}) AND (r.file_path = '' OR r.file_path IN ({file_in})))");
            let file_pred = format!("(r.file_path IN ({file_in}) AND r.symbol_name = '')");
            (
                format!("{sym_pred} OR {file_pred}"),
                format!("MAX(CASE WHEN {sym_pred} THEN 1 ELSE 0 END)"),
            )
        }
    } else {
        let file_in = push_in_list(&mut values, files);
        if whole_file_syms.is_empty() {
            (
                format!("r.file_path IN ({file_in})"),
                "MAX(CASE WHEN r.symbol_name != '' THEN 1 ELSE 0 END)".to_string(),
            )
        } else {
            let wf_in = push_in_list(&mut values, whole_file_syms);
            (
                format!("r.file_path IN ({file_in}) OR (r.file_path = '' AND r.symbol_name IN ({wf_in}))"),
                "MAX(CASE WHEN r.symbol_name != '' THEN 1 ELSE 0 END)".to_string(),
            )
        }
    };
    let fetch_cap = (limit.saturating_mul(3)).max(1) as i64;
    values.push(fetch_cap.into());
    let limit_idx = values.len();

    let cols = MEM_ROW_SQL
        .split(", ")
        .map(|c| format!("m.{c}"))
        .collect::<Vec<_>>()
        .join(", ");
    let sql = format!(
        "SELECT {cols}, {sym_case} AS symbol_hit
         FROM memories m
         JOIN memory_refs r ON m.id = r.memory_id
         WHERE m.kind IN ({kind_in})
           AND m.key NOT LIKE 'reuse-allow/%'
           AND ({where_targets})
         GROUP BY m.id
         ORDER BY symbol_hit DESC, m.updated_at DESC, m.key ASC
         LIMIT ?{limit_idx}"
    );
    let mut stmt = conn.prepare(&sql).map_err(map_memory_err)?;
    let rows = stmt
        .query_map(rusqlite::params_from_iter(values.iter()), |r| {
            let row = mem_row(r)?;
            let sym_hit: i64 = r.get(12)?;
            Ok((row, sym_hit != 0))
        })
        .map_err(map_memory_err)?;

    let mut picked: Vec<(MemRow, bool)> = Vec::new();
    for item in rows {
        picked.push(item.map_err(map_memory_err)?);
    }
    if picked.is_empty() {
        return Ok(Vec::new());
    }
    let ids: Vec<i64> = picked.iter().map(|(r, _)| r.id).collect();
    let mut refs_map: HashMap<i64, Vec<MemoryRefRecord>> = memory_refs_for_ids(conn, &ids)?;
    let out = picked
        .into_iter()
        .map(|(row, sym_hit)| {
            let recs = refs_map.remove(&row.id).unwrap_or_default();
            (row, recs, sym_hit)
        })
        .collect();
    Ok(out)
}
