//! JavaScript DOM/CSS reference collection: the selectors and custom-property
//! names a script touches at runtime, recorded as [`WebRef`]s for the
//! cross-language web resolution pass.
//!
//! Only string-literal arguments are read. Dynamic selectors
//! (`querySelector(name)`, template strings) produce nothing: the static graph
//! must not guess which element a runtime string names.

use super::*;

/// Collect web references from one call expression.
pub(super) fn record_dom_refs(node: Node<'_>, src: &[u8], fx: &mut FileExtraction, ctx: &WalkCtx) {
    if !fx.lang.is_ts_js() {
        return;
    }
    let Some(func) = node.child_by_field_name("function") else {
        return;
    };
    if func.kind() != "member_expression" {
        return;
    }
    let Some(chain) = dotted_chain(func, src) else {
        return;
    };
    let Some(method) = chain.last().map(String::as_str) else {
        return;
    };
    let scope = ctx.scope_func();
    let src_qualname = if scope.is_empty() {
        fx.module.clone()
    } else {
        scope
    };
    let line = node.start_position().row + 1;
    let mut refs: Vec<(WebRefKind, String)> = Vec::new();
    match method {
        "getElementById" => {
            if let Some(id) = string_arg(node, src, 0) {
                refs.push((WebRefKind::DomId, format!("#{id}")));
            }
        }
        "getElementsByClassName" => {
            if let Some(classes) = string_arg(node, src, 0) {
                for class in classes.split_whitespace() {
                    refs.push((WebRefKind::DomClass, format!(".{class}")));
                }
            }
        }
        "querySelector" | "querySelectorAll" | "closest" | "matches" => {
            if let Some(selector) = string_arg(node, src, 0) {
                refs.extend(selector_tokens(&selector));
            }
        }
        "add" | "remove" | "toggle" | "contains"
            if chain.len() >= 3 && chain[chain.len() - 2] == "classList" =>
        {
            for class in string_args(node, src) {
                refs.push((WebRefKind::DomClass, format!(".{class}")));
            }
        }
        "getPropertyValue" | "setProperty" => {
            if let Some(var) = string_arg(node, src, 0).filter(|v| v.starts_with("--")) {
                refs.push((WebRefKind::CssVar, var));
            }
        }
        _ => {}
    }
    for (kind, target) in refs {
        fx.bindings.web_refs.push(WebRef::new(
            line,
            src_qualname.clone(),
            WebOrigin::Script,
            kind,
            target,
        ));
    }
}

/// Static `#id` and `.class` tokens of a selector string. Compound and
/// descendant selectors are scanned left to right (`#hud .score-value` yields
/// both anchors). Attribute selectors and pseudo classes contribute nothing.
pub(super) fn selector_tokens(selector: &str) -> Vec<(WebRefKind, String)> {
    let mut out = Vec::new();
    let bytes = selector.as_bytes();
    let mut i = 0;
    let mut attr_depth = 0u32;
    while i < bytes.len() {
        match bytes[i] {
            b'[' => {
                attr_depth += 1;
                i += 1;
                continue;
            }
            b']' => {
                attr_depth = attr_depth.saturating_sub(1);
                i += 1;
                continue;
            }
            quote @ (b'"' | b'\'') => {
                // Attribute values are not selectors: `[href="#top"]` must not
                // manufacture a `#top` reference.
                i += 1;
                while i < bytes.len() && bytes[i] != quote {
                    i += 1;
                }
                i += 1;
                continue;
            }
            _ => {}
        }
        if attr_depth > 0 {
            i += 1;
            continue;
        }
        let kind = match bytes[i] {
            b'#' => WebRefKind::DomId,
            b'.' => WebRefKind::DomClass,
            _ => {
                i += 1;
                continue;
            }
        };
        let start = i;
        i += 1;
        while i < bytes.len() && is_ident_byte(bytes[i]) {
            i += 1;
        }
        if i > start + 1 {
            out.push((kind, selector[start..i].to_string()));
        }
    }
    out
}

fn is_ident_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'-' || b == b'_'
}

/// The `index`-th argument, skipping comment extras so
/// `getElementById(/* cache */ 'x')` still reads `'x'`.
fn string_arg(node: Node<'_>, src: &[u8], index: usize) -> Option<String> {
    let args = node.child_by_field_name("arguments")?;
    let mut cursor = args.walk();
    let mut seen = 0;
    for arg in args.named_children(&mut cursor) {
        if arg.kind() == "comment" {
            continue;
        }
        if seen == index {
            return (arg.kind() == "string").then(|| unquote(&text(arg, src)));
        }
        seen += 1;
    }
    None
}

fn string_args(node: Node<'_>, src: &[u8]) -> Vec<String> {
    let Some(args) = node.child_by_field_name("arguments") else {
        return Vec::new();
    };
    let mut cursor = args.walk();
    args.named_children(&mut cursor)
        .filter(|a| a.kind() == "string")
        .map(|a| unquote(&text(a, src)))
        .filter(|s| !s.is_empty())
        .collect()
}

fn unquote(raw: &str) -> String {
    raw.trim_matches(|c| c == '\'' || c == '"' || c == '`')
        .to_string()
}

#[cfg(test)]
mod tests {
    use super::selector_tokens;
    use crate::extract::WebRefKind;

    #[test]
    fn selector_tokens_read_ids_and_classes() {
        let tokens = selector_tokens("#hud .score-value > .bar");
        assert_eq!(
            tokens,
            vec![
                (WebRefKind::DomId, "#hud".to_string()),
                (WebRefKind::DomClass, ".score-value".to_string()),
                (WebRefKind::DomClass, ".bar".to_string()),
            ]
        );
    }

    #[test]
    fn attribute_selector_and_values_contribute_no_token() {
        assert!(selector_tokens("[data-x]").is_empty());
        assert!(selector_tokens("a[href=\"#top\"] .real")
            .eq(&vec![(WebRefKind::DomClass, ".real".to_string())]));
    }
}
