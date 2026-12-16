//! Identifier tokenization and the stoplist that filters prelude/utility
//! callees and high-frequency shared names.

use super::corpus::SymbolData;
use super::*;
use std::collections::HashMap;

use crate::extract::split_ident;

/// Standard prelude/utility constructors and methods excluded from callee footprint.
/// Sorted for `binary_search`.
const STOPLIST: &[&str] = &[
    "Array",
    "Default.default",
    "Default::default",
    "Err",
    "None",
    "Object",
    "Ok",
    "Promise",
    "Promise.all",
    "Promise.resolve",
    "Some",
    "String.new",
    "String::new",
    "Vec.new",
    "Vec::new",
    "and_then",
    "any",
    "as_ref",
    "as_str",
    "bool",
    "boolean",
    "clone",
    "cls",
    "collect",
    "console",
    "contains",
    "def",
    "dict",
    "eprintln",
    "error",
    "float",
    "format",
    "from",
    "get",
    "insert",
    "int",
    "into",
    "into_iter",
    "is_empty",
    "isinstance",
    "iter",
    "len",
    "list",
    "log",
    "map",
    "new",
    "number",
    "open",
    "print",
    "println",
    "push",
    "range",
    "self",
    "set",
    "str",
    "string",
    "to_string",
    "tuple",
    "unwrap",
    "unwrap_or",
    "unwrap_or_default",
    "void",
    "warn",
];

pub(super) fn tokenize_name_sig(name: &str, sig: &str) -> (HashSet<String>, HashSet<String>) {
    let mut type_tokens = HashSet::new();
    let mut name_tokens = HashSet::new();
    let mut push_token = |tok: &str, typed: bool, from_name: bool| {
        let lower = tok.to_ascii_lowercase();
        if keep_token(&lower) {
            if typed {
                type_tokens.insert(lower.clone());
            }
            if from_name {
                name_tokens.insert(lower);
            }
        }
    };

    for tok in split_ident(name).split_whitespace() {
        push_token(tok, false, true);
    }

    if let Some((params, ret)) = split_signature_parts(sig) {
        for param in split_top_level_commas(params) {
            for tok in split_ident(param).split_whitespace() {
                push_token(tok, true, false);
            }
        }
        if !ret.is_empty() {
            for tok in split_ident(ret).split_whitespace() {
                push_token(tok, true, false);
            }
        }
    }

    (type_tokens, name_tokens)
}

fn split_signature_parts(sig: &str) -> Option<(&str, &str)> {
    let open = sig.find('(')?;
    let bytes = sig.as_bytes();
    let mut depth = 0usize;
    let mut close = None;
    for (idx, &b) in bytes[open..].iter().enumerate() {
        match b {
            b'(' => depth += 1,
            b')' => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    close = Some(open + idx);
                    break;
                }
            }
            _ => {}
        }
    }
    let close = close?;
    let params = &sig[open + 1..close];
    let tail = sig[close + 1..].trim();
    let ret = tail
        .strip_prefix("->")
        .or_else(|| tail.strip_prefix(':'))
        .unwrap_or("")
        .trim();
    Some((params, ret))
}

fn split_top_level_commas(s: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut paren = 0usize;
    let mut angle = 0usize;
    let mut bracket = 0usize;
    let mut start = 0usize;
    let bytes = s.as_bytes();
    for (idx, &b) in bytes.iter().enumerate() {
        match b {
            b'(' => paren += 1,
            b')' => paren = paren.saturating_sub(1),
            b'<' => angle += 1,
            b'>' => {
                if idx > 0 && bytes[idx - 1] != b'=' && bytes[idx - 1] != b'-' {
                    angle = angle.saturating_sub(1);
                }
            }
            b'[' => bracket += 1,
            b']' => bracket = bracket.saturating_sub(1),
            b',' if paren == 0 && angle == 0 && bracket == 0 => {
                out.push(s[start..idx].trim());
                start = idx + 1;
            }
            _ => {}
        }
    }
    let tail = s[start..].trim();
    if !tail.is_empty() {
        out.push(tail);
    }
    out
}

/// Count non-empty top-level comma-separated parameters with zero allocations.
fn count_top_level_params(s: &str) -> usize {
    let (mut paren, mut angle, mut bracket) = (0usize, 0usize, 0usize);
    let (mut start, mut count) = (0usize, 0usize);
    let bytes = s.as_bytes();
    for (idx, &b) in bytes.iter().enumerate() {
        match b {
            b'(' => paren += 1,
            b')' => paren = paren.saturating_sub(1),
            b'<' => angle += 1,
            b'>' if idx > 0 && bytes[idx - 1] != b'=' && bytes[idx - 1] != b'-' => {
                angle = angle.saturating_sub(1);
            }
            b'[' => bracket += 1,
            b']' => bracket = bracket.saturating_sub(1),
            b',' if paren == 0 && angle == 0 && bracket == 0 => {
                if !s[start..idx].trim().is_empty() {
                    count += 1;
                }
                start = idx + 1;
            }
            _ => {}
        }
    }
    if !s[start..].trim().is_empty() {
        count += 1;
    }
    count
}

fn is_wildcard_return(ret: &str) -> bool {
    let mut parts = ret.split_whitespace();
    let Some(first) = parts.next() else {
        return true;
    };
    parts.next().is_none()
        && (first.eq_ignore_ascii_case("any")
            || first.eq_ignore_ascii_case("unknown")
            || first.eq_ignore_ascii_case("object")
            || first.eq_ignore_ascii_case("self"))
}

fn returns_equal_normalized(a: &str, b: &str) -> bool {
    let mut ia = a.split_whitespace();
    let mut ib = b.split_whitespace();
    loop {
        match (ia.next(), ib.next()) {
            (None, None) => return true,
            (Some(x), Some(y)) if x.eq_ignore_ascii_case(y) => {}
            _ => return false,
        }
    }
}

/// Guard against semantic-neighbor decoy pairs with incompatible parameter
/// arity (`|arity_a - arity_b| > 1`) or contradictory concrete return types.
pub(super) fn signatures_compatible(sig_a: &str, sig_b: &str) -> bool {
    let (Some((pa, ra)), Some((pb, rb))) =
        (split_signature_parts(sig_a), split_signature_parts(sig_b))
    else {
        return true;
    };
    if count_top_level_params(pa).abs_diff(count_top_level_params(pb)) > 1 {
        return false;
    }
    if is_wildcard_return(ra) || is_wildcard_return(rb) {
        return true;
    }
    returns_equal_normalized(ra, rb)
}

/// Shared tokenizer guard: keep lowercase tokens of at least three characters
/// that the stoplist does not cover.
fn keep_token(lower: &str) -> bool {
    lower.len() >= 3 && !STOPLIST.iter().any(|s| s.eq_ignore_ascii_case(lower))
}

/// Name tokens carried by more than 5% of the corpus are generic vocabulary,
/// not a distinctive interface signature. Pruning them keeps D2's posting
/// lists bounded on corpora with a shared parameter/name vocabulary.
pub(super) fn build_name_stoplist(symbols: &HashMap<i64, SymbolData>) -> HashSet<String> {
    let mut freq: HashMap<&str, usize> = HashMap::new();
    for symbol in symbols.values() {
        for token in &symbol.name_tokens {
            *freq.entry(token.as_str()).or_default() += 1;
        }
    }
    let threshold = (symbols.len() as f64 * 0.05).max(10.0) as usize;
    freq.into_iter()
        .filter(|(_, count)| *count > threshold)
        .map(|(token, _)| token.to_string())
        .collect()
}

pub(super) fn build_stoplist(symbols: &HashMap<i64, SymbolData>) -> HashSet<String> {
    let mut stopset: HashSet<String> = STOPLIST.iter().map(|&s| s.to_string()).collect();
    let mut freq: HashMap<&str, usize> = HashMap::new();
    let total = symbols.len();

    for sym in symbols.values() {
        for callee in &sym.all_callees {
            *freq.entry(callee.as_str()).or_default() += 1;
        }
    }

    let threshold = (total as f64 * 0.05).max(4.0) as usize;
    for (callee, count) in freq {
        if count >= threshold && !is_raw_client(callee) {
            stopset.insert(callee.to_string());
        }
    }
    stopset
}

#[cfg(test)]
mod tests {
    use super::signatures_compatible;

    #[test]
    fn signatures_compatible_blocks_arity_and_return_mismatches() {
        assert!(signatures_compatible(
            "(seq: Sequence) -> bool",
            "(mapping: Mapping) -> bool"
        ));
        assert!(signatures_compatible("(a: int)", "(a: int, b: int)"));
        assert!(!signatures_compatible(
            "(a: int)",
            "(a: int, b: int, c: int)"
        ));
        assert!(!signatures_compatible(
            "(a: int) -> bool",
            "(a: int) -> str"
        ));
        assert!(signatures_compatible("(a: int) -> bool", "(a: int)"));
        assert!(signatures_compatible(
            "(a: dict[str, int]) -> Result<i32,  Error>",
            "(b: map<str, int>) -> result<i32, error>"
        ));
        assert!(signatures_compatible("(a: int) -> Any", "(b: int) -> bool"));
        assert!(signatures_compatible("() -> int", "(a: int) -> int"));
    }
}
