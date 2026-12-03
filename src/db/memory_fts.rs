//! Derived Unicode FTS index (`memories_fts_v2`) creation and repair.

use super::*;
use rusqlite::OptionalExtension;

fn v2_tokenizer_ok(conn: &Connection) -> Result<bool> {
    let sql: Option<String> = conn
        .query_row(
            "SELECT sql FROM sqlite_master WHERE type = 'table' AND name = 'memories_fts_v2'",
            [],
            |r| r.get(0),
        )
        .optional()
        .map_err(map_memory_err)?;
    Ok(sql.is_some_and(|s| s.contains("remove_diacritics 2")))
}

/// True when `memories_fts_v2` exists with the Unicode tokenizer.
pub(crate) fn memory_fts_v2_usable(conn: &Connection) -> Result<bool> {
    if !super::query_state::object_exists_result(conn, "table", "memories_fts_v2")
        .map_err(map_memory_err)?
    {
        return Ok(false);
    }
    v2_tokenizer_ok(conn)
}

fn fts_has_pending(conn: &Connection) -> Result<bool> {
    let pending: i64 = conn
        .query_row(
            "SELECT EXISTS(
                SELECT 1 FROM memories
                WHERE superseded_by IS NULL
                  AND (expires_at = 0 OR expires_at > ?1)
                  AND id NOT IN (SELECT rowid FROM memories_fts_v2)
                LIMIT 1)",
            rusqlite::params![unix_now()],
            |r| r.get(0),
        )
        .map_err(map_memory_err)?;
    Ok(pending != 0)
}

const FTS_MISSING_SQL: &str = "SELECT id, key, tags, body FROM memories
     WHERE superseded_by IS NULL
       AND (expires_at = 0 OR expires_at > ?1)
       AND id NOT IN (SELECT rowid FROM memories_fts_v2)
     ORDER BY id";

/// Ensure `memories_fts_v2` exists and contains every active memory row.
pub(crate) fn ensure_memory_fts_v2(conn: &Connection, force: bool) -> Result<u64> {
    if !force && memory_fts_v2_usable(conn)? && !fts_has_pending(conn)? {
        return Ok(0);
    }
    conn.execute_batch("BEGIN IMMEDIATE")
        .map_err(map_memory_err)?;
    let step = (|| -> Result<u64> {
        let now = unix_now();
        if force || !v2_tokenizer_ok(conn)? {
            conn.execute_batch(
                "DROP TABLE IF EXISTS memories_fts_v2;
                 CREATE VIRTUAL TABLE memories_fts_v2 USING fts5(text, tokenize='unicode61 remove_diacritics 2');",
            )
            .map_err(map_memory_err)?;
        } else {
            conn.execute(
                "DELETE FROM memories_fts_v2 WHERE rowid NOT IN (
                    SELECT id FROM memories
                    WHERE superseded_by IS NULL
                      AND (expires_at = 0 OR expires_at > ?1))",
                rusqlite::params![now],
            )
            .map_err(map_memory_err)?;
        }
        let rows: Vec<(i64, String, String, String)> = {
            let mut stmt = conn.prepare(FTS_MISSING_SQL).map_err(map_memory_err)?;
            let mapped = stmt
                .query_map(rusqlite::params![now], |r| {
                    Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))
                })
                .map_err(map_memory_err)?;
            mapped
                .collect::<std::result::Result<Vec<_>, _>>()
                .map_err(map_memory_err)?
        };
        let mut ins = conn
            .prepare("INSERT INTO memories_fts_v2(rowid, text) VALUES (?1, ?2)")
            .map_err(map_memory_err)?;
        for (id, key, tags, body) in &rows {
            let unicode = crate::memory::mem_fts_text(key, tags, body);
            ins.execute(rusqlite::params![id, unicode])
                .map_err(map_memory_err)?;
        }
        Ok(rows.len() as u64)
    })();
    match step {
        Ok(n) => {
            conn.execute_batch("COMMIT").map_err(map_memory_err)?;
            Ok(n)
        }
        Err(e) => {
            let _ = conn.execute_batch("ROLLBACK");
            Err(e)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::test_support::remove_tree;

    fn session_note<'a>(key: &'a str, body: &'a str) -> crate::db::MemNoteInput<'a> {
        crate::db::MemNoteInput {
            key,
            kind: "fact",
            tags: "",
            refs: "",
            scope: "durable",
            session: "",
            body,
            source: "cli",
            expires_at: 0,
            created_at: None,
            supersedes: None,
            touch: false,
        }
    }

    #[test]
    fn nfd_body_matches_nfc_query_at_fts_layer() {
        let root = temp_root("mem-fts-nfd");
        let mut conn = open_memory_store(&root).unwrap();
        let nfd = "ti\u{0065}\u{0302}\u{0301}ng Vi\u{0065}\u{0302}\u{0301}t";
        let nfc = "tiếng Việt";
        crate::db::memory_write(&mut conn, &session_note("nfd-note", nfd), unix_now()).unwrap();
        crate::db::memory_write(&mut conn, &session_note("nfc-note", nfc), unix_now()).unwrap();
        let nfd_id: i64 = conn
            .query_row("SELECT id FROM memories WHERE key = 'nfd-note'", [], |r| {
                r.get(0)
            })
            .unwrap();
        let nfc_id: i64 = conn
            .query_row("SELECT id FROM memories WHERE key = 'nfc-note'", [], |r| {
                r.get(0)
            })
            .unwrap();

        for (query, expected) in [
            (crate::memory::mem_query_terms(nfc), nfd_id),
            (crate::memory::mem_query_terms(nfd), nfc_id),
        ] {
            let mut stmt = conn
                .prepare("SELECT rowid FROM memories_fts_v2 WHERE memories_fts_v2 MATCH ?1")
                .unwrap();
            let hits: Vec<i64> = stmt
                .query_map(rusqlite::params![query], |r| r.get(0))
                .unwrap()
                .collect::<std::result::Result<Vec<_>, _>>()
                .unwrap();
            assert!(
                hits.contains(&expected),
                "query `{query}` missed {expected}"
            );
        }
        drop(conn);
        remove_tree(&root);
    }

    #[test]
    fn reconcile_repairs_missing_fts_rows() {
        let root = temp_root("mem-fts-repair");
        let mut conn = open_memory_store(&root).unwrap();
        for key in ["a", "b", "c"] {
            crate::db::memory_write(&mut conn, &session_note(key, "shared body"), unix_now())
                .unwrap();
        }
        let b_id: i64 = conn
            .query_row("SELECT id FROM memories WHERE key = 'b'", [], |r| r.get(0))
            .unwrap();
        conn.execute(
            "DELETE FROM memories_fts_v2 WHERE rowid = ?1",
            rusqlite::params![b_id],
        )
        .unwrap();

        ensure_memory_fts_v2(&conn, false).unwrap();
        let hits: i64 = conn
            .query_row("SELECT COUNT(*) FROM memories_fts_v2", [], |r| r.get(0))
            .unwrap();
        assert_eq!(hits, 3, "memories_fts_v2 must carry every active row");
        drop(conn);
        remove_tree(&root);
    }
}
