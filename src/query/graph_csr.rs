//! Shared flat Compressed Sparse Row (CSR) graph loaded once per query from
//! SQLite (`symbols`, `files`, `edges`, `co_changes`).
//!
//! Shared by `ppr.rs` (task-seeded localization) and `arch/` (network health,
//! cycles, coupling, modularity violations, slimming, and communities).

use std::collections::HashMap;

use rusqlite::Connection;

use crate::error::Result;
use crate::extract::{Confidence, EdgeKind, SymbolKind};

#[derive(Debug, Clone)]
pub(crate) struct CsrNode {
    pub id: i64,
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
}

impl CsrGraph {
    pub fn load(conn: &Connection) -> Result<Self> {
        let (mut files, path_to_file) = load_files(conn)?;
        let (nodes, id_to_idx) = load_nodes(conn, &path_to_file)?;
        populate_file_reps(&nodes, &mut files);
        let (out_offsets, out_edges, in_offsets, in_edges) =
            load_edges(conn, nodes.len(), &id_to_idx)?;
        let co_changes = load_co_changes(conn, &path_to_file)?;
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
        "SELECT id, kind, name, qualname, file_path, line_start, line_end, is_test, ast_flags, pagerank, cyclomatic
         FROM symbols
         ORDER BY id ASC",
    )?;
    let mut nodes = Vec::new();
    let mut id_to_idx = HashMap::new();
    let rows = stmt.query_map([], |r| {
        Ok((
            r.get::<_, i64>(0)?,
            r.get::<_, String>(1)?,
            r.get::<_, String>(2)?,
            r.get::<_, String>(3)?,
            r.get::<_, String>(4)?,
            r.get::<_, i64>(5)?,
            r.get::<_, i64>(6)?,
            r.get::<_, i64>(7)? != 0,
            r.get::<_, i64>(8)?.max(0) as u32,
            r.get::<_, f64>(9)?,
            r.get::<_, i64>(10)?,
        ))
    })?;
    for row in rows {
        let (
            id,
            kind_s,
            name,
            qualname,
            file_path,
            line_start,
            line_end,
            is_test,
            ast_flags,
            pagerank,
            cyclomatic,
        ) = row?;
        let Some(kind) = SymbolKind::parse(&kind_s) else {
            continue;
        };
        let file_idx = path_to_file.get(&file_path).copied().unwrap_or(usize::MAX);
        let idx = nodes.len() as u32;
        id_to_idx.insert(id, idx);
        nodes.push(CsrNode {
            id,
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
    let rows = stmt.query_map([], |r| {
        Ok((
            r.get::<_, i64>(0)?,
            r.get::<_, i64>(1)?,
            r.get::<_, String>(2)?,
            r.get::<_, String>(3)?,
            r.get::<_, i64>(4)?,
        ))
    })?;
    for row in rows {
        let (src_id, dst_id, kind_s, conf_s, site_line) = row?;
        let Some(kind) = EdgeKind::parse(&kind_s) else {
            continue;
        };
        let (Some(&u), Some(&v)) = (id_to_idx.get(&src_id), id_to_idx.get(&dst_id)) else {
            continue;
        };
        if u == v {
            continue;
        }
        let ambiguous = Confidence::parse(&conf_s) == Some(Confidence::Ambiguous);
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
}
