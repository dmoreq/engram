//! Shared flat Compressed Sparse Row (CSR) graph loaded once per query from
//! SQLite (`symbols`, `files`, `edges`, `co_changes`).
//!
//! Shared by `ppr.rs` (task-seeded localization) and `arch/` (network health,
//! cycles, coupling, modularity violations, slimming, and communities).

use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::{Arc, Mutex, OnceLock};

use rusqlite::Connection;

use crate::db::{current_index_stamp, mcp_cache_epoch, McpIndexStamp};

use crate::error::Result;
use crate::extract::{Confidence, EdgeKind, SymbolKind};

#[derive(Debug, Clone)]
pub(crate) struct CsrNode {
    pub kind: SymbolKind,
    pub name: String,
    pub qualname: String,
    pub file_path: String,
    pub file_idx: usize,
    pub line_start: i64,
    pub line_end: i64,
    pub is_test: bool,
    pub ast_flags: u32,
    pub pagerank: f64,
    pub cyclomatic: i64,
    pub signature: Box<str>,
    pub inbound_callers: u32,
}

#[derive(Debug, Clone)]
pub(crate) struct CsrFile {
    pub path: String,
    pub subsystem: String,
    pub is_test: bool,
    pub is_arch_code: bool,
    pub churn: i64,
    pub loc: i64,
    pub sym_count: usize,
    /// Up to 3 representative non-module symbol indices (ordered by pagerank DESC, line_start ASC).
    pub rep_syms: Vec<u32>,
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct CsrEdge {
    pub peer: u32,
    pub kind: EdgeKind,
    pub ambiguous: bool,
    pub site_line: i64,
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct CoChangeEdge {
    pub src_file: usize,
    pub dst_file: usize,
    pub co_count: i64,
    pub prob: f64,
}

pub(crate) struct CsrGraph {
    pub nodes: Vec<CsrNode>,
    pub id_to_idx: HashMap<i64, u32>,
    pub files: Vec<CsrFile>,
    pub path_to_file: HashMap<String, usize>,
    out_offsets: Vec<u32>,
    out_edges: Vec<CsrEdge>,
    in_offsets: Vec<u32>,
    in_edges: Vec<CsrEdge>,
    pub co_changes: Vec<CoChangeEdge>,
    pub unresolved_call_names: HashSet<String>,
}

struct CachedCsrEntry {
    epoch: u64,
    stamp: McpIndexStamp,
    graph: Arc<CsrGraph>,
}

static CSR_CACHE: OnceLock<Mutex<Option<CachedCsrEntry>>> = OnceLock::new();

impl CsrGraph {
    pub fn is_cached(root: &Path) -> bool {
        let Some(stamp) = current_index_stamp(root) else {
            return false;
        };
        let epoch = mcp_cache_epoch();
        CSR_CACHE
            .get_or_init(|| Mutex::new(None))
            .lock()
            .ok()
            .is_some_and(|g| {
                g.as_ref()
                    .is_some_and(|e| e.epoch == epoch && e.stamp == stamp)
            })
    }

    pub fn load_cached(root: &Path, conn: &Connection) -> Result<Arc<Self>> {
        let Some(stamp) = current_index_stamp(root) else {
            return Ok(Arc::new(Self::load(conn)?));
        };
        let epoch = mcp_cache_epoch();
        let cell = CSR_CACHE.get_or_init(|| Mutex::new(None));
        if let Ok(guard) = cell.lock() {
            if let Some(entry) = guard.as_ref() {
                if entry.epoch == epoch && entry.stamp == stamp {
                    return Ok(Arc::clone(&entry.graph));
                }
            }
        }
        let graph = Arc::new(Self::load(conn)?);
        if let Ok(mut guard) = cell.lock() {
            *guard = Some(CachedCsrEntry {
                epoch,
                stamp,
                graph: Arc::clone(&graph),
            });
        }
        Ok(graph)
    }

    pub fn load(conn: &Connection) -> Result<Self> {
        let (mut files, path_to_file) = load_files(conn)?;
        let (nodes, id_to_idx) = load_nodes(conn, &path_to_file)?;
        populate_file_reps(&nodes, &mut files);
        let (out_offsets, out_edges, in_offsets, in_edges) =
            load_edges(conn, nodes.len(), &id_to_idx)?;
        let mut nodes = nodes;
        for idx in 0..nodes.len() {
            let start = in_offsets[idx] as usize;
            let end = in_offsets[idx + 1] as usize;
            let mut peers: Vec<u32> = in_edges[start..end]
                .iter()
                .filter(|e| e.kind == EdgeKind::Calls && e.peer != idx as u32)
                .map(|e| e.peer)
                .collect();
            peers.sort_unstable();
            peers.dedup();
            nodes[idx].inbound_callers = peers.len() as u32;
        }
        let co_changes = load_co_changes(conn, &path_to_file)?;
        let unresolved_call_names = crate::db::load_unresolved_call_names(conn)?;
        Ok(Self {
            nodes,
            id_to_idx,
            files,
            path_to_file,
            out_offsets,
            out_edges,
            in_offsets,
            in_edges,
            co_changes,
            unresolved_call_names,
        })
    }

    #[inline]
    pub fn out_of(&self, idx: usize) -> &[CsrEdge] {
        let s = self.out_offsets[idx] as usize;
        let e = self.out_offsets[idx + 1] as usize;
        &self.out_edges[s..e]
    }

    #[inline]
    pub fn in_of(&self, idx: usize) -> &[CsrEdge] {
        let s = self.in_offsets[idx] as usize;
        let e = self.in_offsets[idx + 1] as usize;
        &self.in_edges[s..e]
    }
}

/// Contract parent-facade modules with their child submodules so language
/// module patterns (`foo.rs` + `foo/bar.rs`, `pkg/__init__.py` + `pkg/a.py`,
/// `dir/index.ts` + `dir/a.ts`) do not create spurious file-level cycles.
pub(crate) fn contract_subsystem(rel_path: &str) -> String {
    let trimmed = rel_path.trim_start_matches("./");
    let parts: Vec<&str> = trimmed.split('/').collect();
    if parts.len() <= 1 {
        return strip_ext(trimmed).to_string();
    }
    // Find `<crate>/src/...` or top-level `src/...`
    if let Some(src_pos) = parts.iter().position(|&p| p == "src") {
        let after = &parts[src_pos + 1..];
        let prefix = if src_pos == 0 {
            "src".to_string()
        } else {
            format!("{}/src", parts[..src_pos].join("/"))
        };
        if after.is_empty() {
            return prefix;
        }
        if after.len() == 1 {
            let stem = strip_ext(after[0]);
            return format!("{prefix}/{stem}");
        }
        return format!("{prefix}/{}", after[0]);
    }
    // Python / TS / generic package: collapse `a/b/file.py` -> `a/b` (or `a` if 2 parts)
    if parts.len() == 2 {
        let file = parts[1];
        if is_pkg_entry(file) {
            return parts[0].to_string();
        }
        return parts[0].to_string();
    }
    parts[..parts.len() - 1].join("/")
}

fn is_pkg_entry(file: &str) -> bool {
    matches!(
        file,
        "__init__.py" | "mod.rs" | "lib.rs" | "index.ts" | "index.tsx" | "index.js" | "index.jsx"
    )
}

fn strip_ext(name: &str) -> &str {
    name.rsplit_once('.').map(|(stem, _)| stem).unwrap_or(name)
}

fn load_files(conn: &Connection) -> Result<(Vec<CsrFile>, HashMap<String, usize>)> {
    let mut stmt = conn.prepare("SELECT path, is_test, churn FROM files ORDER BY path ASC")?;
    let mut files = Vec::new();
    let mut path_to_file = HashMap::new();
    let rows = stmt.query_map([], |r| {
        Ok((
            r.get::<_, String>(0)?,
            r.get::<_, i64>(1)? != 0,
            r.get::<_, i64>(2)?,
        ))
    })?;
    for row in rows {
        let (path, is_test, churn) = row?;
        let idx = files.len();
        let subsystem = contract_subsystem(&path);
        let is_arch_code = !is_test && crate::extract::is_arch_code_file(&path);
        path_to_file.insert(path.clone(), idx);
        files.push(CsrFile {
            path,
            subsystem,
            is_test,
            is_arch_code,
            churn,
            loc: 0,
            sym_count: 0,
            rep_syms: Vec::new(),
        });
    }
    Ok((files, path_to_file))
}

fn load_nodes(
    conn: &Connection,
    path_to_file: &HashMap<String, usize>,
) -> Result<(Vec<CsrNode>, HashMap<i64, u32>)> {
    let mut stmt = conn.prepare(
        "SELECT id, kind, name, qualname, file_path, line_start, line_end, is_test, ast_flags, pagerank, cyclomatic, signature
         FROM symbols
         ORDER BY id ASC",
    )?;
    let mut nodes = Vec::new();
    let mut id_to_idx = HashMap::new();
    let mut rows = stmt.query([])?;
    while let Some(r) = rows.next()? {
        let kind_s = r.get_ref(1)?.as_str().map_err(rusqlite::Error::from)?;
        let Some(kind) = SymbolKind::parse(kind_s) else {
            continue;
        };
        let id: i64 = r.get(0)?;
        let name: String = r.get(2)?;
        let qualname: String = r.get(3)?;
        let file_path: String = r.get(4)?;
        let line_start: i64 = r.get(5)?;
        let line_end: i64 = r.get(6)?;
        let is_test: bool = r.get::<_, i64>(7)? != 0;
        let ast_flags: u32 = r.get::<_, i64>(8)?.max(0) as u32;
        let pagerank: f64 = r.get(9)?;
        let cyclomatic: i64 = r.get(10)?;
        let signature: String = r.get(11)?;
        let file_idx = path_to_file.get(&file_path).copied().unwrap_or(usize::MAX);
        let idx = nodes.len() as u32;
        id_to_idx.insert(id, idx);
        nodes.push(CsrNode {
            kind,
            name,
            qualname,
            file_path,
            file_idx,
            line_start,
            line_end,
            is_test,
            ast_flags,
            pagerank,
            cyclomatic,
            signature: signature.into_boxed_str(),
            inbound_callers: 0,
        });
    }
    Ok((nodes, id_to_idx))
}

fn populate_file_reps(nodes: &[CsrNode], files: &mut [CsrFile]) {
    let mut by_file: Vec<Vec<u32>> = vec![Vec::new(); files.len()];
    for (idx, n) in nodes.iter().enumerate() {
        if n.file_idx >= files.len() {
            continue;
        }
        files[n.file_idx].loc = files[n.file_idx].loc.max(n.line_end);
        if n.kind != SymbolKind::Module {
            files[n.file_idx].sym_count += 1;
            by_file[n.file_idx].push(idx as u32);
        }
    }
    for (fidx, mut list) in by_file.into_iter().enumerate() {
        list.sort_by(|&a, &b| {
            nodes[b as usize]
                .pagerank
                .total_cmp(&nodes[a as usize].pagerank)
                .then_with(|| {
                    nodes[a as usize]
                        .line_start
                        .cmp(&nodes[b as usize].line_start)
                })
                .then_with(|| nodes[a as usize].qualname.cmp(&nodes[b as usize].qualname))
        });
        list.truncate(3);
        files[fidx].rep_syms = list;
    }
}

type CsrAdjacency = (Vec<u32>, Vec<CsrEdge>, Vec<u32>, Vec<CsrEdge>);

fn load_edges(conn: &Connection, n: usize, id_to_idx: &HashMap<i64, u32>) -> Result<CsrAdjacency> {
    let mut out_counts = vec![0u32; n];
    let mut in_counts = vec![0u32; n];
    let mut raw: Vec<(u32, u32, EdgeKind, bool, i64)> = Vec::new();
    let mut stmt = conn.prepare(
        "SELECT src_id, dst_id, kind, confidence, site_line FROM edges WHERE dst_id IS NOT NULL",
    )?;
    let mut rows = stmt.query([])?;
    while let Some(r) = rows.next()? {
        let src_id: i64 = r.get(0)?;
        let dst_id: i64 = r.get(1)?;
        let kind_s = r.get_ref(2)?.as_str().map_err(rusqlite::Error::from)?;
        let conf_s = r.get_ref(3)?.as_str().map_err(rusqlite::Error::from)?;
        let site_line: i64 = r.get(4)?;
        let Some(kind) = EdgeKind::parse(kind_s) else {
            continue;
        };
        let (Some(&u), Some(&v)) = (id_to_idx.get(&src_id), id_to_idx.get(&dst_id)) else {
            continue;
        };
        if u == v {
            continue;
        }
        let ambiguous = Confidence::parse(conf_s) == Some(Confidence::Ambiguous);
        out_counts[u as usize] += 1;
        in_counts[v as usize] += 1;
        raw.push((u, v, kind, ambiguous, site_line));
    }

    let mut out_offsets = vec![0u32; n + 1];
    let mut in_offsets = vec![0u32; n + 1];
    for i in 0..n {
        out_offsets[i + 1] = out_offsets[i] + out_counts[i];
        in_offsets[i + 1] = in_offsets[i] + in_counts[i];
    }

    let total = raw.len();
    let mut out_edges = vec![
        CsrEdge {
            peer: 0,
            kind: EdgeKind::Calls,
            ambiguous: false,
            site_line: 0,
        };
        total
    ];
    let mut in_edges = out_edges.clone();
    let mut out_pos = out_offsets[..n].to_vec();
    let mut in_pos = in_offsets[..n].to_vec();

    for (u, v, kind, ambiguous, site_line) in raw {
        let op = out_pos[u as usize] as usize;
        out_edges[op] = CsrEdge {
            peer: v,
            kind,
            ambiguous,
            site_line,
        };
        out_pos[u as usize] += 1;

        let ip = in_pos[v as usize] as usize;
        in_edges[ip] = CsrEdge {
            peer: u,
            kind,
            ambiguous,
            site_line,
        };
        in_pos[v as usize] += 1;
    }

    Ok((out_offsets, out_edges, in_offsets, in_edges))
}

fn load_co_changes(
    conn: &Connection,
    path_to_file: &HashMap<String, usize>,
) -> Result<Vec<CoChangeEdge>> {
    let mut stmt = conn.prepare(
        "SELECT src_path, dst_path, co_count, prob FROM co_changes ORDER BY src_path, dst_path",
    )?;
    let mut out = Vec::new();
    let rows = stmt.query_map([], |r| {
        Ok((
            r.get::<_, String>(0)?,
            r.get::<_, String>(1)?,
            r.get::<_, i64>(2)?,
            r.get::<_, f64>(3)?,
        ))
    })?;
    for row in rows {
        let (src, dst, co_count, prob) = row?;
        if let (Some(&src_file), Some(&dst_file)) = (path_to_file.get(&src), path_to_file.get(&dst))
        {
            if src_file != dst_file {
                out.push(CoChangeEdge {
                    src_file,
                    dst_file,
                    co_count,
                    prob,
                });
            }
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::contract_subsystem;

    #[test]
    fn contract_subsystem_collapses_rust_and_python_facades() {
        assert_eq!(contract_subsystem("src/query.rs"), "src/query");
        assert_eq!(contract_subsystem("src/query/ppr.rs"), "src/query");
        assert_eq!(contract_subsystem("src/query/arch/cycles.rs"), "src/query");
        assert_eq!(contract_subsystem("src/lib.rs"), "src/lib");
        assert_eq!(contract_subsystem("pkg/__init__.py"), "pkg");
        assert_eq!(contract_subsystem("pkg/sub.py"), "pkg");
        assert_eq!(contract_subsystem("web/index.ts"), "web");
        assert_eq!(contract_subsystem("web/app.ts"), "web");
    }

    #[test]
    fn csr_cache_hits_and_invalidates_on_build() {
        let root = crate::db::test_support::temp_root("csr-cache");
        crate::db::test_support::write_file(root.join("a.py"), b"def f():\n    return 1\n")
            .unwrap();
        crate::build::run_build(Some(&root), false, 0.05).unwrap();
        let conn1 = crate::db::open_for_query(&root).unwrap();
        // Other unit tests run in parallel and call `run_build`, which bumps
        // `MCP_CACHE_EPOCH` and evicts the single global CSR slot between calls.
        let mut hit = false;
        let mut g1 = super::CsrGraph::load_cached(&root, &conn1).unwrap();
        for _ in 0..8 {
            let g2 = super::CsrGraph::load_cached(&root, &conn1).unwrap();
            if std::sync::Arc::ptr_eq(&g1, &g2) {
                hit = true;
                break;
            }
            g1 = g2;
        }
        assert!(hit, "expected CSR cache hit across consecutive loads");

        crate::db::test_support::write_file(
            root.join("a.py"),
            b"def f():\n    return 1\ndef g():\n    return f()\n",
        )
        .unwrap();
        crate::build::run_build(Some(&root), false, 0.05).unwrap();
        let conn2 = crate::db::open_for_query(&root).unwrap();
        let g3 = super::CsrGraph::load_cached(&root, &conn2).unwrap();
        assert!(!std::sync::Arc::ptr_eq(&g1, &g3));
        assert!(g3.nodes.len() > g1.nodes.len());
    }
}
