//! HTML/SVG extraction: element anchors (`#id`, `.class`), asset imports
//! (`<script src>`, `<link href>`, SVG `<img>/<use>/<object>`), and inline
//! `<script>` / `<style>` blocks parsed with the JS and CSS grammars at the
//! correct source line offset.
//!
//! The same pass serves `Lang::Html` and `Lang::Svg`: an SVG file is XML whose
//! tags and attributes tree-sitter-html already yields.

use std::collections::HashSet;

use super::*;

pub(super) fn extract_html(root: Node<'_>, src: &[u8], fx: &mut FileExtraction) {
    let mut seen: HashSet<String> = HashSet::new();
    let mut stack = vec![root];
    while let Some(node) = stack.pop() {
        match node.kind() {
            "script_element" => {
                visit_script(node, src, fx, &mut seen);
                continue;
            }
            "style_element" => {
                visit_style(node, src, fx, &mut seen);
                continue;
            }
            "start_tag" | "self_closing_tag" => {
                visit_tag(node, src, fx, &mut seen);
                continue;
            }
            _ => {}
        }
        push_named_children(&mut stack, node);
    }
}

fn push_named_children<'a>(stack: &mut Vec<Node<'a>>, node: Node<'a>) {
    let mut cursor = node.walk();
    let children: Vec<Node<'a>> = node.named_children(&mut cursor).collect();
    for child in children.into_iter().rev() {
        stack.push(child);
    }
}

/// One `start_tag` / `self_closing_tag`: id/class anchors plus asset imports.
fn visit_tag(tag: Node<'_>, src: &[u8], fx: &mut FileExtraction, seen: &mut HashSet<String>) {
    let tag_name = named_child(tag, "tag_name")
        .map(|n| text(n, src).to_ascii_lowercase())
        .unwrap_or_default();
    let attrs = attributes(tag, src);
    let line = tag.start_position().row + 1;
    emit_id_class_anchors(&tag_name, &attrs, line, fx, seen);
    emit_asset_import(&tag_name, &attrs, line, fx);
}

/// `id` / `class` anchors of one start tag. Shared by ordinary tags and by
/// `<script>` / `<style>` elements, whose start tag is consumed separately.
fn emit_id_class_anchors(
    tag_name: &str,
    attrs: &[(String, String)],
    line: usize,
    fx: &mut FileExtraction,
    seen: &mut HashSet<String>,
) {
    for (name, value) in attrs {
        match name.as_str() {
            "id" if !value.is_empty() => {
                let anchor = format!("#{value}");
                let qualname = format!("{}.{anchor}", fx.module);
                let signature = format!("<{tag_name}{anchor}>");
                emit_anchor(
                    fx,
                    seen,
                    anchor,
                    qualname,
                    signature,
                    line,
                    WebRefKind::DomId,
                );
            }
            "class" => {
                for class in value.split_whitespace() {
                    let anchor = format!(".{class}");
                    let qualname = format!("{}.class.{class}", fx.module);
                    let signature = format!("<{tag_name}{anchor}>");
                    emit_anchor(
                        fx,
                        seen,
                        anchor,
                        qualname,
                        signature,
                        line,
                        WebRefKind::DomClass,
                    );
                }
            }
            _ => {}
        }
    }
}

fn emit_anchor(
    fx: &mut FileExtraction,
    seen: &mut HashSet<String>,
    name: String,
    qualname: String,
    signature: String,
    line: usize,
    kind: WebRefKind,
) {
    let target = name.clone();
    if seen.insert(qualname.clone()) {
        fx.push_symbol(NewSymbol {
            kind: SymbolKind::Element,
            name,
            qualname: qualname.clone(),
            file_idx: fx.file_idx,
            line_start: line,
            line_end: line,
            signature,
            doc_summary: String::new(),
            is_test: fx.is_test_file,
            return_type: String::new(),
            ..Default::default()
        });
    }
    // Every element occurrence references the CSS selector it matches, even
    // when the symbol itself was already deduplicated for this file.
    fx.bindings
        .web_refs
        .push(WebRef::new(line, qualname, WebOrigin::Markup, kind, target));
}

/// `<script src>` -> JS module; `<link rel=stylesheet|modulepreload>` -> CSS/JS;
/// SVG `<img src>`, `<object data>`, `<use href|xlink:href>` -> SVG module
/// (plus a `#id` reference into the referenced file).
fn emit_asset_import(tag: &str, attrs: &[(String, String)], line: usize, fx: &mut FileExtraction) {
    let attr = |key: &str| {
        attrs
            .iter()
            .find(|(name, _)| name == key)
            .map(|(_, value)| value.as_str())
    };
    // `<script src>` is handled by `visit_script`: a script element owns its
    // own start tag, so this pass never sees one.
    let source = match tag {
        "link" => {
            let rel = attr("rel").unwrap_or("").to_ascii_lowercase();
            matches!(rel.as_str(), "stylesheet" | "modulepreload")
                .then(|| attr("href"))
                .flatten()
        }
        "img" => attr("src").filter(|v| v.to_ascii_lowercase().contains(".svg")),
        "object" => attr("data").filter(|v| v.to_ascii_lowercase().contains(".svg")),
        "use" => attr("href").or_else(|| attr("xlink:href")),
        _ => None,
    };
    let Some(source) = source else { return };
    let Some(module) = super::super::paths::resolve_web_asset(source, &fx.dir) else {
        return;
    };
    fx.import_edges
        .push(ImportEdgeCandidate::module(line, module.clone()));
    // `<use href="./sprite.svg#icon">` names one element inside the target
    // file, so the reference is scoped to that module.
    if let Some((_, fragment)) = source.split_once('#') {
        let fragment = fragment.trim();
        if !fragment.is_empty() {
            fx.bindings.web_refs.push(
                WebRef::new(
                    line,
                    fx.module.clone(),
                    WebOrigin::Markup,
                    WebRefKind::DomId,
                    format!("#{fragment}"),
                )
                .in_module(module),
            );
        }
    }
}

fn visit_script(
    element: Node<'_>,
    src: &[u8],
    fx: &mut FileExtraction,
    seen: &mut HashSet<String>,
) {
    let start = named_child(element, "start_tag");
    let attrs = start.map(|tag| attributes(tag, src)).unwrap_or_default();
    let attr = |key: &str| {
        attrs
            .iter()
            .find(|(name, _)| name == key)
            .map(|(_, v)| v.as_str())
    };
    let line = element.start_position().row + 1;
    emit_id_class_anchors("script", &attrs, line, fx, seen);
    if let Some(source) = attr("src") {
        if let Some(module) = super::super::paths::resolve_web_asset(source, &fx.dir) {
            fx.import_edges
                .push(ImportEdgeCandidate::module(line, module));
        }
        return;
    }
    // Only JavaScript module/script types are code. Data islands
    // (`application/json`, `text/plain`, `text/x-handlebars`, import maps)
    // must never be parsed as JS.
    let kind = attr("type").unwrap_or("").to_ascii_lowercase();
    let is_js = matches!(
        kind.as_str(),
        "" | "module"
            | "text/javascript"
            | "application/javascript"
            | "application/ecmascript"
            | "text/ecmascript"
    );
    if !is_js {
        return;
    }
    let Some(raw) = named_child(element, "raw_text") else {
        return;
    };
    let body = raw.utf8_text(src).unwrap_or("");
    if body.trim().is_empty() {
        return;
    }
    let offset = raw.start_position().row;
    if let Ok(parsed) = crate::parse::parse_source(body.as_bytes(), Lang::JavaScript) {
        let sub = extract_file_nodes(
            FileInput {
                file_idx: fx.file_idx,
                rel: &fx.rel,
                lang: Lang::JavaScript,
                src: body.as_bytes(),
            },
            parsed.tree.root_node(),
        );
        merge_embedded(fx, sub, offset);
    }
}

fn visit_style(element: Node<'_>, src: &[u8], fx: &mut FileExtraction, seen: &mut HashSet<String>) {
    let start = named_child(element, "start_tag");
    let attrs = start.map(|tag| attributes(tag, src)).unwrap_or_default();
    let line = element.start_position().row + 1;
    emit_id_class_anchors("style", &attrs, line, fx, seen);
    let Some(raw) = named_child(element, "raw_text") else {
        return;
    };
    let body = raw.utf8_text(src).unwrap_or("");
    if body.trim().is_empty() {
        return;
    }
    let offset = raw.start_position().row;
    if let Ok(parsed) = crate::parse::parse_source(body.as_bytes(), Lang::Css) {
        let sub = extract_file_nodes(
            FileInput {
                file_idx: fx.file_idx,
                rel: &fx.rel,
                lang: Lang::Css,
                src: body.as_bytes(),
            },
            parsed.tree.root_node(),
        );
        merge_embedded(fx, sub, offset);
    }
}

/// Merge an inline `<script>`/`<style>` extraction into the host HTML file:
/// lines shift by the raw-text offset, and symbol indices shift past the host's
/// module symbol.
fn merge_embedded(fx: &mut FileExtraction, mut sub: FileExtraction, offset: usize) {
    let base = fx.symbols.len();
    let is_script = sub.lang != Lang::Css;
    let bindings = std::mem::take(&mut sub.bindings);
    for mut sym in std::mem::take(&mut sub.symbols).into_iter().skip(1) {
        sym.file_idx = fx.file_idx;
        sym.line_start += offset;
        sym.line_end += offset;
        if is_script {
            sym.ast_flags |= crate::extract::fingerprint::AST_FLAG_INLINE_SCRIPT;
        }
        fx.push_symbol(sym);
    }
    for (idx, chain) in std::mem::take(&mut sub.inherits) {
        fx.inherits.push((base + idx - 1, chain));
    }
    for (idx, chain, line) in std::mem::take(&mut sub.impl_inherits) {
        fx.impl_inherits
            .push((base + idx - 1, chain, line + offset));
    }
    for (name, line) in std::mem::take(&mut sub.unresolved_inherits) {
        fx.unresolved_inherits.push((name, line + offset));
    }
    for mut site in std::mem::take(&mut sub.calls) {
        site.line += offset;
        fx.calls.push(site);
    }
    for mut edge in std::mem::take(&mut sub.import_edges) {
        edge.line += offset;
        fx.import_edges.push(edge);
    }
    for mut assignment in bindings.assignments {
        assignment.site_line += offset;
        fx.bindings.assignments.push(assignment);
    }
    for mut param in bindings.arrow_params {
        param.start_line += offset;
        param.end_line += offset;
        fx.bindings.arrow_params.push(param);
    }
    for mut field in bindings.self_fields {
        field.site_line += offset;
        fx.bindings.self_fields.push(field);
    }
    for mut web_ref in bindings.web_refs {
        web_ref.line += offset;
        fx.bindings.web_refs.push(web_ref);
    }
    fx.bindings.params.extend(bindings.params);
    fx.bindings.locals.extend(bindings.locals);
    fx.bindings.aliases.extend(bindings.aliases);
    fx.bindings.return_types.extend(bindings.return_types);
    fx.bindings
        .maybe_external_aliases
        .extend(bindings.maybe_external_aliases);
    for (module, line) in bindings.stars {
        fx.bindings.stars.push((module, line + offset));
    }
    for ((module, line), scope) in bindings.star_scopes {
        fx.bindings
            .star_scopes
            .insert((module, line + offset), scope);
    }
    for (module, line) in bindings.maybe_external_stars {
        fx.bindings
            .maybe_external_stars
            .insert((module, line + offset));
    }
    for (line, module) in bindings.from_import_parents {
        fx.bindings
            .from_import_parents
            .insert((line + offset, module));
    }
}

fn named_child<'a>(node: Node<'a>, kind: &str) -> Option<Node<'a>> {
    let mut cursor = node.walk();
    let found = node.named_children(&mut cursor).find(|n| n.kind() == kind);
    found
}

fn attributes(tag: Node<'_>, src: &[u8]) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let mut cursor = tag.walk();
    for attr in tag.named_children(&mut cursor) {
        if attr.kind() != "attribute" {
            continue;
        }
        let mut name = String::new();
        let mut value = String::new();
        let mut inner = attr.walk();
        for part in attr.named_children(&mut inner) {
            match part.kind() {
                "attribute_name" => name = text(part, src).to_ascii_lowercase(),
                "quoted_attribute_value" | "attribute_value" => {
                    value = unquote(named_child(part, "attribute_value").unwrap_or(part), src);
                }
                _ => {}
            }
        }
        if !name.is_empty() {
            out.push((name, value));
        }
    }
    out
}

fn unquote(node: Node<'_>, src: &[u8]) -> String {
    text(node, src)
        .trim()
        .trim_matches(|c| c == '"' || c == '\'')
        .to_string()
}
