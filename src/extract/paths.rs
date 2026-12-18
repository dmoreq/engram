use crate::parse::SOURCE_EXTENSIONS;

use super::walk::resolve_ts_module;

/// Test classification (schema v8).
pub(crate) fn is_test_path(rel: &str) -> bool {
    let lower = rel.to_ascii_lowercase();
    let file = lower.rsplit('/').next().unwrap_or(&lower);
    let dir_part = &lower[..lower.len() - file.len()];
    let dir_hit = dir_part
        .split('/')
        .any(|seg| matches!(seg, "tests" | "test" | "__tests__" | "e2e" | "playwright"));
    let file_hit = (file.starts_with("test_") && file.ends_with(".py"))
        || file == "tests.rs"
        || file == "test.rs"
        || file.ends_with("_test.py")
        || file.ends_with("_test.go")
        || file.ends_with("_test.dart")
        || file.ends_with("_test.rs")
        || file.ends_with("_tests.rs");
    let dotted_hit = lower.contains(".test.") || lower.contains(".spec.");
    dir_hit || file_hit || dotted_hit
}

/// True when a file is production source code eligible for `eg arch` analysis
/// (excludes tests, web markup/style/SVG assets, examples, benches, docs, fixtures, and scripts).
pub(crate) fn is_arch_code_file(rel: &str) -> bool {
    if is_test_path(rel) {
        return false;
    }
    let lower = rel.to_ascii_lowercase();
    if [".svg", ".html", ".htm", ".css"]
        .iter()
        .any(|ext| lower.ends_with(ext))
    {
        return false;
    }
    !lower.split('/').any(|seg| {
        matches!(
            seg,
            "examples" | "example" | "benches" | "bench" | "docs" | "doc" | "fixtures" | "scripts"
        )
    })
}

pub(crate) fn is_test_name(name: &str) -> bool {
    name.to_ascii_lowercase().starts_with("test_")
        || (name.starts_with("test") && name.chars().nth(4).is_some_and(|c| c.is_ascii_uppercase()))
}

/// Derive the dot-joined module path from the repo-relative file path.
/// Package/root markers (`__init__.py`, `index.*` TS/JS files, `mod.rs`,
/// `lib.rs`) collapse into the containing module path.
pub fn module_path_for(rel: &str) -> (String, bool) {
    let file_name = rel.rsplit('/').next().unwrap_or(rel);
    let is_py_pkg = file_name == "__init__.py";
    let is_ts_pkg = SOURCE_EXTENSIONS
        .iter()
        .any(|(ext, lang)| lang.is_ts_js() && file_name.strip_suffix(ext) == Some("index"));
    let is_rust_root = file_name == "mod.rs" || file_name == "lib.rs";
    // Web markup/style files keep their extension in the module identity so
    // `index.html`, `index.css`, and `index.js` never collapse into one name.
    let is_web_file = SOURCE_EXTENSIONS
        .iter()
        .any(|(ext, lang)| lang.is_web() && file_name.ends_with(ext));
    if is_web_file {
        return (rel.replace('/', "."), false);
    }
    if is_py_pkg || is_ts_pkg || is_rust_root {
        let dir = rel
            .strip_suffix(file_name)
            .unwrap_or(rel)
            .trim_end_matches('/')
            .replace('/', ".");
        if dir.is_empty() {
            if is_rust_root {
                return (file_name.trim_end_matches(".rs").to_string(), true);
            }
            return ("root".to_string(), true);
        }
        return (dir, true);
    }
    let stem = SOURCE_EXTENSIONS
        .iter()
        .find_map(|(ext, _)| rel.strip_suffix(ext))
        .unwrap_or(rel);
    if stem.is_empty() {
        return ("root".to_string(), false);
    }
    (stem.replace('/', "."), false)
}

pub(super) fn rust_crate_root(rel: &str) -> Option<String> {
    let file_name = rel.rsplit('/').next().unwrap_or(rel);
    match rel.rfind("/src/") {
        Some(i) => Some(format!("{}.src", rel[..i].replace('/', "."))),
        None if rel.starts_with("src/") => Some("src".to_string()),
        None if file_name == "lib.rs" || file_name == "main.rs" => Some(String::new()),
        None => None,
    }
}

pub(super) fn rust_lib_root(rel: &str) -> Option<String> {
    if let Some(root) = rust_crate_root(rel) {
        return Some(root);
    }
    for marker in ["tests", "examples", "benches"] {
        let mid = format!("/{marker}/");
        if let Some(i) = rel.rfind(&mid) {
            return Some(format!("{}.src", rel[..i].replace('/', ".")));
        }
        let head = format!("{marker}/");
        if rel.starts_with(&head) {
            return Some("src".to_string());
        }
    }
    None
}

/// Markup/style extensions resolved as module-path imports (`<script src>`,
/// `<link href>`, `<img src>`, CSS `@import`, JS `import './x.css'`).
const WEB_ASSET_EXTENSIONS: &[&str] = &[".css", ".html", ".htm", ".svg"];

/// Resolve one web asset reference (`<script src>`, `<link href>`, `<img>`,
/// `<use>`, CSS `@import`, JS CSS/SVG import) to the module identity the
/// extractors registered. Returns `None` for external URLs, fragments,
/// query-only references, and non-source assets. Relative paths resolve
/// against `dir` (the importing file's dot-joined directory); a leading `/`
/// resolves from the repository root.
pub(crate) fn resolve_web_asset(source: &str, dir: &str) -> Option<String> {
    let src = source.trim();
    if src.is_empty() || src.starts_with('#') {
        return None;
    }
    let lower = src.to_ascii_lowercase();
    let external = [
        "http://",
        "https://",
        "//",
        "data:",
        "mailto:",
        "javascript:",
        "about:",
        "blob:",
    ];
    if external.iter().any(|prefix| lower.starts_with(prefix)) {
        return None;
    }
    // A query string or fragment is not part of the file identity.
    let path = src.split(['?', '#']).next().unwrap_or(src);
    let absolute = path.starts_with('/');
    let file = path.rsplit('/').next().unwrap_or(path);
    if lang_is_ts_js(file) {
        let base = if absolute { "" } else { dir };
        return Some(resolve_ts_module(path.trim_start_matches('/'), base));
    }
    if !WEB_ASSET_EXTENSIONS
        .iter()
        .any(|ext| file.to_ascii_lowercase().ends_with(ext))
    {
        return None;
    }
    let mut parts: Vec<&str> = if absolute || dir.is_empty() {
        Vec::new()
    } else {
        dir.split('.').collect()
    };
    for seg in path.split('/').filter(|s| !s.is_empty()) {
        match seg {
            ".." => {
                parts.pop();
            }
            "." => {}
            _ => parts.push(seg),
        }
    }
    (!parts.is_empty()).then(|| parts.join("."))
}

fn lang_is_ts_js(file: &str) -> bool {
    SOURCE_EXTENSIONS
        .iter()
        .any(|(ext, lang)| lang.is_ts_js() && file.ends_with(ext))
}
