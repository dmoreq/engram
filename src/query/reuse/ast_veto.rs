//! Thin cached wrapper over `judge::veto` for Layer 1 `D_AST`.

use std::cell::RefCell;
use std::collections::HashMap;
use std::path::Path;
use std::rc::Rc;

use super::corpus::SymbolData;
use super::guards::LangFamily;
use super::judge::veto::{normalize_snippet, single_site_veto_tokens};

/// Per-scan cache of bounded file contents and normalized symbol tokens.
#[derive(Default)]
pub(super) struct VetoCache {
    files: RefCell<HashMap<String, Option<Rc<str>>>>,
    tokens: RefCell<HashMap<i64, Option<Rc<Vec<String>>>>>,
}

impl VetoCache {
    fn file_text(&self, root: &Path, rel: &str) -> Option<Rc<str>> {
        if let Some(cached) = self.files.borrow().get(rel) {
            return cached.as_ref().map(Rc::clone);
        }
        let loaded = read_safe_file(root, rel).map(Rc::<str>::from);
        self.files
            .borrow_mut()
            .insert(rel.to_string(), loaded.as_ref().map(Rc::clone));
        loaded
    }

    fn tokens_for(&self, root: &Path, sym: &SymbolData) -> Option<Rc<Vec<String>>> {
        if let Some(cached) = self.tokens.borrow().get(&sym.id) {
            return cached.as_ref().map(Rc::clone);
        }
        let lang = veto_lang(sym.lang_family);
        let computed = self
            .file_text(root, &sym.file_path)
            .and_then(|text| slice_lines(&text, sym.line_start, sym.line_end))
            .map(|snippet| Rc::new(normalize_snippet(&snippet, lang)));
        self.tokens
            .borrow_mut()
            .insert(sym.id, computed.as_ref().map(Rc::clone));
        computed
    }
}

pub(super) fn is_behavioral_mutant_cached(
    root: &Path,
    cache: &VetoCache,
    a: &SymbolData,
    b: &SymbolData,
) -> bool {
    let (Some(ta), Some(tb)) = (cache.tokens_for(root, a), cache.tokens_for(root, b)) else {
        return false;
    };
    single_site_veto_tokens(&ta, &tb)
}

fn veto_lang(lang: LangFamily) -> &'static str {
    match lang {
        LangFamily::Python => "python",
        LangFamily::Rust => "rust",
        LangFamily::TsJs => "typescript",
        _ => "",
    }
}

fn read_safe_file(root: &Path, rel: &str) -> Option<String> {
    if !crate::query::staleness::safe_index_path(rel) {
        return None;
    }
    let path = crate::walk::contained_path(root, rel)?;
    String::from_utf8(crate::walk::read_bounded(&path).ok()?).ok()
}

fn slice_lines(text: &str, start: i64, end: i64) -> Option<String> {
    if start < 1 || end < start {
        return None;
    }
    let n = (end - start + 1) as usize;
    let lines: Vec<&str> = text.lines().skip((start - 1) as usize).take(n).collect();
    (!lines.is_empty()).then(|| lines.join("\n"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::query::reuse::judge::veto::single_site_veto;

    #[test]
    fn ast_veto_and_judge_veto_share_exact_parity() {
        let cases = [
            (
                "def f(a): return a > 1",
                "def g(b): return b >= 1",
                "python",
                true,
            ),
            (
                "def f(a): return a == -1",
                "def g(b): return b == 1",
                "python",
                true,
            ),
            (
                "function f(a) { return a === 'x'; }",
                "function g(b) { return b !== 'x'; }",
                "typescript",
                true,
            ),
            (
                "fn f<'a>(s: &'a str) -> &'a str { s }",
                "fn g<'b>(t: &'b str) -> &'b str { t }",
                "rust",
                false,
            ),
        ];
        for (left, right, lang, expected) in cases {
            let ta = normalize_snippet(left, lang);
            let tb = normalize_snippet(right, lang);
            assert_eq!(single_site_veto_tokens(&ta, &tb), expected, "{left}");
            assert_eq!(single_site_veto(left, right, lang), expected, "{left}");
        }
    }
}
