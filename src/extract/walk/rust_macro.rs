//! Assert-family macro token scanning for Rust call extraction.
//!
//! Assert macros parse as flat token trees, so calls inside them never surface
//! as `call_expression` nodes. This module scans the bounded token text for
//! `name(`, `a::b(`, and simple `recv.method(` sites (including `::<...>`
//! turbofish) and feeds them through the regular call-resolution pipeline.

use super::rust::{is_ident_char, is_ident_start, skip_char_or_lifetime, skip_quoted};
use super::*;

pub(super) const MACRO_CALL_FAMILIES: &[&str] = &[
    "assert",
    "assert_eq",
    "assert_ne",
    "debug_assert",
    "debug_assert_eq",
    "debug_assert_ne",
];

pub(super) const MAX_MACRO_TOKEN_TEXT: usize = 64 * 1024;
pub(super) const MAX_MACRO_CALLS_PER_SITE: usize = 128;

pub(super) fn record_macro_calls(
    node: Node<'_>,
    src: &[u8],
    fx: &mut FileExtraction,
    ctx: &mut WalkCtx,
) {
    let Some(mac) = node.child_by_field_name("macro") else {
        return;
    };
    let macro_path = node_str(mac, src);
    let macro_name = macro_path.rsplit("::").next().unwrap_or(macro_path);
    if !MACRO_CALL_FAMILIES.contains(&macro_name) {
        return;
    }
    let mut cursor = node.walk();
    let Some(tree) = node
        .children(&mut cursor)
        .find(|c| c.kind() == "token_tree")
    else {
        return;
    };
    let line = node.start_position().row + 1;
    for callee in scan_macro_callees(node_str(tree, src)) {
        fx.calls.push(CallSite {
            line,
            scope_func: ctx.scope_func(),
            scope_class: ctx.class_stack.last().cloned(),
            scope_mod: ctx.mod_stack.last().cloned(),
            callee,
        });
    }
}

/// Extend `name` across `::`-separated path segments starting at `i`
/// (`a::b::c`); returns the new cursor. Stops before `::<` (turbofish).
fn scan_path_suffix(bytes: &[u8], mut i: usize) -> usize {
    let n = bytes.len();
    while i + 1 < n && bytes[i] == b':' && bytes[i + 1] == b':' {
        let seg = i + 2;
        if seg >= n || !is_ident_start(bytes[seg]) {
            break;
        }
        let mut j = seg;
        while j < n && is_ident_char(bytes[j]) {
            j += 1;
        }
        i = j;
    }
    i
}

/// Skip optional Rust turbofish `::<...>` before a call `(`. Returns the
/// cursor right after `>` if balanced within a small cap, else `start`.
fn skip_turbofish(bytes: &[u8], start: usize) -> usize {
    let n = bytes.len();
    if start + 2 >= n
        || bytes[start] != b':'
        || bytes[start + 1] != b':'
        || bytes[start + 2] != b'<'
    {
        return start;
    }
    let mut depth = 1usize;
    let mut i = start + 3;
    let cap = (start + 256).min(n);
    while i < cap && depth > 0 {
        match bytes[i] {
            b'<' => depth += 1,
            b'>' => depth -= 1,
            b'"' => {
                i = skip_quoted(bytes, i, b'"');
                continue;
            }
            _ => {}
        }
        i += 1;
    }
    if depth == 0 {
        i
    } else {
        start
    }
}

fn next_nonspace_byte(bytes: &[u8], mut i: usize) -> usize {
    while i < bytes.len() && bytes[i].is_ascii_whitespace() {
        i += 1;
    }
    i
}

/// Byte scanner over macro token text: captures bare/path calls (`foo(`,
/// `a::b(`) and simple receiver method calls (`recv.method(`), including
/// optional `::<...>` turbofish. Chained call results (`).unwrap()`) are
/// skipped because the receiver cannot be reconstructed from text alone.
pub(super) fn scan_macro_callees(raw: &str) -> Vec<Callee> {
    let mut end = raw.len().min(MAX_MACRO_TOKEN_TEXT);
    while !raw.is_char_boundary(end) {
        end -= 1;
    }
    let text = &raw[..end];
    let bytes = text.as_bytes();
    let n = bytes.len();
    let mut calls = Vec::new();
    let mut i = 0;
    let mut prev_nonspace = 0u8;
    let mut prev_ident: Option<String> = None;
    while i < n && calls.len() < MAX_MACRO_CALLS_PER_SITE {
        match bytes[i] {
            b'"' => {
                i = skip_quoted(bytes, i, b'"');
                prev_nonspace = b'"';
                prev_ident = None;
            }
            b'\'' => {
                i = skip_char_or_lifetime(bytes, i);
                prev_nonspace = b'\'';
                prev_ident = None;
            }
            b if is_ident_start(b) => {
                let start = i;
                while i < n && is_ident_char(bytes[i]) {
                    i += 1;
                }
                let next = scan_path_suffix(bytes, i);
                let after_turbo = next_nonspace_byte(bytes, skip_turbofish(bytes, next));
                let ident_text = &text[start..next];
                if after_turbo < n && bytes[after_turbo] == b'(' {
                    if prev_nonspace == b'.' {
                        if let Some(recv) = prev_ident.take() {
                            if !ident_text.contains("::") {
                                calls.push(Callee::Attr(vec![
                                    "__macro__".to_string(),
                                    recv,
                                    ident_text.to_string(),
                                ]));
                            }
                        }
                    } else if prev_nonspace != b')' {
                        let callee = if ident_text.contains("::") {
                            let mut chain: Vec<String> =
                                ident_text.split("::").map(str::to_string).collect();
                            match chain.first().map(String::as_str) {
                                Some("self") => chain[0] = "self::".to_string(),
                                Some("super") => chain[0] = "super::".to_string(),
                                _ => {}
                            }
                            Callee::Attr(chain)
                        } else {
                            Callee::Name(ident_text.to_string())
                        };
                        calls.push(callee);
                    }
                    prev_nonspace = b'(';
                    prev_ident = None;
                    i = after_turbo + 1;
                } else {
                    prev_ident = (!ident_text.contains("::")).then(|| ident_text.to_string());
                    prev_nonspace = bytes[next - 1];
                    i = next;
                }
            }
            _ => {
                if !bytes[i].is_ascii_whitespace() {
                    if bytes[i] != b'.' {
                        prev_ident = None;
                    }
                    prev_nonspace = bytes[i];
                }
                i += 1;
            }
        }
    }
    calls
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn macro_scan_caps_at_char_boundary() {
        let filler = "\u{1EEB}".repeat(30_000);
        let raw = format!("assert_eq!(inner_call() {filler} tail_call())");
        let calls = scan_macro_callees(&raw);
        assert!(calls.contains(&Callee::Name("inner_call".to_string())));
        assert!(!calls.contains(&Callee::Name("tail_call".to_string())));
        assert!(calls.len() <= MAX_MACRO_CALLS_PER_SITE);
    }

    #[test]
    fn macro_scan_captures_method_and_turbofish_and_skips_chained_parens() {
        let raw = "assert_eq!(m.indices_of(\"x\").unwrap(), matches.get_one::<String>(\"a\"))";
        let calls = scan_macro_callees(raw);
        assert!(calls.contains(&Callee::Attr(vec![
            "__macro__".to_string(),
            "m".to_string(),
            "indices_of".to_string()
        ])));
        assert!(calls.contains(&Callee::Attr(vec![
            "__macro__".to_string(),
            "matches".to_string(),
            "get_one".to_string()
        ])));
        assert!(!calls.iter().any(
            |c| matches!(c, Callee::Attr(v) if v.last().map(String::as_str) == Some("unwrap"))
        ));
    }
}
