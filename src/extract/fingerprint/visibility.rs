//! Public export and visibility classification for AST symbols (schema v23).

use tree_sitter::Node;

use crate::parse::Lang;

/// True when a symbol is publicly visible outside its module/crate/package
/// (`pub` in Rust excluding `pub(crate)`/`pub(super)`/`pub(in ...)`,
/// `export` in TS/JS, or top-level non-underscore in Python).
pub(super) fn is_public_vis(lang: Lang, name: &str, node: Node<'_>, src: &[u8]) -> bool {
    match lang {
        Lang::Rust => {
            let mut cur = node.walk();
            for ch in node.children(&mut cur) {
                if ch.kind() == "visibility_modifier" {
                    return ch.utf8_text(src).is_ok_and(|t| t.trim() == "pub");
                }
            }
            node.utf8_text(src).is_ok_and(|t| {
                let trimmed = t.trim_start();
                trimmed.starts_with("pub ") && !trimmed.starts_with("pub(")
            })
        }
        Lang::TypeScript | Lang::Tsx | Lang::JavaScript => {
            node.parent()
                .is_some_and(|p| p.kind() == "export_statement")
                || node
                    .utf8_text(src)
                    .is_ok_and(|t| t.trim_start().starts_with("export "))
        }
        Lang::Python => {
            !name.starts_with('_') && node.parent().is_some_and(|p| p.kind() == "module")
        }
        _ => false,
    }
}

/// True when a symbol is `main` or publicly exported from a package/crate root file.
pub(super) fn is_root_public_export(
    lang: Lang,
    rel_path: &str,
    name: &str,
    node: Node<'_>,
    src: &[u8],
) -> bool {
    if name == "main" {
        return true;
    }
    let file_name = rel_path.rsplit('/').next().unwrap_or(rel_path);
    let is_root_file = matches!(
        file_name,
        "lib.rs" | "mod.rs" | "__init__.py" | "index.ts" | "index.tsx" | "index.js" | "index.jsx"
    );
    is_root_file && is_public_vis(lang, name, node, src)
}
