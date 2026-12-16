//! CSS extraction: selectors, custom properties, `@keyframes`, `@import`, and
//! the `var(--token)` / `animation` references that wire a stylesheet to its
//! own custom properties and to HTML elements.

use std::collections::HashSet;

use super::*;
use crate::extract::walk::web_refs::selector_tokens;

pub(super) fn extract_css(root: Node<'_>, src: &[u8], fx: &mut FileExtraction) {
    let mut seen: HashSet<String> = HashSet::new();
    let mut stack = vec![root];
    while let Some(node) = stack.pop() {
        match node.kind() {
            "rule_set" => emit_selectors(node, src, fx, &mut seen),
            "import_statement" => emit_import(node, src, fx),
            "keyframes_statement" => emit_keyframes(node, src, fx, &mut seen),
            "declaration" => emit_declaration(node, src, fx, &mut seen),
            _ => {}
        }
        let mut cursor = node.walk();
        let children: Vec<Node<'_>> = node.named_children(&mut cursor).collect();
        for child in children.into_iter().rev() {
            stack.push(child);
        }
    }
}

fn emit_selectors(rule: Node<'_>, src: &[u8], fx: &mut FileExtraction, seen: &mut HashSet<String>) {
    let Some(selectors) = named_child(rule, "selectors") else {
        return;
    };
    let line = rule.start_position().row + 1;
    for (_kind, token) in selector_tokens(&text(selectors, src)) {
        let qualname = selector_qualname(&fx.module, &token);
        if seen.insert(qualname.clone()) {
            fx.push_symbol(NewSymbol {
                kind: SymbolKind::Selector,
                name: token.clone(),
                qualname,
                file_idx: fx.file_idx,
                line_start: line,
                line_end: line,
                signature: token.clone(),
                doc_summary: String::new(),
                is_test: fx.is_test_file,
                return_type: String::new(),
                ..Default::default()
            });
        }
    }
}

fn selector_qualname(module: &str, token: &str) -> String {
    match token.strip_prefix('.') {
        Some(class) => format!("{module}.class.{class}"),
        None => format!("{module}.{token}"),
    }
}

fn emit_import(node: Node<'_>, src: &[u8], fx: &mut FileExtraction) {
    let raw = text(node, src);
    let Some(source) = import_source(&raw) else {
        return;
    };
    if let Some(module) = super::super::paths::resolve_web_asset(&source, &fx.dir) {
        let line = node.start_position().row + 1;
        fx.import_edges
            .push(ImportEdgeCandidate::module(line, module));
    }
}

/// `@import "x.css"` / `@import url("x.css")` / `@import url(x.css)`.
fn import_source(raw: &str) -> Option<String> {
    if let Some(start) = raw.find("url(") {
        let rest = &raw[start + 4..];
        let end = rest.find(')')?;
        return Some(
            rest[..end]
                .trim()
                .trim_matches(|c| c == '"' || c == '\'')
                .to_string(),
        );
    }
    let quote = raw.find(['"', '\''])?;
    let marker = &raw[quote..quote + 1];
    let rest = &raw[quote + 1..];
    let end = rest.find(marker)?;
    Some(rest[..end].to_string())
}

fn emit_keyframes(node: Node<'_>, src: &[u8], fx: &mut FileExtraction, seen: &mut HashSet<String>) {
    let Some(name_node) = named_child(node, "keyframes_name") else {
        return;
    };
    let name = text(name_node, src);
    let qualname = format!("{}.keyframes.{name}", fx.module);
    if seen.insert(qualname.clone()) {
        fx.push_symbol(NewSymbol {
            kind: SymbolKind::StyleVar,
            name: name.clone(),
            qualname,
            file_idx: fx.file_idx,
            line_start: node.start_position().row + 1,
            line_end: node.end_position().row + 1,
            signature: format!("@keyframes {name}"),
            doc_summary: String::new(),
            is_test: fx.is_test_file,
            return_type: String::new(),
            ..Default::default()
        });
    }
}

fn emit_declaration(
    node: Node<'_>,
    src: &[u8],
    fx: &mut FileExtraction,
    seen: &mut HashSet<String>,
) {
    let Some(property) = named_child(node, "property_name").map(|n| text(n, src)) else {
        return;
    };
    let line = node.start_position().row + 1;
    if property.starts_with("--") {
        // The same token is commonly redeclared per theme/media block. One
        // symbol per file keeps `var(--x)` resolvable instead of AMBIGUOUS.
        let qualname = format!("{}.{property}", fx.module);
        if seen.insert(qualname.clone()) {
            fx.push_symbol(NewSymbol {
                kind: SymbolKind::StyleVar,
                name: property.clone(),
                qualname,
                file_idx: fx.file_idx,
                line_start: line,
                line_end: line,
                signature: truncate(&text(node, src), 160),
                doc_summary: String::new(),
                is_test: fx.is_test_file,
                return_type: String::new(),
                ..Default::default()
            });
        }
    }
    emit_var_refs(&text(node, src), line, fx);
    if matches!(property.as_str(), "animation" | "animation-name") {
        emit_animation_refs(node, src, line, fx);
    }
}

/// Every `var(--token)` use in one declaration is a reference to that custom
/// property. `var(--a, var(--b))` yields both.
fn emit_var_refs(raw: &str, line: usize, fx: &mut FileExtraction) {
    let mut rest = raw;
    while let Some(start) = rest.find("var(") {
        rest = &rest[start + 4..];
        let token = rest
            .split([')', ','])
            .next()
            .unwrap_or("")
            .trim()
            .trim_matches(|c| c == '"' || c == '\'');
        if token.starts_with("--") {
            fx.bindings.web_refs.push(WebRef::new(
                line,
                fx.module.clone(),
                WebOrigin::Style,
                WebRefKind::CssVar,
                token.to_string(),
            ));
        }
    }
}

/// `animation: pulse 1s ease infinite` / `animation-name: pulse`: the first
/// identifiers that are not CSS timing/keyword tokens name keyframes.
fn emit_animation_refs(node: Node<'_>, src: &[u8], line: usize, fx: &mut FileExtraction) {
    for token in animation_names(&text(node, src)) {
        fx.bindings.web_refs.push(WebRef::new(
            line,
            fx.module.clone(),
            WebOrigin::Style,
            WebRefKind::CssKeyframe,
            token,
        ));
    }
}

fn animation_names(raw: &str) -> Vec<String> {
    const KEYWORDS: &[&str] = &[
        "animation",
        "animation-name",
        "ease",
        "ease-in",
        "ease-out",
        "ease-in-out",
        "linear",
        "steps",
        "cubic-bezier",
        "infinite",
        "forwards",
        "backwards",
        "both",
        "alternate",
        "alternate-reverse",
        "none",
        "normal",
        "reverse",
        "running",
        "paused",
        "initial",
        "inherit",
        "unset",
        "var",
        "url",
    ];
    let value = raw.split_once(':').map(|(_, v)| v).unwrap_or(raw);
    value
        .split(|c: char| !(c.is_ascii_alphanumeric() || c == '-' || c == '_'))
        .filter(|token| !token.is_empty())
        .filter(|token| token.starts_with(|c: char| c.is_ascii_alphabetic() || c == '-'))
        .filter(|token| !KEYWORDS.contains(&token.to_ascii_lowercase().as_str()))
        .map(str::to_string)
        .collect()
}

fn truncate(raw: &str, max_chars: usize) -> String {
    let collapsed = raw.split_whitespace().collect::<Vec<_>>().join(" ");
    collapsed.chars().take(max_chars).collect()
}

fn named_child<'a>(node: Node<'a>, kind: &str) -> Option<Node<'a>> {
    let mut cursor = node.walk();
    let found = node.named_children(&mut cursor).find(|n| n.kind() == kind);
    found
}

#[cfg(test)]
mod tests {
    use super::{animation_names, import_source};

    #[test]
    fn animation_names_skip_timing_keywords() {
        assert_eq!(
            animation_names("animation: pulse 1s ease infinite"),
            vec!["pulse".to_string()]
        );
    }

    #[test]
    fn css_import_source_reads_quoted_and_url_forms() {
        assert_eq!(
            import_source("@import \"./tokens.css\";"),
            Some("./tokens.css".to_string())
        );
        assert_eq!(
            import_source("@import url(tokens.css);"),
            Some("tokens.css".to_string())
        );
    }
}
