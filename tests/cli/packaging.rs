//! Packaging guards: the crate include list ships the fixture submodules and
//! docs (CUJ 2), and the doc faces state the real CLI/MCP contracts (I-17).

use std::fs;
use std::path::Path;

/// Mirror of the absolute-path leak patterns the hygiene gate enforces
/// (tests/scripts/hygiene_check.sh, `LEAK_PATTERNS`): the macOS home prefix,
/// the Linux home prefix with a user segment, and the workspace root. The
/// literals are split at compile time because this guard lives in a scanned
/// `.rs` file itself. Secret patterns are out of scope here; the baseline is
/// redacted to `<repo-root>` before it is ever tracked.
fn contains_leak_path(text: &str) -> bool {
    const USERS: &str = concat!("/Us", "ers/");
    const WORKSPACE: &str = concat!("/Work", "space/");
    const HOME: &str = concat!("/ho", "me/");
    if text.contains(USERS) || text.contains(WORKSPACE) {
        return true;
    }
    let mut rest = text;
    while let Some(idx) = rest.find(HOME) {
        let after = &rest[idx + HOME.len()..];
        let seg = after.split('/').next().unwrap_or("");
        if !seg.is_empty()
            && seg
                .chars()
                .all(|c| c.is_alphanumeric() || c == '.' || c == '_' || c == '-')
        {
            return true;
        }
        rest = after;
    }
    false
}

/// CUJ 2: the include list must cover the fixture submodules (`main.rs` declares
/// `mod common; mod misc; ...`) and the Diataxis docs (`documented_eg_commands_parse`
/// reads `docs/{guides,reference,architecture,benchmarks}`), and must refuse the
/// internal review baseline. In a source checkout the relocated baseline is tracked,
/// so its redaction is asserted; inside a packaged crate the directory is absent by
/// construction (the include list refuses `/bench/baselines/**`) and this walk stays a no-op.
#[test]
fn cargo_toml_include_covers_fixtures_submodules_and_docs() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let toml = fs::read_to_string(root.join("Cargo.toml")).unwrap();
    assert!(
        toml.contains("\"/tests/fixtures/*.rs\"") || toml.contains("\"/tests/fixtures/**\""),
        "include must cover the fixture submodules, not only main.rs"
    );
    assert!(
        toml.contains("\"/docs/guides/*.md\"") && toml.contains("\"/docs/reference/*.md\""),
        "include must ship Diataxis guide and reference docs"
    );
    assert!(
        toml.contains("\"/tests/synthetic_judge.rs\""),
        "include must ship tests/synthetic_judge.rs for packaged cargo test"
    );
    assert!(
        !toml.contains("/bench/baselines"),
        "the internal review baseline must not ship in the crate package"
    );
    if let Ok(entries) = fs::read_dir(root.join("bench/baselines")) {
        for entry in entries {
            let path = entry.unwrap().path();
            if path.extension().and_then(|e| e.to_str()) != Some("md") {
                continue;
            }
            let text = fs::read_to_string(&path).unwrap();
            assert!(
                !contains_leak_path(&text),
                "workstation path leak in the tracked baseline: {}",
                path.display()
            );
        }
    }
}

/// The health automation prompt must use the real `mem write` contract
/// (`<KEY>` is a positional argument; no `--key` flag exists), and the
/// default/compact MCP tool counts in docs/cli-reference.md must equal `TOOL_SPECS`.
#[test]
fn cli_reference_matches_mcp_contracts() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let cli_ref = fs::read_to_string(root.join("docs/reference/cli-reference.md")).unwrap();
    let default_count = engram::service::TOOL_SPECS.len();
    let compact_count = engram::service::TOOL_SPECS
        .iter()
        .filter(|t| t.compact)
        .count();
    assert!(
        cli_ref.contains(&format!("Exposes the {default_count} core tools")),
        "cli-reference default MCP tool count drifted from TOOL_SPECS ({default_count})"
    );
    assert!(
        cli_ref.contains(&format!("Exposes the {compact_count} essential tools")),
        "cli-reference --compact MCP tool count drifted from TOOL_SPECS ({compact_count})"
    );
    let installer_path = root.join("scripts/install.sh");
    if !root.join(".git").exists() && !installer_path.exists() {
        return;
    }
    let installer = fs::read_to_string(installer_path).unwrap();
    assert!(
        installer.contains(&format!(r#"("default", ["mcp"], {default_count})"#)),
        "installer default MCP tool count drifted from TOOL_SPECS ({default_count})"
    );
    assert!(
        installer.contains(&format!(
            r#"("compact", ["mcp", "--compact"], {compact_count})"#
        )),
        "installer --compact MCP tool count drifted from TOOL_SPECS ({compact_count})"
    );
}
