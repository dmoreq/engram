//! Cross-language web reference resolution: JS DOM/CSS lookups -> HTML/SVG
//! elements -> CSS selectors, plus CSS custom properties and `@keyframes`.
//!
//! Every web edge is `calls`-kind so the existing graph surfaces (`impact`,
//! `callers`) answer "what breaks if I rename this element/selector" without a
//! new edge vocabulary. A reference with several static targets stays
//! AMBIGUOUS with no destination instead of picking one; a reference with no
//! target emits nothing (`elements` can be created dynamically by JS, so a miss
//! is not an unresolved-call gap).

use std::collections::{HashMap, HashSet};

use super::*;

/// Quick lookup tables over the merged symbol set, one per anchor family.
#[derive(Default)]
struct WebIndex {
    html_ids: HashMap<String, Vec<usize>>,
    html_classes: HashMap<String, Vec<usize>>,
    css_ids: HashMap<String, Vec<usize>>,
    css_classes: HashMap<String, Vec<usize>>,
    css_vars: HashMap<String, Vec<usize>>,
    css_keyframes: HashMap<String, Vec<usize>>,
}

impl WebIndex {
    fn build(t: &Tables) -> Self {
        let mut index = WebIndex::default();
        for (idx, sym) in t.symbols.iter().enumerate() {
            match sym.kind {
                SymbolKind::Element => match sym.name.chars().next() {
                    Some('#') => index
                        .html_ids
                        .entry(sym.name.clone())
                        .or_default()
                        .push(idx),
                    Some('.') => index
                        .html_classes
                        .entry(sym.name.clone())
                        .or_default()
                        .push(idx),
                    _ => {}
                },
                SymbolKind::Selector => match sym.name.chars().next() {
                    Some('#') => index.css_ids.entry(sym.name.clone()).or_default().push(idx),
                    Some('.') => index
                        .css_classes
                        .entry(sym.name.clone())
                        .or_default()
                        .push(idx),
                    _ => {}
                },
                SymbolKind::StyleVar if sym.name.starts_with("--") => {
                    index
                        .css_vars
                        .entry(sym.name.clone())
                        .or_default()
                        .push(idx);
                }
                SymbolKind::StyleVar if sym.qualname.contains(".keyframes.") => {
                    index
                        .css_keyframes
                        .entry(sym.name.clone())
                        .or_default()
                        .push(idx);
                }
                _ => {}
            }
        }
        index
    }

    /// Destination candidates for one reference. Markup prefers CSS anchors
    /// and falls back to element symbols (so `<use href="x.svg#icon">` reaches
    /// the SVG element); scripts prefer element symbols and fall back to CSS
    /// for classes/ids declared only in a stylesheet; styles look up only
    /// custom properties and keyframes.
    fn targets(&self, origin: WebOrigin, kind: WebRefKind, target: &str) -> Vec<usize> {
        let (first, fallback) = match (origin, kind) {
            (WebOrigin::Markup, WebRefKind::DomId) => (&self.css_ids, &self.html_ids),
            (WebOrigin::Markup, WebRefKind::DomClass) => (&self.css_classes, &self.html_classes),
            (WebOrigin::Markup, _) => return Vec::new(),
            (WebOrigin::Script, WebRefKind::DomId) => (&self.html_ids, &self.css_ids),
            (WebOrigin::Script, WebRefKind::DomClass) => (&self.html_classes, &self.css_classes),
            (WebOrigin::Script, WebRefKind::CssVar) => return lookup(&self.css_vars, target),
            (WebOrigin::Script, WebRefKind::CssKeyframe) => {
                return lookup(&self.css_keyframes, target)
            }
            (WebOrigin::Style, WebRefKind::CssVar) => return lookup(&self.css_vars, target),
            (WebOrigin::Style, WebRefKind::CssKeyframe) => {
                return lookup(&self.css_keyframes, target)
            }
            (WebOrigin::Style, _) => return Vec::new(),
        };
        let hits = lookup(first, target);
        if hits.is_empty() {
            lookup(fallback, target)
        } else {
            hits
        }
    }
}

fn lookup(map: &HashMap<String, Vec<usize>>, target: &str) -> Vec<usize> {
    map.get(target).cloned().unwrap_or_default()
}

/// Resolve every file's web references into `calls` edges.
pub(super) fn resolve_web_refs(t: &mut Tables) {
    let index = WebIndex::build(t);
    let mut edges: Vec<NewEdge> = Vec::new();
    let mut seen: HashSet<(usize, Option<usize>, String, usize)> = HashSet::new();
    for fctx in &t.file_ctx {
        for reference in &fctx.web_refs {
            let Some(src_idx) = source_symbol_idx(t, fctx, &reference.src_qualname) else {
                continue;
            };
            let mut dsts: Vec<usize> = index
                .targets(reference.origin, reference.kind, &reference.target)
                .into_iter()
                .filter(|&dst| dst != src_idx)
                .collect();
            // Scoped references (`<use href="x.svg#id">`) only match symbols
            // declared in the referenced module.
            if let Some(scope) = &reference.scope {
                dsts.retain(|&dst| web_symbol_module(&t.symbols[dst].qualname) == scope);
            }
            let (dst_idx, dst_name) = match dsts.as_slice() {
                [] => continue,
                [only] => (Some(*only), t.symbols[*only].qualname.clone()),
                _ => (None, reference.target.clone()),
            };
            let key = (src_idx, dst_idx, dst_name.clone(), reference.line);
            if !seen.insert(key) {
                continue;
            }
            edges.push(NewEdge {
                src_idx,
                dst_idx,
                dst_name,
                kind: EdgeKind::Calls,
                confidence: if dst_idx.is_some() {
                    Confidence::Extracted
                } else {
                    Confidence::Ambiguous
                },
                site_line: reference.line,
            });
        }
    }
    t.edges.extend(edges);
}

/// The owning module of a web symbol: `m.#id` -> `m`, `m.class.x` -> `m`.
fn web_symbol_module(qualname: &str) -> &str {
    match qualname.split_once(".class.") {
        Some((module, _)) => module,
        None => qualname
            .rsplit_once('.')
            .map(|(m, _)| m)
            .unwrap_or(qualname),
    }
}

/// Find the symbol a web reference originates from (scoped to its own file so
/// two files sharing a qualname stay distinct).
fn source_symbol_idx(t: &Tables, fctx: &FileCtx, qualname: &str) -> Option<usize> {
    let file_idx = t.symbols[fctx.module_sym_idx].file_idx;
    t.by_qualname
        .get(qualname)
        .and_then(|idxs| {
            idxs.iter()
                .copied()
                .find(|&idx| t.symbols[idx].file_idx == file_idx)
        })
        .or(Some(fctx.module_sym_idx))
}
