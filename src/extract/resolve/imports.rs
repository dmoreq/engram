//! Import-edge emission: star-import binding, alias maps, dedup, and
//! Python import reconciliation against module indexes.

use super::*;

/// per-kind counters.
pub(super) struct ImportEmitter<'a> {
    pub(super) t: &'a Tables,
    pub(super) edges: Vec<NewEdge>,
    pub(super) unresolved: Vec<UnresolvedSite>,
    pub(super) fi: usize,
    pub(super) module_sym_idx: usize,
}

pub(super) fn emit_import_edges(ctx: EmitCtx<'_>) {
    let all_imports: Vec<Vec<ImportEdgeCandidate>> = ctx
        .t
        .file_ctx
        .iter_mut()
        .map(|f| std::mem::take(&mut f.import_edges))
        .collect();
    let workers = crate::parse::default_worker_count()
        .min(8)
        .min(all_imports.len());
    if all_imports.len() >= 1024 && workers > 1 {
        let t_ref: &Tables = ctx.t;
        let chunk_size = all_imports.len().div_ceil(workers);
        let chunks: Vec<Vec<(Vec<NewEdge>, Vec<UnresolvedSite>)>> = std::thread::scope(|s| {
            let handles: Vec<_> = all_imports
                .chunks(chunk_size)
                .enumerate()
                .map(|(ci, chunk)| {
                    let base_fi = ci * chunk_size;
                    s.spawn(move || {
                        chunk
                            .iter()
                            .enumerate()
                            .map(|(off, cands)| emit_file_imports(t_ref, base_fi + off, cands))
                            .collect()
                    })
                })
                .collect();
            handles
                .into_iter()
                .map(|h| h.join().expect("emit_import_edges worker panicked"))
                .collect()
        });
        for chunk in chunks {
            for (edges, unres) in chunk {
                ctx.t.edges.extend(edges);
                ctx.unresolved_calls.extend(unres);
            }
        }
        return;
    }
    for (fi, cands) in all_imports.iter().enumerate() {
        let (edges, unres) = emit_file_imports(ctx.t, fi, cands);
        ctx.t.edges.extend(edges);
        ctx.unresolved_calls.extend(unres);
    }
}

fn emit_file_imports(
    t: &Tables,
    fi: usize,
    cands: &[ImportEdgeCandidate],
) -> (Vec<NewEdge>, Vec<UnresolvedSite>) {
    let mut emitter = ImportEmitter {
        t,
        edges: Vec::new(),
        unresolved: Vec::new(),
        fi,
        module_sym_idx: t.file_ctx[fi].module_sym_idx,
    };
    for c in cands {
        match &c.target {
            ImportTarget::Symbol { module, name } => emitter.symbol(module, name, c.line),
            ImportTarget::Module { path } => emitter.module(path, c.line),
            ImportTarget::ModuleRoot { path } => emitter.module_root(path, c.line),
        }
    }
    (emitter.edges, emitter.unresolved)
}

impl ImportEmitter<'_> {
    /// Push one import edge (resolved or ambiguous).
    fn push_edge(
        &mut self,
        dst: Option<usize>,
        dst_name: &str,
        confidence: Confidence,
        line: usize,
    ) {
        self.edges.push(NewEdge {
            src_idx: self.module_sym_idx,
            dst_idx: dst,
            dst_name: dst_name.to_string(),
            kind: EdgeKind::Imports,
            confidence,
            site_line: line,
        });
    }

    /// Record one import site that resolved to no symbol.
    fn push_unresolved(&mut self, name: &str, line: usize) {
        self.unresolved.push(UnresolvedSite {
            file_idx: self.fi,
            name: name.to_string(),
            kind: EdgeSiteKind::Import,
            site_line: line,
        });
    }

    fn symbol(&mut self, module: &str, name: &str, line: usize) {
        let dst_name = format!("{module}.{name}");
        // Decide from the borrowed table first: `dsts` borrows `by_mod_name`
        // and the push helpers borrow the whole emitter.
        enum Decision {
            Skip,
            Edge(Option<usize>, Confidence),
            Fallback,
        }
        let decision = match self.t.mod_child(module, name) {
            Some([]) => Decision::Skip,
            Some(dsts) if dsts.len() > 1 => Decision::Edge(None, Confidence::Ambiguous),
            Some(dsts) => match dsts.first() {
                Some(&dst) => Decision::Edge(Some(dst), Confidence::Extracted),
                None => Decision::Skip,
            },
            None => Decision::Fallback,
        };
        match decision {
            Decision::Skip => {}
            Decision::Edge(dst, confidence) => {
                if dst != Some(self.module_sym_idx) {
                    self.push_edge(dst, &dst_name, confidence, line);
                }
            }
            Decision::Fallback => self.resolve_symbol_fallback(module, name, &dst_name, line),
        }
    }

    fn resolve_symbol_fallback(&mut self, module: &str, name: &str, dst_name: &str, line: usize) {
        // `use crate::a::b` where b is a submodule: the symbol candidate
        // resolves to the module symbol.
        let module_dst = self.t.by_qualname.get(dst_name).and_then(|dsts| {
            dsts.iter()
                .copied()
                .find(|&i| self.t.symbols[i].kind == SymbolKind::Module)
        });
        if let Some(dst) = module_dst {
            if dst != self.module_sym_idx {
                self.push_edge(Some(dst), dst_name, Confidence::Extracted, line);
            }
            return;
        }
        let mut seen = super::BindingSeen::new();
        match super::follow_binding(self.t, (module, name), 0, &mut seen, dst_name) {
            Some(Outcome::Extracted(dst)) if dst != self.module_sym_idx => {
                self.push_edge(Some(dst), dst_name, Confidence::Extracted, line);
            }
            Some(Outcome::Extracted(_)) => {}
            Some(Outcome::Ambiguous(_)) => {
                self.push_edge(None, dst_name, Confidence::Ambiguous, line);
            }
            _ => {
                if !is_stdlib_module(self.t.file_ctx[self.fi].lang, module) {
                    self.push_unresolved(dst_name, line);
                }
            }
        }
    }

    fn is_star(&self, path: &str, site_line: usize) -> bool {
        self.t.file_ctx[self.fi]
            .bindings
            .stars
            .iter()
            .any(|(m, line)| m == path && *line == site_line)
    }

    fn module(&mut self, path: &str, site_line: usize) {
        if self.is_star(path, site_line) {
            return; // the star edge below is the canonical one
        }
        if let Some(dsts) = self.t.by_qualname.get(path) {
            let modules: Vec<usize> = dsts
                .iter()
                .copied()
                .filter(|&i| self.t.symbols[i].kind == SymbolKind::Module)
                .collect();
            let others: Vec<usize> = dsts
                .iter()
                .copied()
                .filter(|&i| self.t.symbols[i].kind != SymbolKind::Module)
                .collect();
            let candidates = if modules.is_empty() {
                &others
            } else {
                &modules
            };
            match candidates.as_slice() {
                [dst] => {
                    // A module importing itself emits no edge (the module
                    // symbol is already the source of every edge in it).
                    if *dst != self.module_sym_idx {
                        self.push_edge(Some(*dst), path, Confidence::Extracted, site_line);
                    }
                }
                [] => {}
                _ => {
                    // Duplicate module/symbol candidates are
                    // genuinely ambiguous; never pick one by
                    // fresh/carried insertion order.
                    self.push_edge(None, path, Confidence::Ambiguous, site_line);
                }
            }
        } else if !is_stdlib_module(self.t.file_ctx[self.fi].lang, path) {
            self.push_unresolved(path, site_line);
        }
    }

    fn module_root(&mut self, path: &str, site_line: usize) {
        // Star imports use ModuleRoot as their edge target: AMBIGUOUS
        // edge to the module symbol (spec). Plain `import x` emits no
        // edge; resolution happens at call time.
        if !self.is_star(path, site_line) {
            return;
        }
        let dst = self.t.by_qualname.get(path).and_then(|dsts| {
            dsts.iter()
                .copied()
                .find(|&i| self.t.symbols[i].kind == SymbolKind::Module)
        });
        match dst {
            Some(dst) if dst != self.module_sym_idx => {
                self.push_edge(Some(dst), path, Confidence::Ambiguous, site_line);
            }
            None => self.push_unresolved(path, site_line),
            _ => {}
        }
    }
}

/// Deduplicate import edges and reconcile unresolved import candidates: a
/// statement that resolved by any candidate is not unresolved.
pub(super) fn dedup_import_edges(t: &mut Tables, unresolved_calls: &mut Vec<UnresolvedSite>) {
    let mut seen_edges: HashSet<(usize, Option<usize>, String, usize)> = HashSet::new();
    t.edges.retain(|e| {
        e.kind != EdgeKind::Imports
            || seen_edges.insert((e.src_idx, e.dst_idx, e.dst_name.to_string(), e.site_line))
    });
    let mut resolved: HashSet<(usize, usize, String)> = HashSet::new();
    for e in &t.edges {
        if e.kind == EdgeKind::Imports {
            let fi = t.symbols[e.src_idx].file_idx;
            resolved.insert((fi, e.site_line, e.dst_name.to_string()));
        }
    }
    unresolved_calls.retain(|u| {
        u.kind != EdgeSiteKind::Import
            || !resolved.contains(&(u.file_idx, u.site_line, u.name.to_string()))
    });
    let mut seen_unresolved: HashSet<(usize, String, EdgeSiteKind, usize)> = HashSet::new();
    unresolved_calls
        .retain(|u| seen_unresolved.insert((u.file_idx, u.name.to_string(), u.kind, u.site_line)));
}

/// Python `from pkg import mod`: the child edge `pkg.mod` is canonical when
/// the imported name itself resolves as a module, so drop the redundant
/// parent `pkg` edge. Keep the parent when the same statement also imports a
/// non-module symbol from it (`from pkg import mod, func`).
pub(super) fn reconcile_python_imports(t: &mut Tables) {
    let mut module_children: HashSet<(usize, usize, String)> = HashSet::new();
    let mut symbol_children: HashSet<(usize, usize, String)> = HashSet::new();
    for e in &t.edges {
        if e.kind != EdgeKind::Imports {
            continue;
        }
        let fi = t.symbols[e.src_idx].file_idx;
        if t.file_ctx.get(fi).is_none_or(|f| f.lang != Lang::Python) {
            continue;
        }
        let Some(dst) = e.dst_idx else { continue };
        let Some((parent, _)) = e.dst_name.rsplit_once('.') else {
            continue;
        };
        let key = (fi, e.site_line, parent.to_string());
        if t.symbols[dst].kind == SymbolKind::Module {
            module_children.insert(key);
        } else {
            symbol_children.insert(key);
        }
    }
    t.edges.retain(|e| {
        if e.kind != EdgeKind::Imports {
            return true;
        }
        let fi = t.symbols[e.src_idx].file_idx;
        if t.file_ctx.get(fi).is_none_or(|f| f.lang != Lang::Python) {
            return true;
        }
        let Some(dst) = e.dst_idx else { return true };
        if t.symbols[dst].kind != SymbolKind::Module {
            return true;
        }
        let fctx = &t.file_ctx[fi];
        let key = (fi, e.site_line, e.dst_name.to_string());
        let parent_candidate = fctx
            .bindings
            .from_import_parents
            .contains(&(e.site_line, e.dst_name.to_string()));
        !parent_candidate || !module_children.contains(&key) || symbol_children.contains(&key)
    });
}

fn collect_python_src_roots(t: &Tables) -> HashSet<String> {
    if t.module_paths.contains("src") {
        return HashSet::new();
    }
    let root_pkgs: HashSet<&str> = t
        .module_paths
        .iter()
        .filter(|m| !m.starts_with("src."))
        .filter_map(|m| m.split('.').next())
        .collect();
    let mut roots = HashSet::new();
    for m in &t.module_paths {
        let Some(rest) = m.strip_prefix("src.") else {
            continue;
        };
        if rest.ends_with(".html") || rest.ends_with(".css") || rest.ends_with(".svg") {
            continue;
        }
        if let Some(&fi) = t.file_by_module.get(m) {
            if t.file_ctx[fi].lang != Lang::Python {
                continue;
            }
        }
        let Some(pkg) = rest.split('.').next() else {
            continue;
        };
        if !pkg.is_empty() && !root_pkgs.contains(pkg) && !is_stdlib_module(Lang::Python, pkg) {
            roots.insert(pkg.to_string());
        }
    }
    roots
}

fn rewrite_python_target(target: &mut ImportTarget, src_roots: &HashSet<String>) {
    let head = match target {
        ImportTarget::Module { path } | ImportTarget::ModuleRoot { path } => path,
        ImportTarget::Symbol { module, .. } => module,
    };
    let top = head.split('.').next().unwrap_or("");
    if src_roots.contains(top) {
        *head = format!("src.{head}");
    }
}

/// Normalize Python imports that target packages under a `src/` layout
/// (`src/<pkg>/...` without `src/__init__.py`) so `from <pkg>.x import y`
/// resolves to `src.<pkg>.x.y`.
pub(super) fn normalize_python_src_layout_imports(t: &mut Tables) {
    let src_roots = collect_python_src_roots(t);
    if src_roots.is_empty() {
        return;
    }
    for fctx in &mut t.file_ctx {
        if fctx.lang != Lang::Python {
            continue;
        }
        for edge in &mut fctx.import_edges {
            rewrite_python_target(&mut edge.target, &src_roots);
        }
        for entries in fctx.bindings.aliases.values_mut() {
            for (_, target) in entries {
                rewrite_python_target(target, &src_roots);
            }
        }
        for (module, _) in &mut fctx.bindings.stars {
            let top = module.split('.').next().unwrap_or("");
            if src_roots.contains(top) {
                *module = format!("src.{module}");
            }
        }
        let parents = std::mem::take(&mut fctx.bindings.from_import_parents);
        fctx.bindings.from_import_parents = parents
            .into_iter()
            .map(|(line, module)| {
                let top = module.split('.').next().unwrap_or("");
                if src_roots.contains(top) {
                    (line, format!("src.{module}"))
                } else {
                    (line, module)
                }
            })
            .collect();
    }
}
