//! Candidate guards and deterministic canonical ordering shared by D1-D5.

use super::corpus::SymbolData;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum LangFamily {
    Python,
    TsJs,
    Rust,
    Other(u64),
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct CanonicalKey<'a> {
    pub(crate) callers: i64,
    pub(crate) pagerank_q: i64,
    pub(crate) file: &'a str,
    pub(crate) line: i64,
    pub(crate) qualname: &'a str,
}

pub(crate) fn beats_canonical(candidate: CanonicalKey<'_>, target: CanonicalKey<'_>) -> bool {
    if candidate.callers != target.callers {
        candidate.callers > target.callers
    } else if candidate.pagerank_q != target.pagerank_q {
        candidate.pagerank_q > target.pagerank_q
    } else {
        (candidate.file, candidate.line, candidate.qualname)
            < (target.file, target.line, target.qualname)
    }
}

pub(crate) fn spans_overlap(a_start: i64, a_end: i64, b_start: i64, b_end: i64) -> bool {
    !(a_end < b_start || a_start > b_end)
}

/// GUARD-LANG: Python, TsJs, Rust, or a hash of the lowercase extension.
pub(crate) fn language_family(file: &str) -> LangFamily {
    let ext = file.rsplit_once('.').map(|(_, e)| e).unwrap_or("");
    match ext {
        "py" | "pyi" => LangFamily::Python,
        "ts" | "tsx" | "js" | "jsx" | "mjs" | "cjs" | "mts" | "cts" => LangFamily::TsJs,
        "rs" => LangFamily::Rust,
        other => LangFamily::Other(crate::hash::fnv1a64(other.to_ascii_lowercase().as_bytes())),
    }
}

pub(crate) fn language_family_for(file: &str, ast_flags: u32) -> LangFamily {
    if (ast_flags & crate::extract::fingerprint::AST_FLAG_INLINE_SCRIPT) != 0 {
        LangFamily::TsJs
    } else {
        language_family(file)
    }
}

pub(super) fn cross_language(a: &SymbolData, b: &SymbolData) -> bool {
    a.lang_family != b.lang_family
}

/// Deterministic canonical ordering: more callers wins; ties use the
/// ascending (file, line, qualname) key.
pub(super) fn is_more_canonical(candidate: &SymbolData, target: &SymbolData) -> bool {
    beats_canonical(
        CanonicalKey {
            callers: candidate.inbound_callers,
            pagerank_q: candidate.pagerank_q,
            file: &candidate.file_path,
            line: candidate.line_start,
            qualname: &candidate.qualname,
        },
        CanonicalKey {
            callers: target.inbound_callers,
            pagerank_q: target.pagerank_q,
            file: &target.file_path,
            line: target.line_start,
            qualname: &target.qualname,
        },
    )
}

/// Numbered siblings share a stem and are a deliberate family, not twins.
pub(super) fn strip_trailing_digits(name: &str) -> &str {
    name.trim_end_matches(|c: char| c.is_ascii_digit() || c == '_')
}

/// Jaccard similarity given intersection and union counts.
pub(super) fn jaccard(intersection: usize, union: usize) -> f64 {
    if union == 0 {
        0.0
    } else {
        intersection as f64 / union as f64
    }
}
