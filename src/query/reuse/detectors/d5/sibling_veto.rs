//! Co-branch sibling, composition, scale-asymmetry, and domain-role guards
//! for D5 semantic clone candidates.

use std::collections::{HashMap, HashSet};

use super::super::super::guards::LangFamily;
use super::super::super::judge::veto::normalize_snippet;
use super::{EmbeddedSymbol, TargetSymbol};

/// Returns `true` when `target` and `cand` are demonstrably distinct roles or
/// co-branch siblings rather than semantic duplicates.
pub(super) fn veto_d5_pair(
    target: &TargetSymbol,
    cand: &EmbeddedSymbol,
    target_body: &str,
    cand_body: &str,
    direct_callers: &HashMap<i64, HashSet<i64>>,
) -> bool {
    co_branch_siblings(target, cand, direct_callers)
        || body_calls_other(&target.qualname, target_body, &cand.qualname, cand_body)
        || scale_asymmetric(target_body, &target.lang_name, cand_body, &cand.lang)
        || disjoint_domain_roles(target, cand, target_body, cand_body)
}

fn co_branch_siblings(
    target: &TargetSymbol,
    cand: &EmbeddedSymbol,
    direct_callers: &HashMap<i64, HashSet<i64>>,
) -> bool {
    let (Some(tc), Some(cc)) = (direct_callers.get(&target.id), direct_callers.get(&cand.id))
    else {
        return false;
    };
    if tc.is_empty() || cc.is_empty() {
        return false;
    }
    let parent_t = target.file_path.rsplit_once('/').map_or("", |(d, _)| d);
    let parent_c = cand.file_path.rsplit_once('/').map_or("", |(d, _)| d);
    if parent_t != parent_c {
        return false;
    }
    let shared = tc.intersection(cc).count();
    shared * 2 >= tc.len().min(cc.len())
}

fn short_name(qualname: &str) -> &str {
    qualname.rsplit('.').next().unwrap_or(qualname)
}

fn body_calls_fn(body: &str, name: &str) -> bool {
    if name.len() < 4 {
        return false;
    }
    let bytes = body.as_bytes();
    let needle = name.as_bytes();
    let mut start = 0;
    while let Some(pos) = body[start..].find(name) {
        let abs = start + pos;
        let left_ok =
            abs == 0 || !(bytes[abs - 1].is_ascii_alphanumeric() || bytes[abs - 1] == b'_');
        let after = abs + needle.len();
        if left_ok {
            let mut j = after;
            while j < bytes.len() && bytes[j].is_ascii_whitespace() {
                j += 1;
            }
            if bytes.get(j) == Some(&b'(') {
                return true;
            }
        }
        start = abs + needle.len();
    }
    false
}

fn body_calls_other(t_qn: &str, t_body: &str, c_qn: &str, c_body: &str) -> bool {
    let t_short = short_name(t_qn);
    let c_short = short_name(c_qn);
    if t_short == c_short {
        return false;
    }
    body_calls_fn(t_body, c_short) || body_calls_fn(c_body, t_short)
}

fn scale_asymmetric(t_body: &str, t_lang: &str, c_body: &str, c_lang: &str) -> bool {
    let lt = normalize_snippet(t_body, t_lang).len();
    let lc = normalize_snippet(c_body, c_lang).len();
    lt.max(lc) > lt.min(lc) * 2 + 12
}

fn is_clone_tag_token(tok: &str) -> bool {
    let bytes = tok.as_bytes();
    if bytes.is_empty() || bytes.iter().all(|b| b.is_ascii_digit()) {
        return true;
    }
    matches!(bytes[0], b'n' | b'd')
        && bytes.len() >= 2
        && bytes[1..].iter().all(|b| b.is_ascii_digit())
}

fn ident_tokens(short: &str) -> Vec<String> {
    crate::extract::split_ident(short)
        .split_whitespace()
        .map(str::to_ascii_lowercase)
        .filter(|t| !is_clone_tag_token(t))
        .collect()
}

fn role_flags(toks: &[String], sig: &str) -> (bool, bool, bool, bool, bool, bool) {
    let has_structure = toks.iter().any(|t| t == "structure");
    let has_unstructure = toks.iter().any(|t| t == "unstructure");
    let has_encode = toks
        .iter()
        .any(|t| matches!(t.as_str(), "encode" | "serialize" | "dumps"));
    let has_decode = toks
        .iter()
        .any(|t| matches!(t.as_str(), "decode" | "deserialize" | "loads"));
    let is_pred = toks
        .first()
        .is_some_and(|t| matches!(t.as_str(), "is" | "has" | "can"))
        || sig.trim_end().ends_with("-> bool");
    let is_factory = toks.last().is_some_and(|t| t == "factory")
        || toks
            .first()
            .is_some_and(|t| matches!(t.as_str(), "configure" | "structure" | "unstructure"));
    (
        has_structure && !has_unstructure,
        has_unstructure,
        has_encode && !has_decode,
        has_decode && !has_encode,
        is_pred,
        is_factory,
    )
}

fn type_families(toks: &[String]) -> u8 {
    let mut mask = 0u8;
    for t in toks {
        match t.as_str() {
            "sequence" | "list" | "tuple" | "deque" | "iterable" | "seq" => mask |= 1,
            "set" | "frozenset" => mask |= 2,
            "mapping" | "dict" => mask |= 4,
            "literal" | "literals" | "enum" | "enums" | "sentinel" | "sentinels" => mask |= 8,
            _ => {}
        }
    }
    mask
}

fn python_codecs(qn: &str, body: &str) -> u16 {
    let mut mask = 0u16;
    for (bit, kw) in [
        (1 << 0, "orjson"),
        (1 << 1, "ujson"),
        (1 << 2, "msgpack"),
        (1 << 3, "msgspec"),
        (1 << 4, "bson"),
        (1 << 5, "b85encode"),
        (1 << 6, "yaml"),
        (1 << 7, "cbor2"),
        (1 << 11, "tomllib"),
        (1 << 11, "tomli"),
    ] {
        if qn.contains(kw) || body.contains(kw) {
            mask |= bit;
        }
    }
    mask
}

fn disjoint_domain_roles(
    target: &TargetSymbol,
    cand: &EmbeddedSymbol,
    target_body: &str,
    cand_body: &str,
) -> bool {
    let t_toks = ident_tokens(short_name(&target.qualname));
    let c_toks = ident_tokens(short_name(&cand.qualname));
    let (ts, tu, te, td, t_pred, t_fac) = role_flags(&t_toks, &target.signature);
    let (cs, cu, ce, cd, c_pred, c_fac) = role_flags(&c_toks, &cand.signature);
    if (ts && cu)
        || (tu && cs)
        || (te && cd)
        || (td && ce)
        || (t_pred && c_fac)
        || (c_pred && t_fac)
    {
        return true;
    }
    let tf = type_families(&t_toks);
    let cf = type_families(&c_toks);
    if tf != 0 && cf != 0 && (tf & cf) == 0 {
        return true;
    }
    if target.lang_family == LangFamily::Python {
        let tc = python_codecs(&target.qualname, target_body);
        let cc = python_codecs(&cand.qualname, cand_body);
        if tc != 0 && cc != 0 && (tc & cc) == 0 {
            return true;
        }
    }
    false
}
