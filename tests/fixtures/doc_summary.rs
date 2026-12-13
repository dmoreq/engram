//! Documentation-summary extraction fixtures (schema v15): the bounded
//! first-sentence summary that feeds `symbols_fts`.

use engram::extract::{extract_file, FileExtraction};
use engram::parse::{parse_source, Lang};

fn extract(rel: &str, src: &str) -> FileExtraction {
    let lang = Lang::from_rel(rel).unwrap();
    let parsed = parse_source(src.as_bytes(), lang).unwrap();
    extract_file(0, rel, src.as_bytes(), &parsed)
}

fn doc_of(fx: &FileExtraction, qualname: &str) -> String {
    fx.symbols
        .iter()
        .find(|s| s.qualname == qualname)
        .unwrap_or_else(|| panic!("symbol {qualname} missing"))
        .doc_summary
        .clone()
}

#[test]
fn python_docstring_first_sentence_is_extracted() {
    let fx = extract(
        "util.py",
        "def identity(value):\n    \"\"\"Return the value as is.\"\"\"\n    return value\n\n\nclass Widget:\n    \"\"\"A drawable rectangle.\n\n    Extra prose that must not leak.\n    \"\"\"\n\n    def draw(self):\n        pass\n",
    );
    assert_eq!(doc_of(&fx, "util.identity"), "Return the value as is");
    assert_eq!(doc_of(&fx, "util.Widget"), "A drawable rectangle");
    // Negative: a function without a docstring carries no summary.
    assert_eq!(doc_of(&fx, "util.Widget.draw"), "");
}

#[test]
fn python_non_docstring_first_statement_is_ignored() {
    let fx = extract(
        "util.py",
        "def run(value):\n    result = value\n    \"\"\"late docstring\"\"\"\n    return result\n",
    );
    assert_eq!(doc_of(&fx, "util.run"), "");
}

#[test]
fn rust_leading_doc_lines_are_joined() {
    let fx = extract(
        "lib.rs",
        "/// Collapse whitespace into a summary line.\n/// Keeps the first sentence only.\npub fn flatten(text: &str) -> String {\n    text.to_string()\n}\n\npub fn bare() {}\n",
    );
    assert_eq!(
        doc_of(&fx, "lib.flatten"),
        "Collapse whitespace into a summary line"
    );
    assert_eq!(doc_of(&fx, "lib.bare"), "");
}

#[test]
fn typescript_jsdoc_is_extracted() {
    let fx = extract(
        "ui.ts",
        "/** Return the value as is. */\nexport function passthrough(v: number): number {\n    return v;\n}\n\nexport function bare() {}\n",
    );
    assert_eq!(doc_of(&fx, "ui.passthrough"), "Return the value as is");
    assert_eq!(doc_of(&fx, "ui.bare"), "");
}

#[test]
fn doc_summary_is_single_line_and_capped() {
    let long = "A".repeat(400);
    let src = format!("def wide():\n    \"\"\"{long} tail prose.\"\"\"\n    pass\n");
    let fx = extract("wide.py", &src);
    let doc = doc_of(&fx, "wide.wide");
    assert!(doc.chars().count() <= 160, "{} chars", doc.chars().count());
    assert!(!doc.contains('\n'), "{doc}");
}

#[test]
fn rust_doc_across_attributes_is_extracted() {
    let fx = extract(
        "attr.rs",
        "/// Immutable parser configuration.\n#[derive(Debug, Clone)]\npub struct Config;\n\n/// Fast inline helper.\n#[inline]\npub fn fast() {}\n",
    );
    assert_eq!(doc_of(&fx, "attr.Config"), "Immutable parser configuration");
    assert_eq!(doc_of(&fx, "attr.fast"), "Fast inline helper");
}
