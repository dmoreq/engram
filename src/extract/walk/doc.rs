//! Bounded first-sentence documentation summaries for `symbols.doc_summary`
//! (schema v15). The summary feeds `symbols_fts` so conceptual searches
//! ("return as is") can reach a symbol whose identifier says `identity`.
//!
//! Extraction is deliberately shallow: a Python docstring, the attached Rust
//! `///` / `//!` lines, or the leading `/** ... */` JSDoc block. Output is
//! whitespace-collapsed, newline-free, and hard-capped.

use super::*;

/// Hard cap on the rendered summary, matching `signature`.
const DOC_MAX_CHARS: usize = 160;

/// Collapse whitespace, keep the first sentence, and cap the length.
pub(super) fn summarize(raw: &str) -> String {
    let collapsed: Vec<&str> = raw.split_whitespace().collect();
    let joined = collapsed.join(" ");
    if joined.is_empty() {
        return String::new();
    }
    let first = match joined.find(". ") {
        Some(pos) => &joined[..=pos],
        None => joined.as_str(),
    };
    cap_chars(first.trim_end_matches('.'), DOC_MAX_CHARS)
        .trim_end()
        .to_string()
}

/// Truncate on a char boundary, never mid-codepoint.
fn cap_chars(text: &str, max: usize) -> &str {
    match text.char_indices().nth(max) {
        Some((idx, _)) => text[..idx].trim_end(),
        None => text,
    }
}

/// First-sentence summary for the documentation attached to `node`.
pub(super) fn doc_summary_for(node: Node<'_>, src: &[u8], lang: Lang) -> String {
    match lang {
        Lang::Python => summarize(&python_docstring(node, src)),
        Lang::Rust => rust_leading_doc(node, src),
        Lang::TypeScript | Lang::Tsx | Lang::JavaScript => match jsdoc_text(node, src) {
            Some(text) => summarize(&text),
            None => String::new(),
        },
        _ => String::new(),
    }
}

/// First statement of a Python function/class body when it is a string.
fn python_docstring(node: Node<'_>, src: &[u8]) -> String {
    let Some(body) = node.child_by_field_name("body") else {
        return String::new();
    };
    let mut body_cursor = body.walk();
    let Some(stmt) = body.named_children(&mut body_cursor).next() else {
        return String::new();
    };
    if stmt.kind() != "expression_statement" {
        return String::new();
    }
    let mut stmt_cursor = stmt.walk();
    let Some(lit) = stmt.named_children(&mut stmt_cursor).next() else {
        return String::new();
    };
    match lit.kind() {
        "string" => strip_python_quotes(lit.utf8_text(src).unwrap_or("")),
        // Implicit concatenation: only the first literal carries the summary.
        "concatenated_string" => {
            let mut cur = lit.walk();
            let first = lit.named_children(&mut cur).next();
            first
                .map(|s| strip_python_quotes(s.utf8_text(src).unwrap_or("")))
                .unwrap_or_default()
        }
        _ => String::new(),
    }
}

/// Remove the optional prefix (`r`, `b`, `u`, `f`) and the quote pair.
fn strip_python_quotes(raw: &str) -> String {
    let mut text = raw.trim();
    for prefix in ['r', 'R', 'b', 'B', 'u', 'U', 'f', 'F'] {
        if let Some(rest) = text.strip_prefix(prefix) {
            text = rest;
            break;
        }
    }
    for quote in ["\"\"\"", "'''", "\"", "'"] {
        if let Some(inner) = text.strip_prefix(quote).and_then(|t| t.strip_suffix(quote)) {
            return inner.trim().to_string();
        }
    }
    text.trim().to_string()
}

/// Attached Rust doc lines: consecutive `///` (outer) and `//!` (inner)
/// comments directly above the item, plus an outer `/** ... */` block.
fn rust_leading_doc(node: Node<'_>, src: &[u8]) -> String {
    let mut parts: Vec<String> = Vec::new();
    let mut prev = node.prev_sibling();
    while let Some(sib) = prev {
        let raw = sib.utf8_text(src).unwrap_or("").trim();
        match sib.kind() {
            "line_comment" => {
                let Some(rest) = raw
                    .strip_prefix("///")
                    .or_else(|| raw.strip_prefix("//!"))
                    .filter(|rest| !rest.starts_with('/'))
                else {
                    break;
                };
                parts.push(rest.trim().to_string());
            }
            "block_comment" => {
                let Some(rest) = raw
                    .strip_prefix("/**")
                    .and_then(|r| r.strip_suffix("*/"))
                    .filter(|r| !r.starts_with('*'))
                else {
                    break;
                };
                parts.push(rest.trim().to_string());
            }
            "attribute_item" => {}
            _ => break,
        }
        prev = sib.prev_sibling();
    }
    parts.reverse();
    summarize(&parts.join(" "))
}

/// Leading `/** ... */` text via the shared JSDoc reader, with the block
/// delimiters and per-line `*` gutters removed.
fn jsdoc_text(node: Node<'_>, src: &[u8]) -> Option<String> {
    let raw = super::jsdoc::doc_text(node, src)?;
    let inner = raw
        .trim()
        .strip_prefix("/**")
        .and_then(|r| r.strip_suffix("*/"))
        .unwrap_or(&raw);
    let cleaned: Vec<&str> = inner
        .lines()
        .map(|line| line.trim().trim_start_matches('*').trim())
        .filter(|line| !line.is_empty())
        .collect();
    (!cleaned.is_empty()).then(|| cleaned.join(" "))
}

#[cfg(test)]
mod tests {
    use super::summarize;

    #[test]
    fn collapses_whitespace_and_keeps_the_first_sentence() {
        assert_eq!(
            summarize("Return the value as is.  Extra prose."),
            "Return the value as is"
        );
        assert_eq!(summarize("Line one\n  line two"), "Line one line two");
        assert_eq!(summarize("   "), "");
    }

    #[test]
    fn caps_on_a_char_boundary() {
        let long = "é".repeat(200);
        let out = summarize(&long);
        assert!(out.chars().count() <= 160, "{}", out.chars().count());
        assert!(out.chars().all(|c| c == 'é'));
    }
}
