//! Read-only engine health snapshot for the Story TUI header, footer, and Health screen.

use std::collections::BTreeMap;
use std::path::Path;

use rusqlite::Connection;

pub const MEMORY_DB_CAP_BYTES: u64 = 50 * 1024 * 1024;
const STALE_SCAN_CAP: usize = 2000;
const STALE_SAMPLE_CAP: usize = 3;

#[derive(Debug, Clone, Default)]
pub struct EngineHealth {
    pub index_exists: bool,
    pub index_corrupt: bool,
    pub schema_skew: bool,
    pub symbols: usize,
    pub stale_files: usize,
    pub stale_file_samples: Vec<String>,
    pub schema_errors: usize,
    pub memory_db_bytes: u64,
    pub embed_by_lang: Vec<(String, usize, usize)>,
}

/// Collect a read-only engine snapshot for `root`.
/// Returns `None` when no repository root can be discovered.
pub fn collect_engine_health(root: Option<&Path>) -> Option<EngineHealth> {
    let root = crate::walk::discover_root(root).ok()?;
    let db_path = crate::db::db_path(&root);
    let mem_path = crate::db::memory_db_path(&root);
    let memory_db_bytes = crate::db::file_size(&mem_path);

    if !db_path.is_file() {
        return Some(EngineHealth {
            index_exists: false,
            memory_db_bytes,
            ..Default::default()
        });
    }

    let conn = match crate::db::try_open_index(&root) {
        Ok(c) => c,
        Err(crate::db::IndexOpenError::Schema { .. }) => {
            return Some(EngineHealth {
                index_exists: true,
                schema_skew: true,
                schema_errors: 1,
                memory_db_bytes,
                ..Default::default()
            });
        }
        Err(_) => {
            return Some(EngineHealth {
                index_exists: true,
                index_corrupt: true,
                memory_db_bytes,
                ..Default::default()
            });
        }
    };

    let symbols: usize = conn
        .query_row("SELECT COUNT(*) FROM symbols", [], |r| r.get::<_, i64>(0))
        .unwrap_or(0)
        .max(0) as usize;
    let (stale_files, stale_file_samples) =
        crate::doctor::stale_files_with_samples(&conn, &root, STALE_SCAN_CAP, STALE_SAMPLE_CAP)
            .ok()
            .flatten()
            .unwrap_or((0, Vec::new()));
    let embed_by_lang = collect_embed_progress(&conn);

    Some(EngineHealth {
        index_exists: true,
        index_corrupt: false,
        schema_skew: false,
        symbols,
        stale_files,
        stale_file_samples,
        schema_errors: 0,
        memory_db_bytes,
        embed_by_lang,
    })
}

fn collect_embed_progress(conn: &Connection) -> Vec<(String, usize, usize)> {
    let reg = crate::query::reuse::judge::registry::Registry::discover().ok();
    let mut emb_by_lang: BTreeMap<String, usize> = BTreeMap::new();
    if let Ok(mut stmt) = conn.prepare("SELECT lang, model_stamp FROM symbol_embeddings") {
        if let Ok(rows) =
            stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))
        {
            for (lang, stamp) in rows.flatten() {
                let valid = reg
                    .as_ref()
                    .and_then(|r| r.languages.get(&lang))
                    .is_some_and(|spec| spec.model_stamp == stamp);
                if valid {
                    *emb_by_lang.entry(lang).or_default() += 1;
                }
            }
        }
    }
    let mut elig_by_lang: BTreeMap<String, usize> = BTreeMap::new();
    if let Ok(mut stmt) = conn.prepare(
        "SELECT file_path, line_start, line_end, ast_flags FROM symbols
         WHERE is_test = 0 AND kind IN ('function', 'method')",
    ) {
        if let Ok(rows) = stmt.query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, i64>(1)?,
                r.get::<_, i64>(2)?,
                r.get::<_, i64>(3)?.max(0) as u32,
            ))
        }) {
            for (path, start, end, flags) in rows.flatten() {
                let Some(lang) = crate::query::reuse::judge::registry::language_name(
                    crate::query::reuse::language_family_for(&path, flags),
                ) else {
                    continue;
                };
                if let Some(r) = reg.as_ref() {
                    if !r.languages.contains_key(lang) {
                        continue;
                    }
                }
                if crate::query::reuse::judge::is_embeddable_span(start, end) {
                    *elig_by_lang.entry(lang.to_string()).or_default() += 1;
                }
            }
        }
    }
    elig_by_lang
        .into_iter()
        .filter_map(|(lang, eligible)| {
            if eligible == 0 {
                return None;
            }
            let embedded = emb_by_lang.get(&lang).copied().unwrap_or(0);
            Some((lang, embedded, eligible))
        })
        .collect()
}
