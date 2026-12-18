//! Bounded signature cache and CSR reverse-BFS traversal for `impact --diff`.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};

use crate::extract::EdgeKind;
use crate::query::graph_csr::CsrGraph;

use super::diff::CallerHit;

const MAX_SIG_CACHE_ENTRIES: usize = 64;

type SigCacheMap = HashMap<PathBuf, (u64, i64, Arc<HashMap<String, String>>)>;
pub(super) type SigExtractor = fn(&str, &[u8]) -> Option<HashMap<String, String>>;

static SIG_CACHE: OnceLock<Mutex<SigCacheMap>> = OnceLock::new();

pub(super) fn classify_file_symbols_cached(
    root: &Path,
    rel_path: &str,
    deleted: bool,
    extract_fn: SigExtractor,
) -> Option<Arc<HashMap<String, String>>> {
    if deleted || !crate::query::staleness::safe_index_path(rel_path) {
        return None;
    }
    let abs = root.join(rel_path);
    let meta = std::fs::metadata(&abs).ok()?;
    let size = meta.len();
    let mtime = crate::db::metadata_mtime(&meta).unwrap_or(0);
    let key = std::fs::canonicalize(&abs).unwrap_or(abs);

    let cell = SIG_CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    if mtime != 0 {
        if let Ok(guard) = cell.lock() {
            if let Some((cs, cm, sigs)) = guard.get(&key) {
                if *cs == size && *cm == mtime {
                    return Some(Arc::clone(sigs));
                }
            }
        }
    }

    let src = std::fs::read(&key).ok()?;
    let parsed = Arc::new(extract_fn(rel_path, &src)?);
    if mtime != 0 {
        if let Ok(mut guard) = cell.lock() {
            if guard.len() >= MAX_SIG_CACHE_ENTRIES && !guard.contains_key(&key) {
                guard.clear();
            }
            guard.insert(key, (size, mtime, Arc::clone(&parsed)));
        }
    }
    Some(parsed)
}

pub(super) fn traverse_reverse_callers_csr(
    csr: &CsrGraph,
    seed_ids: &[i64],
    depth: usize,
    kinds: &[EdgeKind],
) -> Vec<CallerHit> {
    let mut visited: HashSet<u32> = HashSet::new();
    let mut frontier: Vec<u32> = Vec::new();
    for &id in seed_ids {
        if let Some(&idx) = csr.id_to_idx.get(&id) {
            if visited.insert(idx) {
                frontier.push(idx);
            }
        }
    }

    let mut hits = Vec::new();
    for hop in 1..=depth {
        if frontier.is_empty() {
            break;
        }
        let mut next_frontier = Vec::new();
        for &u_idx in &frontier {
            for e in csr.in_of(u_idx as usize) {
                if !kinds.contains(&e.kind) {
                    continue;
                }
                if visited.insert(e.peer) {
                    next_frontier.push(e.peer);
                    let node = &csr.nodes[e.peer as usize];
                    hits.push(CallerHit {
                        hop,
                        file_path: node.file_path.clone(),
                        line_start: node.line_start,
                        qualname: node.qualname.clone(),
                        is_test: node.is_test,
                    });
                }
            }
        }
        frontier = next_frontier;
    }

    hits.sort_by(|a, b| {
        a.hop
            .cmp(&b.hop)
            .then(a.file_path.cmp(&b.file_path))
            .then(a.line_start.cmp(&b.line_start))
            .then(a.qualname.cmp(&b.qualname))
    });
    hits
}

#[cfg(test)]
mod tests {
    use super::traverse_reverse_callers_csr;
    use crate::extract::EdgeKind;
    use crate::query::graph_csr::CsrGraph;

    #[test]
    fn csr_reverse_bfs_matches_multi_hop_callers_and_depth_cap() {
        let root = crate::db::test_support::temp_root("impact-csr-bfs");
        crate::db::test_support::write_file(
            root.join("a.py"),
            b"def base():\n    return 1\n\ndef mid():\n    return base()\n\ndef top():\n    return mid()\n",
        )
        .unwrap();
        crate::build::run_build(Some(&root), false, 0.05).unwrap();
        let conn = crate::db::open_for_query(&root).unwrap();
        let csr = CsrGraph::load(&conn).unwrap();
        let base_id: i64 = conn
            .query_row(
                "SELECT id FROM symbols WHERE qualname = 'a.base'",
                [],
                |r| r.get(0),
            )
            .unwrap();

        let hop1 = traverse_reverse_callers_csr(&csr, &[base_id], 1, &[EdgeKind::Calls]);
        assert_eq!(hop1.len(), 1);
        assert_eq!(hop1[0].qualname, "a.mid");
        assert_eq!(hop1[0].hop, 1);

        let hop2 = traverse_reverse_callers_csr(&csr, &[base_id], 2, &[EdgeKind::Calls]);
        assert_eq!(hop2.len(), 2);
        assert_eq!(hop2[0].qualname, "a.mid");
        assert_eq!(hop2[1].qualname, "a.top");
        assert_eq!(hop2[1].hop, 2);

        crate::db::test_support::remove_tree(&root);
    }
}
