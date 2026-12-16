//! Deterministic single-site near-miss veto.
//!
//! `eg-judge` also scores single-operator or single-literal mutants as
//! duplicates. Recognising those edits lexically vetoes the verdict before any
//! model call, so a behaviour change never becomes a duplicate and no IPC
//! round-trip is spent on it.

use std::collections::HashMap;

mod scan;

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
    normalize(scan::tokenize(text, lang))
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
