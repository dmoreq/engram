//! Inherit-edge emission and symbol table indexing: parent-module and
//! method-class registration plus ambiguous-inherit edge creation.

use super::*;

/// Index one symbol under its parent module (Python bare-name visibility).
/// Rust inline `mod` members are scoped as methods, but their parent is a
/// module; they are importable/callable bare names. The parent is already
/// in `by_qualname` (symbols are processed in order), so its kind is one
/// lookup instead of a reverse scan. The symbol's own fields are read back
pub(super) fn index_parent_module(t: &mut Tables, idx: usize, module: &str) {
    let sym = &t.symbols[idx];
    let (name, qualname, kind) = (sym.name.as_str(), sym.qualname.as_str(), sym.kind);
    let direct_child = is_direct_child(module, name, qualname);
    let parent_qn_kind = qualname.rsplit_once('.').map(|(parent, _)| {
        let parent_kind = t
            .by_qualname
            .get(parent)
            .and_then(|v| v.last())
            .map(|i| t.symbols[*i].kind);
        (parent.to_string(), parent_kind)
    });
    match parent_qn_kind {
        // Any direct child of a module is a bare-name candidate, even when
        // Rust inline `mod` scopes it as a method.
        Some((parent, Some(SymbolKind::Module))) => {
            t.by_mod_name
                .entry(parent)
                .or_default()
                .entry(name.to_string())
                .or_default()
                .push(idx);
        }
        // A child module whose parent module symbol is registered later (file
        // order): derive the parent from the qualname itself so `pkg.sub`
        // stays importable regardless of processing order.
        _ if kind == SymbolKind::Module && qualname.contains('.') => {
            let parent = qualname
                .rsplit_once('.')
                .map(|(p, _)| p.to_string())
                .unwrap_or_default();
            t.by_mod_name
                .entry(parent)
                .or_default()
                .entry(name.to_string())
                .or_default()
                .push(idx);
        }
        _ if direct_child && kind != SymbolKind::Method => {
            t.by_mod_name
                .entry(module.to_string())
                .or_default()
                .entry(name.to_string())
                .or_default()
                .push(idx);
        }
        _ => {}
    }
}

/// Index one method under its bare name and its class (the MRO walks), and
/// make sure every class qualname owns a method map.
pub(super) fn index_method_class(
    t: &mut Tables,
    idx: usize,
    name: &str,
    qualname: &str,
    kind: SymbolKind,
) {
    if kind == SymbolKind::Method {
        let class_qn = qualname
            .rsplit_once('.')
            .map(|(p, _)| p.to_string())
            .unwrap_or_default();
        t.methods_by_name
            .entry(name.to_string())
            .or_default()
            .push(idx);
        t.class_methods
            .entry(class_qn)
            .or_default()
            .entry(name.to_string())
            .or_default()
            .push(idx);
    }
    if kind == SymbolKind::Class {
        t.class_methods.entry(qualname.to_string()).or_default();
    }
}

/// The kinds that can carry an inheritance edge: classes, traits, and
/// interfaces share the base/MRO machinery.
pub(super) fn is_class_kind(kind: SymbolKind) -> bool {
    matches!(
        kind,
        SymbolKind::Class | SymbolKind::Trait | SymbolKind::Interface
    )
}

/// Borrowed emit context shared by the edge emitters: the resolver tables plus
/// the unresolved-site sink travel as one value (the CallCtx pattern) instead
/// of a loose `(&mut Tables, &mut Vec<UnresolvedSite>)` pair.
pub(super) struct EmitCtx<'a> {
    pub(super) t: &'a mut Tables,
    pub(super) unresolved_calls: &'a mut Vec<UnresolvedSite>,
}

/// Resolve one base chain and emit its `inherits` edge or its unresolved
/// site. Returns the resolved base qualname when the edge is unambiguous;
/// callers decide whether it joins the MRO table (`class_bases`: fresh
/// declarations do, interface implements lists do not).
pub(super) fn emit_inherit_edge(
    ctx: &mut EmitCtx<'_>,
    src_idx: usize,
    chain: &[String],
    site_line: usize,
) -> Option<String> {
    let class_file = ctx.t.symbols[src_idx].file_idx;
    let src_qn = ctx.t.symbols[src_idx].qualname.clone();
    match resolve_base_chain(ctx.t, class_file, chain, &src_qn) {
        BaseChain::Unique(qn) => {
            if let Some(dst) = unique_class_index(ctx.t, &qn) {
                ctx.t.edges.push(NewEdge {
                    src_idx,
                    dst_idx: Some(dst),
                    dst_name: qn.clone(),
                    kind: EdgeKind::Inherits,
                    confidence: Confidence::Extracted,
                    site_line,
                });
                return Some(qn);
            }
        }
        BaseChain::Ambiguous(qn) => {
            // Several class-kind symbols share the base qualname: keep the
            // relation visible as an AMBIGUOUS dst-less edge instead of
            // silently collapsing the site into a plain unresolved row.
            ctx.t.edges.push(NewEdge {
                src_idx,
                dst_idx: None,
                dst_name: qn.clone(),
                kind: EdgeKind::Inherits,
                confidence: Confidence::Ambiguous,
                site_line,
            });
        }
        BaseChain::NotFound => {}
    }
    ctx.unresolved_calls.push(UnresolvedSite {
        file_idx: class_file,
        name: chain.join("."),
        kind: EdgeSiteKind::Inherit,
        site_line,
    });
    None
}

/// MRO walk, level by level: fast-path level 0 with `&str` (zero allocs when
/// the class defines the method or has no bases); BFS up to 6 levels otherwise.
pub(super) fn mro_bfs<T>(
    t: &Tables,
    class_qn: &str,
    mut lookup: impl FnMut(&str) -> Vec<T>,
) -> Vec<T> {
    let direct = lookup(class_qn);
    if !direct.is_empty() {
        return direct;
    }
    let Some(bases) = t.class_bases.get(class_qn) else {
        return Vec::new();
    };
    let mut level = bases.clone();
    let mut seen = HashSet::from([class_qn.to_string()]);
    for _ in 0..5 {
        let mut next = Vec::new();
        let mut found = Vec::new();
        for qn in &level {
            if !seen.insert(qn.clone()) {
                continue;
            }
            let hits = lookup(qn);
            if !hits.is_empty() {
                found.extend(hits);
            } else if let Some(bases) = t.class_bases.get(qn) {
                next.extend(bases.iter().cloned());
            }
        }
        if !found.is_empty() || next.is_empty() {
            return found;
        }
        level = next;
    }
    Vec::new()
}

pub(super) fn mro_outcome(t: &Tables, class_qn: &str, method: &str) -> Outcome {
    let found = mro_bfs(t, class_qn, |qn| {
        t.class_methods
            .get(qn)
            .and_then(|m| m.get(method))
            .cloned()
            .unwrap_or_default()
    });
    match found.len() {
        0 => Outcome::Unresolved,
        1 => Outcome::Extracted(found[0]),
        _ => Outcome::Ambiguous(format!("{class_qn}.{method}")),
    }
}

fn find_file_symbol(t: &Tables, qualname: &str, file_idx: usize) -> Option<usize> {
    t.by_qualname
        .get(qualname)?
        .iter()
        .copied()
        .find(|&i| t.symbols[i].file_idx == file_idx)
}

fn emit_type_ref_edge(
    edges: &mut Vec<NewEdge>,
    t: &Tables,
    src_idx: usize,
    class_qn: String,
    site_line: usize,
    seen: Option<&mut HashSet<usize>>,
) {
    let Some(cidx) = unique_class_index(t, &class_qn) else {
        return;
    };
    if let Some(seen) = seen {
        if !seen.insert(cidx) {
            return;
        }
    }
    edges.push(NewEdge {
        src_idx,
        dst_idx: Some(cidx),
        dst_name: class_qn,
        kind: EdgeKind::TypeRef,
        confidence: Confidence::Extracted,
        site_line,
    });
}

fn resolve_return_type_edges(
    t: &mut Tables,
    fi: usize,
    fctx_file_idx: usize,
    edges: &mut Vec<NewEdge>,
) {
    let ret_items = std::mem::take(&mut t.file_ctx[fi].bindings.return_types);
    for (func_qn, ret_chain) in ret_items {
        let Some(class_qn) = resolve_class_of_chain(t, fi, &ret_chain, &func_qn) else {
            continue;
        };
        t.return_types.insert(func_qn.clone(), class_qn.clone());
        let Some(fidx) = find_file_symbol(t, &func_qn, fctx_file_idx) else {
            continue;
        };
        t.symbols[fidx].return_type = class_qn.clone();
        emit_type_ref_edge(edges, t, fidx, class_qn, t.symbols[fidx].line_start, None);
    }
}

fn resolve_param_type_edges(t: &Tables, fi: usize, fctx_file_idx: usize, edges: &mut Vec<NewEdge>) {
    let param_items: Vec<(String, Vec<Vec<String>>)> = t.file_ctx[fi]
        .bindings
        .params
        .iter()
        .map(|(fq, vars)| (fq.clone(), vars.values().cloned().collect()))
        .collect();
    for (func_qn, chains) in param_items {
        let Some(fidx) = find_file_symbol(t, &func_qn, fctx_file_idx) else {
            continue;
        };
        let mut seen_classes: HashSet<usize> = HashSet::new();
        for ann_chain in chains {
            let Some(class_qn) = resolve_class_of_chain(t, fi, &ann_chain, &func_qn) else {
                continue;
            };
            emit_type_ref_edge(
                edges,
                t,
                fidx,
                class_qn,
                t.symbols[fidx].line_start,
                Some(&mut seen_classes),
            );
        }
    }
}

fn resolve_self_field_edges(
    t: &mut Tables,
    fi: usize,
    edges: &mut Vec<NewEdge>,
    out_fields: &mut Vec<ResolvedClassField>,
) {
    let fctx_file_idx = t.symbols[t.file_ctx[fi].module_sym_idx].file_idx;
    let mod_sym_idx = t.file_ctx[fi].module_sym_idx;
    let sf_items = std::mem::take(&mut t.file_ctx[fi].bindings.self_fields);
    for sf in sf_items {
        let Some(target_qn) = resolve_target_class(
            t,
            fi,
            &sf.target_dotted,
            &sf.class_qn,
            Some(&sf.class_qn),
            sf.site_line,
            0,
        ) else {
            continue;
        };
        t.class_fields
            .entry(sf.class_qn.clone())
            .or_default()
            .insert(sf.field.clone(), target_qn.clone());
        out_fields.push(ResolvedClassField {
            file_idx: fctx_file_idx,
            class_qualname: sf.class_qn.clone(),
            field: sf.field,
            target_qualname: target_qn.clone(),
        });
        let src_idx = unique_class_index(t, &sf.class_qn).unwrap_or(mod_sym_idx);
        emit_type_ref_edge(edges, t, src_idx, target_qn, sf.site_line, None);
    }
}

/// Resolve fresh return types, `self_fields`, and parameter annotations into
/// `Tables`, persisting `symbols.return_type`, `ResolvedClassField`s, and `TypeRef` edges.
pub(super) fn resolve_types_and_fields(t: &mut Tables) -> Vec<ResolvedClassField> {
    let mut out_fields = Vec::new();
    let mut type_ref_edges: Vec<NewEdge> = Vec::new();
    for fi in 0..t.file_ctx.len() {
        let fctx_file_idx = t.symbols[t.file_ctx[fi].module_sym_idx].file_idx;
        resolve_return_type_edges(t, fi, fctx_file_idx, &mut type_ref_edges);
        resolve_param_type_edges(t, fi, fctx_file_idx, &mut type_ref_edges);
    }
    for fi in 0..t.file_ctx.len() {
        resolve_self_field_edges(t, fi, &mut type_ref_edges, &mut out_fields);
    }
    t.edges.extend(type_ref_edges);
    out_fields
}

pub(super) fn maybe_emit_receiver_type_ref(
    t: &mut Tables,
    seen_type_refs: &mut HashSet<(usize, usize)>,
    src_idx: usize,
    receiver_class: Option<String>,
    site_line: usize,
) {
    let Some(class_qn) = receiver_class else {
        return;
    };
    let Some(class_idx) = unique_class_index(t, &class_qn) else {
        return;
    };
    if !seen_type_refs.insert((src_idx, class_idx)) {
        return;
    }
    t.edges.push(NewEdge {
        src_idx,
        dst_idx: Some(class_idx),
        dst_name: class_qn,
        kind: EdgeKind::TypeRef,
        confidence: Confidence::Extracted,
        site_line,
    });
}

pub(super) fn emit_call_outcome(
    ctx: &mut EmitCtx<'_>,
    fi: usize,
    site: &CallSite,
    src_idx: usize,
    outcome: Outcome,
    unresolved_per_file: &mut [usize],
    stats: &mut ExtractStats,
) {
    match outcome {
        Outcome::Extracted(dst) => {
            let (dst_name, ctor) = extracted_edges(ctx.t, dst);
            emit_extracted_call(&mut ctx.t.edges, src_idx, dst, dst_name, ctor, site.line);
        }
        Outcome::Ambiguous(name) => {
            ctx.t.edges.push(ambiguous_edge(src_idx, name, site.line));
        }
        Outcome::Dropped => stats.builtin_dropped += 1,
        Outcome::Unresolved => {
            stats.unresolved_callees += 1;
            unresolved_per_file[fi] += 1;
            ctx.unresolved_calls.push(UnresolvedSite {
                file_idx: fi,
                name: unresolved_site_name(site),
                kind: EdgeSiteKind::Call,
                site_line: site.line,
            });
        }
    }
}

pub(super) fn resolve_reexported_class(
    t: &Tables,
    module: &str,
    name: &str,
    tail: &[String],
) -> Option<String> {
    let qn = format!("{module}.{name}");
    let base_qn = if unique_class_exists(t, &qn) {
        Some(qn)
    } else {
        follow_reexport(t, module, name)
    }?;
    if tail.is_empty() {
        return Some(base_qn);
    }
    let nested = format!("{}.{}", base_qn, tail.join("."));
    unique_class_exists(t, &nested).then_some(nested)
}

/// Follow package re-export chains (`from pkg import Base` where pkg/__init__
/// re-exports it) to the defining class qualname.
pub(super) fn follow_reexport(t: &Tables, module: &str, name: &str) -> Option<String> {
    let mut seen: HashSet<(&str, &str)> = HashSet::new();
    match follow_binding(t, (module, name), 0, &mut seen, name) {
        Some(Outcome::Extracted(idx)) if is_class_kind(t.symbols[idx].kind) => {
            Some(t.symbols[idx].qualname.to_string())
        }
        _ => None,
    }
}

fn collect_file_exports(
    t: &Tables,
    fctx: &FileCtx,
    exports: &mut Vec<ResolvedModuleExport>,
    stars: &mut Vec<ResolvedModuleStar>,
) {
    let file_idx = t.symbols[fctx.module_sym_idx].file_idx;
    for (star_mod, line) in &fctx.bindings.stars {
        let scope = fctx.bindings.star_scope(star_mod, *line);
        if (scope.is_empty() || scope == fctx.module) && star_mod != &fctx.module {
            stars.push(ResolvedModuleStar {
                file_idx,
                module_qualname: fctx.module.clone(),
                star_module: star_mod.clone(),
            });
        }
    }
    for (alias, entries) in &fctx.bindings.aliases {
        for (scope, target) in entries {
            if !scope.is_empty() && scope != &fctx.module {
                continue;
            }
            let ImportTarget::Symbol { module, name } = target else {
                continue;
            };
            let mut seen: HashSet<(&str, &str)> = HashSet::new();
            if let Some(Outcome::Extracted(dst_idx)) =
                follow_binding(t, (module, name), 0, &mut seen, alias)
            {
                exports.push(ResolvedModuleExport {
                    file_idx,
                    module_qualname: fctx.module.clone(),
                    exported_name: alias.clone(),
                    target_sym_idx: dst_idx,
                });
            }
        }
    }
}

pub(super) fn collect_module_exports(
    t: &Tables,
) -> (Vec<ResolvedModuleExport>, Vec<ResolvedModuleStar>) {
    let mut exports = Vec::new();
    let mut stars = Vec::new();
    for fctx in &t.file_ctx {
        collect_file_exports(t, fctx, &mut exports, &mut stars);
    }
    (exports, stars)
}
