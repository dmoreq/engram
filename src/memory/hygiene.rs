//! Write-time ref hygiene for `mem write`: blocks unsafe tokens,
//! symlink-escaping refs, and transient/internal/external refs on `durable` notes.

use std::path::{Component, Path};

use rusqlite::Connection;

use crate::error::{EgError, Result};
use crate::memory::MemScope;

fn reject_hygiene(reason: &'static str, detail: String) -> EgError {
    EgError::Hygiene { reason, detail }
}

fn is_unsafe_ref_token(tok: &str) -> bool {
    tok.contains('\0')
        || tok.contains('\\')
        || tok.starts_with('-')
        || tok.starts_with(":(")
        || Path::new(tok)
            .components()
            .any(|c| matches!(c, Component::ParentDir))
}

fn is_symbol_ref(clean: &str, index_conn: Option<&Connection>) -> bool {
    clean.contains("::")
        || (!clean.contains('/')
            && !Path::new(clean).is_absolute()
            && index_conn.is_some_and(|iconn| crate::db::lookup_symbol_ref(iconn, clean).is_some()))
}

fn has_symlink_along(base: &Path, rel: &Path) -> bool {
    let mut cur = base.to_path_buf();
    for comp in rel.components() {
        cur.push(comp);
        match std::fs::symlink_metadata(&cur) {
            Ok(meta) if meta.file_type().is_symlink() => return true,
            Ok(_) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => break,
            Err(_) => return true,
        }
    }
    false
}

/// Validate `--refs` for `mem write`.
pub fn validate_and_normalize_refs(
    refs: Option<&str>,
    root: Option<&Path>,
    index_conn: Option<&Connection>,
    scope: MemScope,
    global: bool,
    confirm: bool,
) -> Result<Option<String>> {
    let Some(raw) = refs else {
        return Ok(None);
    };
    let tokens: Vec<&str> = raw.split_whitespace().collect();
    if tokens.is_empty() {
        return Ok(Some(String::new()));
    }
    for tok in &tokens {
        if is_unsafe_ref_token(tok) {
            return Err(reject_hygiene(
                "invalid_ref_token",
                format!("unsafe ref token '{tok}'"),
            ));
        }
        let clean = crate::db::split_line_suffix(tok);
        if global || is_symbol_ref(clean, index_conn) {
            if global && scope == MemScope::Durable && !confirm && Path::new(clean).is_absolute() {
                return Err(reject_hygiene(
                    "external_path",
                    format!(
                        "global durable ref '{tok}' uses an absolute path (use --scope session or --confirm)"
                    ),
                ));
            }
            continue;
        }
        let p = Path::new(clean);
        if !p.is_absolute() && root.is_some_and(|r| has_symlink_along(r, p)) {
            return Err(reject_hygiene(
                "symlink_escape",
                format!("ref '{clean}' traverses a symlink"),
            ));
        }
        if scope == MemScope::Durable && !confirm {
            if p.is_absolute() {
                return Err(reject_hygiene(
                    "external_path",
                    format!(
                        "durable ref '{tok}' is an absolute path (use --scope session or --confirm)"
                    ),
                ));
            }
            if let Some(Component::Normal(first)) =
                p.components().find(|c| !matches!(c, Component::CurDir))
            {
                if first == ".tmp" {
                    return Err(reject_hygiene(
                        "tmp_path",
                        format!("durable ref '{clean}' points to '.tmp/' (use --scope session or --confirm)"),
                    ));
                }
                if first == ".engram" {
                    return Err(reject_hygiene(
                        "internal_store_path",
                        format!("durable ref '{clean}' points to '.engram/' (use --scope session or --confirm)"),
                    ));
                }
            }
        }
    }
    Ok(Some(tokens.join(" ")))
}

#[cfg(test)]
mod tests;
