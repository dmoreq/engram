use super::*;
use std::collections::HashMap;

/// Load `memory_refs` records for a slice of memory IDs.
pub fn memory_refs_for_ids(
    conn: &Connection,
    ids: &[i64],
) -> Result<HashMap<i64, Vec<MemoryRefRecord>>> {
    let mut out: HashMap<i64, Vec<MemoryRefRecord>> = HashMap::new();
    if ids.is_empty() {
        return Ok(out);
    }
    for_each_chunk(conn, ids, |c, placeholders, chunk| {
        let sql = format!(
            "SELECT memory_id, ref_raw, file_path, symbol_name, anchor_hash
             FROM memory_refs
             WHERE memory_id IN ({placeholders})
             ORDER BY memory_id ASC, ref_raw ASC"
        );
        let mut stmt = c.prepare(&sql).map_err(map_memory_err)?;
        let rows = stmt
            .query_map(rusqlite::params_from_iter(chunk.iter()), |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    MemoryRefRecord {
                        ref_raw: r.get(1)?,
                        file_path: r.get(2)?,
                        symbol_name: r.get(3)?,
                        anchor_hash: r.get(4)?,
                    },
                ))
            })
            .map_err(map_memory_err)?;
        for row in rows {
            let (id, rec) = row.map_err(map_memory_err)?;
            out.entry(id).or_default().push(rec);
        }
        Ok(())
    })?;
    Ok(out)
}

/// Candidates from code-anchored `refs`: rows whose `refs` field matches
/// any query token.
pub fn memory_ref_candidate_rows(
    conn: &Connection,
    tokens: &[String],
    kind: Option<crate::memory::MemKind>,
    cap: usize,
) -> Result<Vec<MemRow>> {
    if tokens.is_empty() || cap == 0 {
        return Ok(Vec::new());
    }
    let token_set: std::collections::HashSet<String> = tokens
        .iter()
        .map(|t| t.trim().trim_start_matches("./").to_ascii_lowercase())
        .filter(|t| !t.is_empty())
        .collect();
    if token_set.is_empty() {
        return Ok(Vec::new());
    }
    let cols = MEM_ROW_SQL;
    let kind_str = kind.map(crate::memory::MemKind::as_str).unwrap_or("");
    let sql = format!(
        "SELECT {cols} FROM memories
         WHERE refs != '' AND (?1 = '' OR kind = ?1)
         ORDER BY updated_at DESC, key ASC"
    );
    let mut stmt = conn.prepare(&sql).map_err(map_memory_err)?;
    let rows = stmt
        .query_map(rusqlite::params![kind_str], mem_row)
        .map_err(map_memory_err)?;
    let mut matched = Vec::with_capacity(cap.min(64));
    for row in rows {
        let row = row.map_err(map_memory_err)?;
        if refs_match_tokens(&row.refs, &token_set) {
            matched.push(row);
        }
    }
    matched.truncate(cap);
    Ok(matched)
}

fn refs_match_tokens(refs: &str, token_set: &std::collections::HashSet<String>) -> bool {
    refs.split_whitespace().any(|raw| {
        let norm = raw.trim_start_matches("./").to_ascii_lowercase();
        let base = crate::db::split_line_suffix(&norm);
        token_set.contains(&norm)
            || norm
                .split(['/', ':', '#'])
                .filter(|s| !s.is_empty())
                .any(|seg| {
                    token_set.contains(seg)
                        || seg
                            .split('.')
                            .filter(|s| !s.is_empty())
                            .any(|s| token_set.contains(s))
                })
            || token_set.iter().any(|tok| {
                (tok.contains('/') && base.strip_suffix(tok).is_some_and(|p| p.ends_with('/')))
                    || norm.contains(tok.as_str())
            })
    })
}
