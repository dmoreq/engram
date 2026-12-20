//! tree-sitter parsing with per-file ERROR/MISSING node accounting.
//! parse_status: ok (0 error nodes) | partial (some error nodes) | failed
//! (reserved for catastrophic parse failures; tree-sitter always yields a tree).

use tree_sitter::{Language, Node, Parser, Tree};

use crate::error::{EgError, Result};

/// Source language, derived from the file extension (P2: TS/TSX/JSX added;
/// web stack: HTML/SVG/CSS added).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Lang {
    Python,
    TypeScript,
    Tsx,
    JavaScript,
    Rust,
    Html,
    Svg,
    Css,
}

/// The single source of truth for source-extension vocabulary: one row per
/// supported extension, dotted as it appears in paths, with its language.
/// Every other surface derives from this table — the walk allowlist
/// (`walk::source_exts`), `Lang::from_rel`, module stems and `index.*`
/// package markers (`extract::module_path_for`), the TS/JS import resolution
/// order (`extract::walk::typescript`), and the path guards in `query` — so
/// adding an extension is one line here.
pub const SOURCE_EXTENSIONS: &[(&str, Lang)] = &[
    (".py", Lang::Python),
    (".ts", Lang::TypeScript),
    (".tsx", Lang::Tsx),
    (".js", Lang::JavaScript),
    (".jsx", Lang::JavaScript),
    (".mts", Lang::TypeScript),
    (".cts", Lang::TypeScript),
    (".mjs", Lang::JavaScript),
    (".cjs", Lang::JavaScript),
    (".rs", Lang::Rust),
    (".html", Lang::Html),
    (".htm", Lang::Html),
    (".svg", Lang::Svg),
    (".css", Lang::Css),
];

impl Lang {
    /// Language for a repo-relative path; `None` when the extension is not in
    /// `SOURCE_EXTENSIONS`. An unknown extension is the caller's explicit
    /// error — never a silent default language.
    pub fn from_rel(rel: &str) -> Option<Lang> {
        let name = rel.rsplit('/').next().unwrap_or(rel);
        SOURCE_EXTENSIONS
            .iter()
            .find(|(ext, _)| name.ends_with(ext))
            .map(|(_, lang)| *lang)
    }

    /// Fixed slot index for per-language parser caching in `ParserSlot`.
    pub const fn slot_index(self) -> usize {
        match self {
            Lang::Python => 0,
            Lang::TypeScript => 1,
            Lang::Tsx => 2,
            Lang::JavaScript => 3,
            Lang::Rust => 4,
            Lang::Html => 5,
            Lang::Svg => 6,
            Lang::Css => 7,
        }
    }

    /// True for the TS/JS family: import resolution and `index.*` package
    /// markers treat these extensions as one group.
    pub fn is_ts_js(self) -> bool {
        matches!(self, Lang::TypeScript | Lang::Tsx | Lang::JavaScript)
    }

    /// True for the web markup/style family (HTML, SVG, CSS). These grammars
    /// share the reference-resolution contract but no callable extraction.
    pub fn is_web(self) -> bool {
        matches!(self, Lang::Html | Lang::Svg | Lang::Css)
    }
}

/// Bare (dot-less) extension membership: `query` treats a final path segment
/// naming a source extension as a file, not a directory.
pub fn is_source_ext(ext: &str) -> bool {
    SOURCE_EXTENSIONS
        .iter()
        .any(|(dotted, _)| &dotted[1..] == ext)
}

/// Bare extension names in table order (the walk allowlist derives from it).
pub fn source_ext_names() -> impl Iterator<Item = &'static str> {
    SOURCE_EXTENSIONS.iter().map(|(dotted, _)| &dotted[1..])
}

impl Lang {
    pub fn grammar(self) -> Result<Language> {
        let lang: Language = match self {
            Lang::Python => tree_sitter_python::LANGUAGE.into(),
            Lang::TypeScript => tree_sitter_typescript::LANGUAGE_TYPESCRIPT.into(),
            Lang::Tsx => tree_sitter_typescript::LANGUAGE_TSX.into(),
            Lang::JavaScript => tree_sitter_javascript::LANGUAGE.into(),
            Lang::Rust => tree_sitter_rust::LANGUAGE.into(),
            // SVG reuses the HTML grammar: an `.svg` file is XML-with-HTML-ish
            // tags, and tree-sitter-html yields start_tag/attribute nodes for
            // it, which is all the extractor reads.
            Lang::Html | Lang::Svg => tree_sitter_html::LANGUAGE.into(),
            Lang::Css => tree_sitter_css::LANGUAGE.into(),
        };
        Ok(lang)
    }
}

/// Lib API used by tests and fixtures.
pub struct ParsedFile {
    pub tree: Tree,
    pub error_nodes: usize,
    pub status: &'static str,
}

/// One-pass per-file syntax stats: error/missing nodes and status.
pub struct SyntaxStats {
    pub error_nodes: usize,
    pub status: &'static str,
}

/// Worker-local parser cache: one `Parser` per language per build worker so
/// switching between `.rs`/`.py`/`.ts` files never reloads a Tree-sitter grammar.
pub struct ParserSlot {
    parsers: [Option<Parser>; 8],
}

impl Default for ParserSlot {
    fn default() -> ParserSlot {
        ParserSlot::new()
    }
}

impl ParserSlot {
    pub fn new() -> ParserSlot {
        ParserSlot {
            parsers: [const { None }; 8],
        }
    }

    pub fn parse(&mut self, src: &[u8], lang: Lang) -> Result<Tree> {
        let slot = &mut self.parsers[lang.slot_index()];
        let parser = match slot {
            Some(p) => p,
            None => {
                let mut p = Parser::new();
                p.set_language(&lang.grammar()?)
                    .map_err(|e| EgError::Internal(format!("grammar load failed: {e}")))?;
                slot.insert(p)
            }
        };
        // The HTML grammar has no processing-instruction rule, so a standard
        // SVG prologue (`<?xml ...?>` and the SVG DOCTYPE) would be recorded
        // as parse errors and could trip the build's parse-error-rate abort.
        // Blank those declarations in place: same byte length, so every node
        // position and line number still matches the source on disk.
        let sanitized = (lang == Lang::Svg).then(|| sanitize_svg(src)).flatten();
        let bytes = sanitized.as_deref().unwrap_or(src);
        parser
            .parse(bytes, None)
            .ok_or_else(|| EgError::Internal("tree-sitter returned no tree".to_string()))
    }
}

/// Blank a leading run of XML/DOCTYPE declarations with spaces, preserving
/// newlines so row numbers stay identical. `None` when nothing was blanked.
fn sanitize_svg(src: &[u8]) -> Option<Vec<u8>> {
    let mut cursor = 0usize;
    let mut blank_ranges = Vec::new();
    loop {
        while cursor < src.len() && src[cursor].is_ascii_whitespace() {
            cursor += 1;
        }
        let rest = &src[cursor..];
        let (end, blank) = if rest.starts_with(b"<?") {
            (find_bytes(rest, b"?>").map(|i| i + 2), true)
        } else if starts_with_ignore_case(rest, b"<!doctype") {
            (find_doctype_end(rest), true)
        } else if rest.starts_with(b"<!--") {
            (find_bytes(rest, b"-->").map(|i| i + 3), false)
        } else {
            (None, false)
        };
        let Some(end) = end else { break };
        if blank {
            blank_ranges.push(cursor..cursor + end);
        }
        cursor += end;
    }
    if blank_ranges.is_empty() {
        return None;
    }
    let mut out = src.to_vec();
    for range in blank_ranges {
        for byte in &mut out[range] {
            if *byte != b'\n' && *byte != b'\r' {
                *byte = b' ';
            }
        }
    }
    Some(out)
}

fn starts_with_ignore_case(haystack: &[u8], needle: &[u8]) -> bool {
    haystack.len() >= needle.len() && haystack[..needle.len()].eq_ignore_ascii_case(needle)
}

fn find_bytes(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack
        .windows(needle.len())
        .position(|window| window == needle)
}

/// The `>` that closes a DOCTYPE, skipping quoted strings and an internal
/// subset (`[...]`).
fn find_doctype_end(src: &[u8]) -> Option<usize> {
    let mut quote: Option<u8> = None;
    let mut depth = 0usize;
    for (i, &byte) in src.iter().enumerate() {
        match (quote, byte) {
            (Some(q), b) if b == q => quote = None,
            (Some(_), _) => {}
            (None, b'"' | b'\'') => quote = Some(byte),
            (None, b'[') => depth += 1,
            (None, b']') => depth = depth.saturating_sub(1),
            (None, b'>') if depth == 0 => return Some(i + 1),
            _ => {}
        }
    }
    None
}

/// Default worker count for parallel extraction and resolution.
pub(crate) fn default_worker_count() -> usize {
    if let Some(n) = std::env::var("ENGRAM_WORKERS")
        .ok()
        .and_then(|v| v.parse::<usize>().ok())
    {
        return n.clamp(1, 16);
    }
    std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(1)
        .clamp(1, 16)
}

/// Test/fixture helper: parse and count error nodes in one call.
pub fn parse_source(src: &[u8], lang: Lang) -> Result<ParsedFile> {
    let tree = ParserSlot::new().parse(src, lang)?;
    let stats = syntax_stats(tree.root_node());
    Ok(ParsedFile {
        tree,
        error_nodes: stats.error_nodes,
        status: stats.status,
    })
}

/// Single tree walk producing error nodes count.
pub fn syntax_stats(root: Node<'_>) -> SyntaxStats {
    if !root.has_error() {
        return SyntaxStats {
            error_nodes: 0,
            status: "ok",
        };
    }
    let mut error_nodes = 0usize;
    let mut stack = vec![root];
    let mut cursor = root.walk();
    while let Some(node) = stack.pop() {
        if node.is_error() || node.is_missing() {
            error_nodes += 1;
        }
        cursor.reset(node);
        for child in node.children(&mut cursor) {
            if child.has_error() {
                stack.push(child);
            }
        }
    }
    SyntaxStats {
        error_nodes,
        status: if error_nodes == 0 { "ok" } else { "partial" },
    }
}
