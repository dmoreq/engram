//! Read-only `engine: { index, judge, memory }` snapshot for `engram.session/2`.

use std::collections::BTreeMap;
use std::path::Path;

use serde_json::{json, Value};

const EMBED_STATUS_TTL_MS: u64 = 60_000;

pub(super) fn engine_snapshot_with_health(root: &Path) -> (Value, Option<Value>) {
    let now_ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0);
    let db_path = crate::db::db_path(root);
    let conn = if db_path.is_file() {
        crate::db::try_open_index(root).ok()
    } else {
        None
    };
    let (index, health) = index_block(root, &db_path, conn.as_ref());
    let snapshot = json!({
        "index": index,
        "judge": judge_block(root, conn.as_ref(), now_ms),
        "memory": memory_block(root),
    });
    (snapshot, health)
}

fn index_block(
    root: &Path,
    db_path: &Path,
    conn: Option<&rusqlite::Connection>,
) -> (Value, Option<Value>) {
    let exists = db_path.is_file();
    let db_bytes = crate::db::file_size(db_path);
    let building = crate::doctor::build_lock_held(root);
    if !exists {
        return (
            json!({
                "exists": false,
                "db_bytes": 0,
                "building": building,
            }),
            None,
        );
    }
    let Some(conn) = conn else {
        return (
            json!({
                "exists": true,
                "corrupt": true,
                "db_bytes": db_bytes,
                "building": building,
            }),
            None,
        );
    };
    let meta_i64 = |k: &str| {
        crate::db::meta_get(conn, k)
            .and_then(|v| v.parse::<i64>().ok())
            .unwrap_or(0)
    };
    let bounded = crate::doctor::index_health_bounded(conn, root, 2000).ok();
    let index_health = bounded
        .as_ref()
        .map(|h| json!({"symbols": h.symbols, "stale_files": h.stale_files}));
    let stale_files = bounded.and_then(|h| h.stale_files).unwrap_or(0);
    let schema_version: i32 = conn
        .query_row("PRAGMA user_version", [], |r| r.get(0))
        .unwrap_or(0);
    let block = json!({
        "exists": true,
        "files": meta_i64(crate::db::meta_keys::FILE_COUNT),
        "symbols": meta_i64(crate::db::meta_keys::SYMBOL_COUNT),
        "edges": meta_i64(crate::db::meta_keys::EDGE_COUNT),
        "resolved_edges": meta_i64(crate::db::meta_keys::RESOLVED_EDGE_COUNT),
        "unresolved_internal": meta_i64(crate::db::meta_keys::INTERNAL_UNRESOLVED_COUNT),
        "parse_errors": meta_i64(crate::db::meta_keys::PARSE_ERROR_COUNT),
        "stale_files": stale_files,
        "db_bytes": db_bytes,
        "built_at": crate::db::meta_get(conn, crate::db::meta_keys::BUILT_AT),
        "schema_version": schema_version,
        "building": building,
    });
    (block, index_health)
}

fn judge_block(root: &Path, conn: Option<&rusqlite::Connection>, now_ms: u64) -> Value {
    let available = crate::query::reuse::judge::is_available();
    let cache_path = crate::db::eg_dir(root).join("judge-cache.jsonl");
    let cache_bytes = crate::db::file_size(&cache_path);
    let embed_status = read_embed_status(root, now_ms);
    let reg = crate::query::reuse::judge::registry::Registry::discover().ok();
    let (mut embedded, mut stale, mut eligible) = (0i64, 0i64, 0i64);
    let mut by_lang: BTreeMap<String, Value> = BTreeMap::new();
    if let Some(conn) = conn {
        let mut emb_by_lang: BTreeMap<String, i64> = BTreeMap::new();
        if let Ok(mut stmt) = conn.prepare("SELECT lang, model_stamp FROM symbol_embeddings") {
            if let Ok(rows) =
                stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))
            {
                for (lang, stamp) in rows.flatten() {
                    let ok = reg
                        .as_ref()
                        .and_then(|r| r.languages.get(&lang))
                        .is_some_and(|spec| spec.model_stamp == stamp);
                    if ok {
                        embedded += 1;
                        *emb_by_lang.entry(lang).or_default() += 1;
                    } else {
                        stale += 1;
                    }
                }
            }
        }
        let mut elig_by_lang: BTreeMap<String, i64> = BTreeMap::new();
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
                    if !crate::query::reuse::judge::is_embeddable_span(start, end) {
                        continue;
                    }
                    eligible += 1;
                    *elig_by_lang.entry(lang.to_string()).or_default() += 1;
                }
            }
        }
        for (lang, tot) in elig_by_lang {
            let act = emb_by_lang.get(&lang).copied().unwrap_or(0);
            by_lang.insert(lang, json!({"embedded": act, "eligible": tot}));
        }
    }
    json!({
        "available": available,
        "registry_ok": reg.is_some(),
        "embedded": embedded,
        "eligible": eligible,
        "stale": stale,
        "cache_bytes": cache_bytes,
        "by_lang": by_lang,
        "embed_status": embed_status,
    })
}

fn read_embed_status(root: &Path, now_ms: u64) -> Value {
    let path = crate::db::eg_dir(root).join("embed-status.json");
    let Some(raw) = crate::walk::read_capped(&path, 4096) else {
        return Value::Null;
    };
    let Ok(mut val) = serde_json::from_str::<Value>(&raw) else {
        return Value::Null;
    };
    if val.get("state").and_then(|v| v.as_str()) == Some("running") {
        let updated = val.get("updated_ms").and_then(|v| v.as_u64()).unwrap_or(0);
        if now_ms.saturating_sub(updated) > EMBED_STATUS_TTL_MS {
            val["state"] = Value::String("stale_crash".to_string());
        }
    }
    val
}

fn memory_block(root: &Path) -> Value {
    let mem_path = crate::db::eg_dir(root).join("memory.db");
    let exists = mem_path.is_file();
    let db_bytes = crate::db::file_size(&mem_path);
    if !exists {
        return json!({
            "exists": false,
            "notes": 0,
            "db_bytes": 0,
        });
    }
    let Ok(conn) = crate::db::open_memory(
        crate::db::StoreLocation::Local(root),
        crate::db::StoreMode::Query,
    ) else {
        return json!({
            "exists": true,
            "corrupt": true,
            "db_bytes": db_bytes,
        });
    };
    let notes: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM memories WHERE is_current = 1",
            [],
            |r| r.get(0),
        )
        .unwrap_or(0);
    let mut kind_mix: BTreeMap<String, i64> = BTreeMap::new();
    if let Ok(mut stmt) =
        conn.prepare("SELECT kind, COUNT(*) FROM memories WHERE is_current = 1 GROUP BY kind")
    {
        if let Ok(rows) = stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)))
        {
            for (k, c) in rows.flatten() {
                kind_mix.insert(k, c);
            }
        }
    }
    json!({
        "exists": true,
        "notes": notes,
        "kind_mix": kind_mix,
        "db_bytes": db_bytes,
    })
}
