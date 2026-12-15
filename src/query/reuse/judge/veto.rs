//! Deterministic single-site near-miss veto.
//!
//! `eg-judge` also scores single-operator or single-literal mutants as
//! duplicates. Recognising those edits lexically vetoes the verdict before any
//! model call, so a behaviour change never becomes a duplicate and no IPC
//! round-trip is spent on it.

use std::collections::HashMap;

const STRUCTURAL: [char; 9] = ['(', ')', '[', ']', '{', '}', ',', ';', ':'];
const TWO_CHAR: &[&str] = &[
    "==", "!=", "<=", ">=", "&&", "||", "<<", ">>", "//", "**", "->", "=>",
];
const OPS: &[&str] = &[
    "==", "!=", "<", "<=", ">", ">=", "&&", "||", "and", "or", "is", "in", "+", "-", "*", "/",
    "//", "**", "%", "&", "|", "^", "~", "<<", ">>",
];
const NEGATORS: &[&str] = &["not", "!"];
const CONNECTORS: &[(&str, &str)] = &[("and", "or"), ("or", "and"), ("&&", "||"), ("||", "&&")];
const KEYWORDS: &[&str] = &[
    "and", "as", "assert", "async", "await", "break", "class", "const", "continue", "crate", "def",
    "del", "dyn", "elif", "else", "enum", "except", "extern", "false", "False", "finally", "fn",
    "for", "from", "global", "if", "impl", "import", "in", "is", "lambda", "let", "loop", "match",
    "mod", "move", "mut", "nonlocal", "None", "not", "or", "pass", "pub", "raise", "ref", "return",
    "self", "Self", "static", "struct", "super", "trait", "true", "True", "try", "type", "unsafe",
    "use", "where", "while", "with", "yield",
];

const MAX_VETO_SITES: usize = 3;
const MAX_LCS_TOKENS: usize = 600;

/// `true` when the two snippets share >= 85% of their normalized token frame
/// and differ by `1..=3` behavioural token edits (operator/literal/negation).
pub(crate) fn single_site_veto(left: &str, right: &str, lang: &str) -> bool {
    let rust = lang != "python";
    let a = normalize(tokenize(left, rust));
    let b = normalize(tokenize(right, rust));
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
/// One O(n) pass: skip comments, keep string literals whole, emit semantic tokens.
fn tokenize(text: &str, rust: bool) -> Vec<String> {
    let chars: Vec<char> = text.chars().collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        let next = chars.get(i + 1).copied();
        if c.is_whitespace() {
            i += 1;
            continue;
        }
        if rust && c == '/' && next == Some('/') {
            while i < chars.len() && chars[i] != '\n' {
                i += 1;
            }
            continue;
        }
        if rust && c == '/' && next == Some('*') {
            i += 2;
            while i + 1 < chars.len() && !(chars[i] == '*' && chars[i + 1] == '/') {
                i += 1;
            }
            i = (i + 2).min(chars.len());
            continue;
        }
        if !rust && c == '#' {
            while i < chars.len() && chars[i] != '\n' {
                i += 1;
            }
            continue;
        }
        if c == '"' || (c == '\'' && (!rust || char_literal(&chars, i))) {
            let start = i;
            i += 1;
            while i < chars.len() {
                if chars[i] == '\\' {
                    i += 2;
                    continue;
                }
                if chars[i] == c {
                    i += 1;
                    break;
                }
                i += 1;
            }
            // Push the literal content only: `'x'` and "x" are the same token.
            let end = i.min(chars.len());
            let inner = if end > start + 1 && chars[end - 1] == c {
                &chars[start + 1..end - 1]
            } else {
                &chars[start..end]
            };
            out.push(inner.iter().collect());
            continue;
        }
        if c.is_ascii_alphabetic() || c == '_' {
            let start = i;
            while i < chars.len() && (chars[i].is_ascii_alphanumeric() || chars[i] == '_') {
                i += 1;
            }
            out.push(chars[start..i].iter().collect());
            continue;
        }
        if c.is_ascii_digit() {
            let start = i;
            while i < chars.len()
                && (chars[i].is_ascii_alphanumeric() || chars[i] == '.' || chars[i] == '_')
            {
                i += 1;
            }
            out.push(chars[start..i].iter().collect());
            continue;
        }
        if let Some(pair) = chars.get(i..i + 2).map(String::from_iter) {
            if TWO_CHAR.contains(&pair.as_str()) {
                out.push(pair);
                i += 2;
                continue;
            }
        }
        if !STRUCTURAL.contains(&c) {
            out.push(c.to_string());
        }
        i += 1;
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
