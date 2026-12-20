//! Build script: derives GRAMMAR_VERSION from the pinned Cargo.lock.
//! The grammar identity gates the fast path, so it must not be a
//! hand-maintained string that can drift from the locked crates.
use std::collections::HashMap;
use std::path::Path;

fn main() {
    println!("cargo:rerun-if-changed=Cargo.lock");
    let dir = std::env::var("CARGO_MANIFEST_DIR").unwrap_or_default();
    let lock = std::fs::read_to_string(Path::new(&dir).join("Cargo.lock")).unwrap_or_default();
    let mut versions: HashMap<String, String> = HashMap::new();
    let mut in_package = false;
    let mut name: Option<String> = None;
    for line in lock.lines() {
        let trimmed = line.trim();
        if trimmed == "[[package]]" {
            in_package = true;
            name = None;
        } else if trimmed.starts_with('[') {
            in_package = false;
            name = None;
        } else if in_package {
            if let Some(rest) = trimmed.strip_prefix("name = ") {
                name = Some(rest.trim_matches('"').to_string());
            } else if let Some(rest) = trimmed.strip_prefix("version = ") {
                if let Some(pkg) = name.take() {
                    versions
                        .entry(pkg)
                        .or_insert_with(|| rest.trim_matches('"').to_string());
                }
            }
        }
    }
    let pair = |crate_name: &str, short: &str| {
        versions
            .get(crate_name)
            .map(|v| format!("{short}-{v}"))
            .unwrap_or_else(|| format!("{short}-unknown"))
    };
    let value = format!(
        "{}+{}+{}+{}+{}+{}",
        pair("tree-sitter-python", "py"),
        pair("tree-sitter-typescript", "ts"),
        pair("tree-sitter-javascript", "js"),
        pair("tree-sitter-rust", "rs"),
        pair("tree-sitter-html", "html"),
        pair("tree-sitter-css", "css")
    );
    println!("cargo:rustc-env=ENGRAM_GRAMMAR_VERSION={value}");
}
