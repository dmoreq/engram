//! Process-local cache for the reuse corpus (`symbols`, `df_all_excl`,
//! and `CorpusIndex`), keyed by `(mcp_cache_epoch, index.db stamp)`.

use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::{Arc, Mutex, OnceLock};

use rusqlite::Connection;

use crate::db::McpIndexStamp;
use crate::error::Result;

use super::corpus::{load_callees, load_symbols, precompute_d1_callee_ids, SymbolData};
use super::index::CorpusIndex;
use super::tokens::{build_name_stoplist, build_stoplist};

pub(super) struct CachedReuseCorpus {
    pub(super) symbols: HashMap<i64, SymbolData>,
    pub(super) df_all_excl: HashMap<i64, i64>,
    pub(super) index: CorpusIndex,
    pub(super) unresolved_call_names: HashSet<String>,
}

struct CacheEntry {
    epoch: u64,
    stamp: McpIndexStamp,
    corpus: Arc<CachedReuseCorpus>,
}

static REUSE_CORPUS_CACHE: OnceLock<Mutex<Option<CacheEntry>>> = OnceLock::new();

pub(super) fn is_corpus_cached(root: &Path) -> bool {
    let Some(stamp) = crate::db::current_index_stamp(root) else {
        return false;
    };
    let epoch = crate::db::mcp_cache_epoch();
    REUSE_CORPUS_CACHE
        .get_or_init(|| Mutex::new(None))
        .lock()
        .ok()
        .is_some_and(|g| {
            g.as_ref()
                .is_some_and(|e| e.epoch == epoch && e.stamp == stamp)
        })
}

pub(super) fn load_cached_corpus(root: &Path, conn: &Connection) -> Result<Arc<CachedReuseCorpus>> {
    let epoch = crate::db::mcp_cache_epoch();
    let stamp = crate::db::current_index_stamp(root);
    let cache = REUSE_CORPUS_CACHE.get_or_init(|| Mutex::new(None));
    if let Some(ref s) = stamp {
        if let Ok(guard) = cache.lock() {
            if let Some(entry) = guard.as_ref() {
                if entry.epoch == epoch && &entry.stamp == s {
                    return Ok(Arc::clone(&entry.corpus));
                }
            }
        }
    }

    let built = Arc::new(build_corpus(conn)?);
    if let Some(s) = stamp {
        if let Ok(mut guard) = cache.lock() {
            *guard = Some(CacheEntry {
                epoch,
                stamp: s,
                corpus: Arc::clone(&built),
            });
        }
    }
    Ok(built)
}

fn build_corpus(conn: &Connection) -> Result<CachedReuseCorpus> {
    let mut symbols = load_symbols(conn)?;
    if symbols.len() < 2 {
        return Ok(CachedReuseCorpus {
            symbols,
            df_all_excl: HashMap::new(),
            index: CorpusIndex::default(),
            unresolved_call_names: HashSet::new(),
        });
    }

    let (df_all_excl, unresolved_call_names) = load_callees(conn, &mut symbols)?;
    let stopset = build_stoplist(&symbols);
    let name_stopset = build_name_stoplist(&symbols);
    for sym in symbols.values_mut() {
        // `all_callees` stays unfiltered: D4 needs the true distinct-callee
        // count, and a stoplisted constructor must still disqualify a
        // pass-through wrapper.
        sym.resolved_callees
            .retain(|c| !stopset.contains(c.as_str()));
        sym.name_tokens
            .retain(|token| !name_stopset.contains(token));
    }
    precompute_d1_callee_ids(&mut symbols);
    let index = CorpusIndex::build(&symbols);

    Ok(CachedReuseCorpus {
        symbols,
        df_all_excl,
        index,
        unresolved_call_names,
    })
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    #[test]
    fn reuse_corpus_cache_hits_and_invalidates_on_build() {
        let root = crate::db::test_support::temp_root("reuse-corpus-cache");
        crate::db::test_support::write_file(
            root.join("a.py"),
            b"def f():\n    return 1\ndef g():\n    return f()\n",
        )
        .unwrap();
        crate::build::run_build(Some(&root), false, 0.05).unwrap();
        let conn1 = crate::db::open_for_query(&root).unwrap();
        let c1 = super::load_cached_corpus(&root, &conn1).unwrap();
        let c2 = super::load_cached_corpus(&root, &conn1).unwrap();
        assert!(Arc::ptr_eq(&c1, &c2));

        crate::db::evict_mcp_cache(Some(&root));
        let c3 = super::load_cached_corpus(&root, &conn1).unwrap();
        assert!(!Arc::ptr_eq(&c1, &c3));

        crate::db::test_support::write_file(
            root.join("a.py"),
            b"def f():\n    return 1\ndef g():\n    return f()\ndef h():\n    return g()\n",
        )
        .unwrap();
        crate::build::run_build(Some(&root), false, 0.05).unwrap();
        let conn2 = crate::db::open_for_query(&root).unwrap();
        let c4 = super::load_cached_corpus(&root, &conn2).unwrap();
        assert!(!Arc::ptr_eq(&c3, &c4));
        assert!(c4.symbols.len() > c3.symbols.len());
    }
}
