//! Memory-store aggregation for the dashboard memories panel.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use serde_json::Value;

use crate::dashboard::data::types::{DataError, MemoriesData, MemoryNoteRow};
use crate::db;
use crate::journal::UsageEntry;

use super::ingest::collect_valid_repos;

struct Store {
    name: String,
    db_path: PathBuf,
    guard_root: Option<PathBuf>,
}

pub(super) fn collect_memories(root: Option<&Path>, entries: &[UsageEntry]) -> MemoriesData {
    let (stores, mut errors) = discover_memory_stores(root, entries);
    let recalls_map = aggregate_recalls(entries);
    let mut notes = Vec::new();
    for store in &stores {
        if let Err(err) = collect_store_notes(store, &recalls_map, &mut notes) {
            errors.push(err);
        }
    }
    MemoriesData { notes, errors }
}

fn store_id_for(db_path: &Path) -> String {
    std::fs::canonicalize(db_path)
        .unwrap_or_else(|_| db_path.to_path_buf())
        .to_string_lossy()
        .into_owned()
}

fn discover_memory_stores(
    root: Option<&Path>,
    entries: &[UsageEntry],
) -> (Vec<Store>, Vec<DataError>) {
    let mut stores = Vec::new();
    let mut seen_db = HashSet::new();

    if let Ok(g_dir) = db::global_eg_dir() {
        let g_db = g_dir.join("memory.db");
        if g_db.is_file() && seen_db.insert(store_id_for(&g_db)) {
            stores.push(Store {
                name: "global".to_string(),
                db_path: g_db,
                guard_root: None,
            });
        }
    }

    let (repos, errors) = collect_valid_repos(root, entries, "memory.db", true);
    for repo in repos {
        let db_path = repo.root.join(".engram").join("memory.db");
        if !seen_db.insert(store_id_for(&db_path)) {
            continue;
        }
        stores.push(Store {
            name: repo.label,
            db_path,
            guard_root: Some(repo.root),
        });
    }
    (stores, errors)
}

fn aggregate_recalls(entries: &[UsageEntry]) -> HashMap<String, usize> {
    let mut recalls = HashMap::new();
    for e in entries {
        if e.tool != "mem_get" && e.tool != "mem_touch" {
            continue;
        }
        if let Some(key) = e
            .args
            .as_ref()
            .and_then(|a| a.get("key"))
            .and_then(Value::as_str)
        {
            *recalls.entry(key.to_string()).or_insert(0) += 1;
        }
    }
    recalls
}

fn collect_store_notes(
    store: &Store,
    recalls_map: &HashMap<String, usize>,
    out: &mut Vec<MemoryNoteRow>,
) -> std::result::Result<(), DataError> {
    let err = |stage: &str, message: String| DataError {
        source: store.name.clone(),
        stage: stage.to_string(),
        message,
    };

    db::reject_symlink(&store.db_path, "memory store")
        .map_err(|e| err("security", e.to_string()))?;
    let conn = rusqlite::Connection::open_with_flags(
        &store.db_path,
        rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
    )
    .map_err(|e| err("open", e.to_string()))?;
    db::check_memory_version(&conn).map_err(|e| err("schema", e.to_string()))?;
    let mut stmt = conn
        .prepare(
            "SELECT key, rev, kind, scope, body, tags, refs, created_at, anchored_at, expires_at
             FROM memories
             WHERE superseded_by IS NULL AND (expires_at = 0 OR expires_at > ?1)
             ORDER BY key ASC, rev DESC",
        )
        .map_err(|e| err("prepare", e.to_string()))?;

    let repo_path = store
        .guard_root
        .as_ref()
        .map(|p| p.to_string_lossy().into_owned());
    let rows = stmt
        .query_map([db::unix_now()], |r| {
            let key: String = r.get(0)?;
            let tags_raw: String = r.get(5)?;
            let refs_raw: String = r.get(6)?;
            Ok(MemoryNoteRow {
                store: store.name.clone(),
                repo_path: repo_path.clone(),
                recall_count: recalls_map.get(&key).copied().unwrap_or(0),
                key,
                rev: r.get(1)?,
                kind: r.get(2)?,
                scope: r.get(3)?,
                body: r.get(4)?,
                tags: tags_raw.split_whitespace().map(str::to_string).collect(),
                refs: refs_raw.split_whitespace().map(str::to_string).collect(),
                created_at: r.get(7)?,
                anchored_at: r.get(8)?,
                expires_at: r.get(9)?,
            })
        })
        .map_err(|e| err("query", e.to_string()))?;

    for row in rows {
        out.push(row.map_err(|e| err("decode", e.to_string()))?);
    }
    Ok(())
}
