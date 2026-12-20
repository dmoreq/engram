//! Phase 3 opt-in allowlist. A current memory note with key
//! `reuse-allow/<target>-><canonical>` suppresses an intentional duplicate.
//! High-confidence pairs are never suppressed. Ref-bearing notes suppress
//! only while every ref names an indexed file that is unchanged on disk and
//! no newer than the note's anchor (`mem touch` refreshes the anchor);
//! rebuilding the index after a referenced file changed therefore re-reports
//! the duplicate until the note is touched.

use std::collections::HashSet;

use super::*;

pub(super) fn load(ctx: &QueryCtx<'_>) -> HashSet<(String, String)> {
    let Ok(conn) = crate::db::open_cached_local_memory(ctx.root) else {
        return HashSet::new();
    };
    let Ok(mut stmt) = conn.prepare(
        "SELECT key, refs, created_at, updated_at, anchored_at FROM memories
         WHERE key >= 'reuse-allow/' AND key < 'reuse-allow0'",
    ) else {
        return HashSet::new();
    };
    let Ok(rows) = stmt.query_map([], |row| {
        Ok((
            row.get::<_, String>(0)?,
            row.get::<_, String>(1)?,
            row.get::<_, i64>(2)?,
            row.get::<_, i64>(3)?,
            row.get::<_, i64>(4)?,
        ))
    }) else {
        return HashSet::new();
    };
    let mut pairs = HashSet::new();
    for row in rows {
        let Ok((key, refs_str, created_at, updated_at, anchored_at)) = row else {
            continue;
        };
        let Some(pair) = key.strip_prefix("reuse-allow/") else {
            continue;
        };
        let (target, canonical) = match pair.split_once("->") {
            Some((t, c)) => (t, c),
            None if !pair.is_empty() => (pair, pair),
            None => continue,
        };
        let refs: Vec<&str> = refs_str.split_whitespace().collect();
        let anchor = anchored_at.max(updated_at).max(created_at);
        if !refs.is_empty() && !refs.iter().all(|r| ref_is_fresh(ctx, r, anchor)) {
            continue;
        }
        pairs.insert((target.to_string(), canonical.to_string()));
    }
    pairs
}

/// Freshness for one `--refs` token, compared against the note's `anchor`.
/// Refs are consumed verbatim — no `path:line` splitting — so suppression and
/// the `mem query`/dashboard ref display always agree on the same string.
/// The shape branch resolves against the index instead of splitting on `/`:
/// a token with an exact `files` row is a file ref and needs that row plus an
/// unchanged on-disk file before the shared ref-status check compares the
/// indexed mtime against the anchor — bare filenames like `b.py` keep the
/// disk check, and the exact-row precondition keeps a moved file's old path
/// from failing open into the shared check's LIKE suffix arm (a slash-shaped
/// token with no exact row fails closed instead of matching
/// `vendor/src/old.py`). A token with no files row and no `/` is a symbol ref
/// and resolves through the shared check's symbol arm.
fn ref_is_fresh(ctx: &QueryCtx<'_>, raw: &str, anchor: i64) -> bool {
    if !crate::query::staleness::safe_index_path(raw) {
        return false;
    }
    let indexed: Option<i64> = ctx
        .conn
        .query_row("SELECT id FROM files WHERE path = ?1", [raw], |row| {
            row.get(0)
        })
        .ok();
    if indexed.is_none() && !raw.contains('/') {
        if crate::db::check_ref_status(ctx.conn, raw, anchor) != crate::db::RefStatus::Valid {
            return false;
        }
        let Ok(mut stmt) = ctx
            .conn
            .prepare("SELECT DISTINCT file_path FROM symbols WHERE qualname = ?1 OR name = ?1")
        else {
            return false;
        };
        let Ok(paths) = stmt.query_map([raw], |row| row.get::<_, String>(0)) else {
            return false;
        };
        let mut any = false;
        for path in paths {
            let Ok(file_path) = path else {
                return false;
            };
            any = true;
            if crate::query::staleness::file_changed(ctx, &file_path) {
                return false;
            }
        }
        return any;
    }
    indexed.is_some()
        && !crate::query::staleness::file_changed(ctx, raw)
        && crate::db::check_ref_status(ctx.conn, raw, anchor) == crate::db::RefStatus::Valid
}

pub(crate) fn is_allowed(pairs: &HashSet<(String, String)>, candidate: &ReuseCandidate) -> bool {
    candidate.confidence != ReuseConfidence::High
        && is_allowed_pair(pairs, &candidate.symbol, &candidate.canonical)
}

pub(super) fn is_allowed_pair(
    pairs: &HashSet<(String, String)>,
    symbol: &str,
    canonical: &str,
) -> bool {
    pairs.contains(&(symbol.to_string(), canonical.to_string()))
        || pairs.contains(&(canonical.to_string(), symbol.to_string()))
}
