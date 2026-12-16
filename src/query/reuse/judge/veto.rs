//! Deterministic single-site near-miss veto.
//!
//! `eg-judge` also scores single-operator or single-literal mutants as
//! duplicates. Recognising those edits lexically vetoes the verdict before any
//! model call, so a behaviour change never becomes a duplicate and no IPC
//! round-trip is spent on it.

use std::collections::HashMap;

const STRUCTURAL: [char; 9] = ['(', ')', '[', ']', '{', '}', ',', ';', ':'];
const MULTI_OP: &[&str] = &[
    "===", "!==", "==", "!=", "<=", ">=", "&&", "||", "<<", ">>", "//", "**", "->", "=>",
];
const OPS: &[&str] = &[
    "===", "!==", "==", "!=", "<", "<=", ">", ">=", "&&", "||", "and", "or", "is", "in", "+", "-",
    "*", "/", "//", "**", "%", "&", "|", "^", "~", "<<", ">>",
];
const NEGATORS: &[&str] = &["not", "!"];
const CONNECTORS: &[(&str, &str)] = &[("and", "or"), ("or", "and"), ("&&", "||"), ("||", "&&")];
const KEYWORDS: &[&str] = &[
    "and",
    "as",
    "assert",
    "async",
    "await",
    "break",
    "case",
    "catch",
    "class",
    "const",
    "continue",
    "crate",
    "def",
    "default",
    "del",
    "dyn",
    "elif",
    "else",
    "enum",
    "except",
    "export",
    "extern",
    "false",
    "False",
    "finally",
    "fn",
    "for",
    "from",
    "function",
    "global",
    "if",
    "impl",
    "import",
    "in",
    "is",
    "lambda",
    "let",
    "loop",
    "match",
    "mod",
    "move",
    "mut",
    "nonlocal",
    "None",
    "not",
    "null",
    "or",
    "pass",
    "pub",
    "raise",
    "ref",
    "return",
    "self",
    "Self",
    "static",
    "struct",
    "super",
    "switch",
    "throw",
    "trait",
    "true",
    "True",
    "try",
    "type",
    "undefined",
    "unsafe",
    "use",
    "var",
    "where",
    "while",
    "with",
    "yield",
];

const MAX_VETO_SITES: usize = 3;
const MAX_LCS_TOKENS: usize = 600;

/// Tokenize and alpha-normalize a snippet for single-site veto comparison.
pub(crate) fn normalize_snippet(text: &str, lang: &str) -> Vec<String> {
    normalize(tokenize(text, lang))
}

/// `true` when the two snippets share >= 85% of their normalized token frame
/// and differ by `1..=3` behavioural token edits (operator/literal/negation).
pub(crate) fn single_site_veto(left: &str, right: &str, lang: &str) -> bool {
    let a = normalize_snippet(left, lang);
    let b = normalize_snippet(right, lang);
    single_site_veto_tokens(&a, &b)
}

/// Token-level single-site veto over already-normalized token streams.
pub(crate) fn single_site_veto_tokens(a: &[String], b: &[String]) -> bool {
    let mut prefix = 0;
    while prefix < a.len() && prefix < b.len() && a[prefix] == b[prefix] {
        prefix += 1;
    }
    let mut suffix = 0;
    while suffix < a.len() - prefix
        && suffix < b.len() - prefix
        && a[a.len() - 1 - suffix] == b[b.len() - 1 - suffix]
    {
        suffix += 1;
    }
    let la = &a[prefix..a.len() - suffix];
    let rb = &b[prefix..b.len() - suffix];
    if la.is_empty() && rb.is_empty() {
        return false;
    }
    if is_behavioural_hunk(la, rb) || uniform_connector_swap(la, rb) {
        return true;
    }
    multi_site_veto(la, rb, a.len().max(b.len()), prefix + suffix)
}

fn is_behavioural_hunk(la: &[String], rb: &[String]) -> bool {
    let literal = |t: &str| {
        t.starts_with(|c: char| c.is_ascii_digit())
            || (t.starts_with('-') && t[1..].starts_with(|c: char| c.is_ascii_digit()))
            || t.starts_with('"')
            || matches!(t, "true" | "false" | "True" | "False")
    };
    let swap = la.len() == 1
        && rb.len() == 1
        && ((OPS.contains(&la[0].as_str()) && OPS.contains(&rb[0].as_str()))
            || (literal(&la[0]) && literal(&rb[0])));
    swap || negation_edit(la, rb)
}

fn multi_site_veto(la: &[String], rb: &[String], total_len: usize, outer_equal: usize) -> bool {
    if la.len().max(rb.len()) > MAX_LCS_TOKENS || la.is_empty() || rb.is_empty() {
        return false;
    }
    let (m, n) = (la.len(), rb.len());
    let mut dp = vec![0u16; (m + 1) * (n + 1)];
    let cols = n + 1;
    for i in (0..m).rev() {
        for j in (0..n).rev() {
            dp[i * cols + j] = if la[i] == rb[j] {
                dp[(i + 1) * cols + (j + 1)] + 1
            } else {
                dp[(i + 1) * cols + j].max(dp[i * cols + (j + 1)])
            };
        }
    }
    let equal_inner = dp[0] as usize;
    if (outer_equal + equal_inner) * 100 < 85 * total_len {
        return false;
    }
    let (mut i, mut j, mut sites) = (0usize, 0usize, 0usize);
    while i < m || j < n {
        if i < m && j < n && la[i] == rb[j] {
            i += 1;
            j += 1;
            continue;
        }
        let mut ni = i;
        let mut nj = j;
        while ni < m || nj < n {
            if ni < m && nj < n && la[ni] == rb[nj] {
                break;
            }
            if ni < m && (nj == n || dp[(ni + 1) * cols + nj] >= dp[ni * cols + (nj + 1)]) {
                ni += 1;
            } else {
                nj += 1;
            }
        }
        if !is_behavioural_hunk(&la[i..ni], &rb[j..nj]) {
            return false;
        }
        sites += 1;
        if sites > MAX_VETO_SITES {
            return false;
        }
        i = ni;
        j = nj;
    }
    (1..=MAX_VETO_SITES).contains(&sites)
}
fn negation_edit(la: &[String], rb: &[String]) -> bool {
    for (short, long) in [(la, rb), (rb, la)] {
        if short.is_empty() && long.len() == 1 && NEGATORS.contains(&long[0].as_str()) {
            return true;
        }
        if long.len() == short.len() + 1 {
            let rest = if NEGATORS.contains(&long[0].as_str()) {
                &long[1..]
            } else if NEGATORS.contains(&long[long.len() - 1].as_str()) {
                &long[..long.len() - 1]
            } else {
                continue;
            };
            if rest == short {
                return true;
            }
        }
    }
    false
}
fn uniform_connector_swap(la: &[String], rb: &[String]) -> bool {
    if la.len() != rb.len() || la.is_empty() {
        return false;
    }
    let mut seen: Option<(&str, &str)> = None;
    for (x, y) in la.iter().zip(rb) {
        if x == y {
            continue;
        }
        let pair = (x.as_str(), y.as_str());
        if !CONNECTORS.contains(&pair) {
            return false;
        }
        match seen {
            None => seen = Some(pair),
            Some(first) if first == pair => {}
            Some(_) => return false,
        }
    }
    seen.is_some()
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
    let inner: String = chars[start..end.min(chars.len())].iter().collect();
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
    // Normalize outer quote delimiters to `"` so `'x'` and `"x"` match
    // while `"GET"` != `"DELETE"` and `normalize()` never renames literals.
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

/// One O(n) pass: skip comments, keep string literals whole, emit semantic tokens.
fn tokenize(text: &str, lang: &str) -> Vec<String> {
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
            out.push(tok);
            i = next_i;
        } else if c == '"'
            || (c == '\'' && (!is_rust || char_literal(&chars, i)))
            || (is_ts && c == '`')
        {
            let (tok, next_i) = scan_quoted(&chars, i);
            out.push(tok);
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
/// Alpha-normalise non-keyword identifiers so a pure rename collapses to one stream.
fn normalize(tokens: Vec<String>) -> Vec<String> {
    let mut aliases: HashMap<String, String> = HashMap::new();
    let mut out = Vec::with_capacity(tokens.len());
    for token in tokens {
        let ident = token
            .chars()
            .next()
            .is_some_and(|c| c.is_ascii_alphabetic() || c == '_');
        if ident && !KEYWORDS.contains(&token.as_str()) {
            let next = aliases.len();
            let alias = aliases.entry(token).or_insert_with(|| format!("v{next}"));
            out.push(alias.clone());
        } else {
            out.push(token);
        }
    }
    out
}

#[cfg(test)]
mod tests;
