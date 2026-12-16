//! Lexical scanner for the deterministic single-site veto.

use super::{KEYWORDS, MULTI_OP, OPS, STRUCTURAL};

/// One O(n) pass: skip comments, keep string literals whole, emit semantic tokens.
pub(super) fn tokenize(text: &str, lang: &str) -> Vec<String> {
    let (is_python, is_rust) = (lang == "python", lang == "rust");
    let is_ts = !is_python && !is_rust;
    let chars: Vec<char> = text.chars().collect();
    let (mut out, mut i) = (Vec::new(), 0);
    while i < chars.len() {
        let c = chars[i];
        if c.is_whitespace() {
            i += 1;
        } else if let Some(next_i) = skip_comment(&chars, i, is_python) {
            i = next_i;
        } else if let Some((tok, next_i)) = is_python
            .then(|| scan_triple_quoted(&chars, i))
            .flatten()
            .or_else(|| is_rust.then(|| scan_rust_raw_string(&chars, i)).flatten())
        {
            out.push(maybe_norm_fstring(tok, &out, is_python));
            i = next_i;
        } else if c == '"'
            || (c == '\'' && (!is_rust || char_literal(&chars, i)))
            || (is_ts && c == '`')
        {
            let (tok, next_i) = scan_quoted(&chars, i);
            out.push(maybe_norm_fstring(tok, &out, is_python));
            i = next_i;
        } else if c.is_ascii_digit()
            || (c == '-'
                && chars.get(i + 1).is_some_and(|n| n.is_ascii_digit())
                && is_unary_minus(&chars, i, out.last().map(String::as_str)))
        {
            let (tok, next_i) = scan_number(&chars, i);
            out.push(tok);
            i = next_i;
        } else if c.is_ascii_alphabetic() || c == '_' {
            let (tok, next_i) = scan_ident(&chars, i);
            out.push(tok);
            i = next_i;
        } else if let Some(op) = chars
            .get(i..i + 3)
            .or_else(|| chars.get(i..i + 2))
            .map(String::from_iter)
            .filter(|p| MULTI_OP.contains(&p.as_str()))
            .or_else(|| {
                chars
                    .get(i..i + 2)
                    .map(String::from_iter)
                    .filter(|p| MULTI_OP.contains(&p.as_str()))
            })
        {
            i += op.chars().count();
            out.push(op);
        } else {
            if !STRUCTURAL.contains(&c) {
                out.push(c.to_string());
            }
            i += 1;
        }
    }
    out
}

fn maybe_norm_fstring(tok: String, prev: &[String], is_python: bool) -> String {
    if !is_python {
        return tok;
    }
    let is_f_prefix = prev
        .last()
        .is_some_and(|p| matches!(p.to_ascii_lowercase().as_str(), "f" | "fr" | "rf"));
    if !is_f_prefix || tok.len() < 2 {
        return tok;
    }
    let inner = &tok[1..tok.len() - 1];
    let mut out = String::with_capacity(tok.len());
    out.push('"');
    let chars: Vec<char> = inner.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        if chars[i] == '{' {
            if chars.get(i + 1) == Some(&'{') {
                out.push_str("{{");
                i += 2;
                continue;
            }
            let mut depth = 1usize;
            i += 1;
            while i < chars.len() && depth > 0 {
                match chars[i] {
                    '{' => depth += 1,
                    '}' => depth -= 1,
                    _ => {}
                }
                i += 1;
            }
            out.push_str("{}");
        } else {
            out.push(chars[i]);
            i += 1;
        }
    }
    out.push('"');
    out
}

fn collapse_ws(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// A `'` that opens a character literal, not a Rust lifetime.
fn char_literal(chars: &[char], start: usize) -> bool {
    let mut i = start + 1;
    if chars.get(i) == Some(&'\\') {
        i += 1;
    }
    chars.get(i + 1) == Some(&'\'')
}

fn is_unary_minus(chars: &[char], idx: usize, prev_tok: Option<&str>) -> bool {
    let mut j = idx;
    while j > 0 && chars[j - 1].is_whitespace() {
        j -= 1;
    }
    if j == 0 {
        return true;
    }
    let prev_c = chars[j - 1];
    if matches!(
        prev_c,
        '(' | '['
            | '{'
            | ','
            | ';'
            | ':'
            | '='
            | '+'
            | '-'
            | '*'
            | '/'
            | '%'
            | '<'
            | '>'
            | '&'
            | '|'
            | '^'
            | '!'
            | '~'
    ) {
        return true;
    }
    prev_tok.is_some_and(|t| KEYWORDS.contains(&t) || OPS.contains(&t))
}

fn skip_comment(chars: &[char], i: usize, is_python: bool) -> Option<usize> {
    let c = chars[i];
    let next = chars.get(i + 1).copied();
    if is_python && c == '#' {
        let mut j = i;
        while j < chars.len() && chars[j] != '\n' {
            j += 1;
        }
        return Some(j);
    }
    if !is_python && c == '/' && next == Some('/') {
        let mut j = i;
        while j < chars.len() && chars[j] != '\n' {
            j += 1;
        }
        return Some(j);
    }
    if !is_python && c == '/' && next == Some('*') {
        let mut j = i + 2;
        while j + 1 < chars.len() && !(chars[j] == '*' && chars[j + 1] == '/') {
            j += 1;
        }
        return Some((j + 2).min(chars.len()));
    }
    None
}

fn scan_triple_quoted(chars: &[char], i: usize) -> Option<(String, usize)> {
    let c = chars[i];
    if (c != '"' && c != '\'') || chars.get(i..i + 3) != Some(&[c, c, c]) {
        return None;
    }
    let start = i + 3;
    let mut j = start;
    let mut end = chars.len();
    while j < chars.len() {
        if chars[j] == '\\' {
            j += 2;
            continue;
        }
        if chars.get(j..j + 3) == Some(&[c, c, c]) {
            end = j;
            j += 3;
            break;
        }
        j += 1;
    }
    let raw: String = chars[start..end.min(chars.len())].iter().collect();
    let inner = collapse_ws(&raw);
    Some((format!("\"{inner}\""), j))
}

fn scan_rust_raw_string(chars: &[char], i: usize) -> Option<(String, usize)> {
    if chars[i] != 'r' || !matches!(chars.get(i + 1), Some('"') | Some('#')) {
        return None;
    }
    let mut h = 0;
    while chars.get(i + 1 + h) == Some(&'#') {
        h += 1;
    }
    if chars.get(i + 1 + h) != Some(&'"') {
        return None;
    }
    let start = i + 2 + h;
    let mut j = start;
    while j < chars.len() {
        if chars[j] == '"' && (0..h).all(|k| chars.get(j + 1 + k) == Some(&'#')) {
            break;
        }
        j += 1;
    }
    let inner: String = chars[start..j.min(chars.len())].iter().collect();
    let next_i = if j < chars.len() {
        j + 1 + h
    } else {
        chars.len()
    };
    Some((format!("\"{inner}\""), next_i))
}

fn scan_quoted(chars: &[char], start: usize) -> (String, usize) {
    let quote = chars[start];
    let mut i = start + 1;
    while i < chars.len() {
        if chars[i] == '\\' {
            i += 2;
            continue;
        }
        if chars[i] == quote {
            i += 1;
            break;
        }
        i += 1;
    }
    let end = i.min(chars.len());
    let inner = if end > start + 1 && chars[end - 1] == quote {
        &chars[start + 1..end - 1]
    } else {
        &chars[start..end]
    };
    let inner: String = inner.iter().collect();
    (format!("\"{inner}\""), i)
}

fn scan_number(chars: &[char], start: usize) -> (String, usize) {
    let mut i = if chars[start] == '-' {
        start + 1
    } else {
        start
    };
    while i < chars.len()
        && (chars[i].is_ascii_alphanumeric() || chars[i] == '.' || chars[i] == '_')
    {
        i += 1;
    }
    (chars[start..i].iter().collect(), i)
}

fn scan_ident(chars: &[char], start: usize) -> (String, usize) {
    let mut i = start;
    while i < chars.len() && (chars[i].is_ascii_alphanumeric() || chars[i] == '_') {
        i += 1;
    }
    (chars[start..i].iter().collect(), i)
}
