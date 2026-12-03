//! Memory-store aggregation for the dashboard memories panel.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use serde_json::Value;

use crate::dashboard::data::types::{DataError, MemoriesData, MemoryNoteRow};
use crate::db;
use crate::error::Result;

struct Store {
    name: String,
    db_path: PathBuf,
    guard_root: Option<PathBuf>,
}

pub fn collect_memories(root: Option<&Path>, entries: &[Value]) -> Result<MemoriesData> {
    let stores = discover_memory_stores(root, entries);
    let recalls_map = aggregate_recalls(entries);
    let mut notes = Vec::new();
    let mut errors = Vec::new();

    for store in &stores {
        if let Err(err) = collect_store_notes(store, &recalls_map, &mut notes) {
            errors.push(err);
        }
    }

    Ok(MemoriesData {
        notes,
        degraded: !errors.is_empty(),
        errors,
    })
}

fn global_store_db(g_dir: &Path) -> PathBuf {
    g_dir.join("memory.db")
}

fn store_id_for(db_path: &Path) -> String {
    std::fs::canonicalize(db_path)
        .unwrap_or_else(|_| db_path.to_path_buf())
        .to_string_lossy()
        .into_owned()
}

fn discover_memory_stores(root: Option<&Path>, entries: &[Value]) -> Vec<Store> {
    let mut stores = Vec::new();
    let mut seen_db = std::collections::HashSet::new();

    if let Ok(g_dir) = db::global_eg_dir() {
        let g_db = global_store_db(&g_dir);
        if g_db.is_file() && seen_db.insert(store_id_for(&g_db)) {
            stores.push(Store {
                name: "global".to_string(),
                db_path: g_db,
                guard_root: None,
            });
        }
    }

    let mut repos: HashMap<String, PathBuf> = HashMap::new();
    super::discover_repos(root, entries, "memory.db", &mut repos);
    let mut sorted_repos: Vec<(&String, &PathBuf)> = repos.iter().collect();
    sorted_repos.sort_by(|a, b| a.0.cmp(b.0));

    let mut taken = std::collections::HashSet::new();
    taken.insert("global".to_string());
    for (_, repo_path) in sorted_repos {
        let db_path = repo_path.join(".engram").join("memory.db");
        if !seen_db.insert(store_id_for(&db_path)) {
            continue;
        }
        stores.push(Store {
            name: super::display_name_for(repo_path, &mut taken),
            db_path,
            guard_root: Some(repo_path.clone()),
        });
    }
    stores
}

fn aggregate_recalls(entries: &[Value]) -> HashMap<String, usize> {
    let mut recalls: HashMap<String, usize> = HashMap::new();
    for e in entries {
        let tool = e.get("tool").and_then(Value::as_str).unwrap_or("");
        if tool != "mem_get" && tool != "mem_touch" {
            continue;
        }
        if let Some(key) = e
            .get("args")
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

    if let Some(root) = &store.guard_root {
        db::reject_symlink(&root.join(".engram"), ".engram directory")
            .and_then(|()| db::reject_tracked_eg_dir(root))
            .map_err(|e| err("security", e.to_string()))?;
    }

    db::reject_symlink(&store.db_path, "memory store")
        .map_err(|e| err("security", e.to_string()))?;
    let conn = rusqlite::Connection::open_with_flags(
        &store.db_path,
        rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
    )
    .map_err(|e| err("open", e.to_string()))?;
    let mut stmt = conn
        .prepare(
            "SELECT key, rev, kind, scope, body, tags, refs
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
            })
        })
        .map_err(|e| err("query", e.to_string()))?;

    for row in rows {
        out.push(row.map_err(|e| err("decode", e.to_string()))?);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn global_store_is_not_nested_under_a_second_engram_dir() {
        let root = PathBuf::from("synthetic-global-root");
        let db = global_store_db(&root);
        assert_eq!(db, root.join("memory.db"));
        assert!(!db.to_string_lossy().contains(".engram/.engram"));
    }

    #[test]
    fn tracked_store_is_reported_not_read() {
        let dir = crate::db::test_support::temp_root("tracked-dashboard-memory");
        let repo = dir.join("repo");
        crate::db::test_support::make_dir_all(repo.join(".engram")).unwrap();
        crate::db::test_support::write_file(repo.join(".engram/memory.db"), b"attacker").unwrap();
        let status = crate::db::test_support::stripped_git()
            .arg("-C")
            .arg(&repo)
            .args(["init", "-q"])
            .status();
        if !matches!(status, Ok(s) if s.success()) {
            crate::db::test_support::remove_tree(&dir);
            return;
        }
        let added = crate::db::test_support::stripped_git()
            .arg("-C")
            .arg(&repo)
            .args(["add", "-f", ".engram/memory.db"])
            .status()
            .unwrap();
        assert!(added.success());
        let store = Store {
            name: "repo".to_string(),
            db_path: repo.join(".engram/memory.db"),
            guard_root: Some(repo),
        };
        let mut notes = Vec::new();
        let err = collect_store_notes(&store, &HashMap::new(), &mut notes).unwrap_err();
        assert_eq!(err.stage, "security");
        assert!(err.message.contains("git-tracked"));
        assert!(notes.is_empty());
        crate::db::test_support::remove_tree(&dir);
    }
}
