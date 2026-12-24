//! Write-time ref hygiene for `mem write`: blocks unsafe tokens,
//! symlink-escaping refs, and transient/internal/external refs without `--confirm`.

use std::path::{Component, Path};

use rusqlite::Connection;

use crate::error::{EgError, Result};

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

fn relativize_contained(p: &Path, root: &Path) -> Option<String> {
    if let Ok(rel) = p.strip_prefix(root) {
        return (!rel.as_os_str().is_empty()).then(|| rel.to_string_lossy().into_owned());
    }
    let root_canon = std::fs::canonicalize(root).ok()?;
    let p_canon = std::fs::canonicalize(p).ok()?;
    let rel = p_canon.strip_prefix(&root_canon).ok()?;
    (!rel.as_os_str().is_empty()).then(|| rel.to_string_lossy().into_owned())
}

fn split_ref_suffix(tok: &str) -> (&str, &str) {
    if let Some((left, right)) = tok.split_once('#') {
        if !left.is_empty() && !right.is_empty() {
            return (left, &tok[left.len()..]);
        }
    }
    let clean = crate::db::split_line_suffix(tok);
    (clean, &tok[clean.len()..])
}

/// Validate `--refs` for `mem write`. Refs are stored space-separated; commas are
/// accepted because agents write `a.rs,b.rs`, which would be stored as one missing path.
pub fn validate_and_normalize_refs(
    refs: Option<&str>,
    root: Option<&Path>,
    index_conn: Option<&Connection>,
    global: bool,
    confirm: bool,
) -> Result<Option<String>> {
    let Some(raw) = refs else {
        return Ok(None);
    };
    let tokens: Vec<&str> = raw
        .split(|c: char| c.is_whitespace() || c == ',')
        .filter(|t| !t.is_empty())
        .collect();
    if tokens.is_empty() {
        return Ok(Some(String::new()));
    }
    let mut out = Vec::with_capacity(tokens.len());
    for tok in tokens {
        if is_unsafe_ref_token(tok) {
            return Err(reject_hygiene(
                "invalid_ref_token",
                format!("unsafe ref token '{tok}'"),
            ));
        }
        let (clean, suffix) = split_ref_suffix(tok);
        if global || is_symbol_ref(clean, index_conn) {
            if global && !confirm && Path::new(clean).is_absolute() {
                return Err(reject_hygiene(
                    "external_path",
                    format!("global ref '{tok}' uses an absolute path (use --confirm)"),
                ));
            }
            out.push(tok.to_string());
            continue;
        }
        let mut p = Path::new(clean);
        let mut owned_rel = String::new();
        if p.is_absolute() {
            if let Some(rel) = root.and_then(|r| relativize_contained(p, r)) {
                owned_rel = rel;
                p = Path::new(&owned_rel);
            } else if !confirm {
                return Err(reject_hygiene(
                    "external_path",
                    format!("ref '{tok}' is an absolute path (use --confirm)"),
                ));
            }
        }
        if !p.is_absolute() && root.is_some_and(|r| has_symlink_along(r, p)) {
            return Err(reject_hygiene(
                "symlink_escape",
                format!("ref '{clean}' traverses a symlink"),
            ));
        }
        if !confirm {
            if let Some(Component::Normal(first)) =
                p.components().find(|c| !matches!(c, Component::CurDir))
            {
                if first == ".tmp" {
                    return Err(reject_hygiene(
                        "tmp_path",
                        format!("ref '{clean}' points to '.tmp/' (use --confirm)"),
                    ));
                }
                if first == ".engram" {
                    return Err(reject_hygiene(
                        "internal_store_path",
                        format!("ref '{clean}' points to '.engram/' (use --confirm)"),
                    ));
                }
            }
        }
        if owned_rel.is_empty() {
            out.push(tok.to_string());
        } else {
            out.push(format!("{owned_rel}{suffix}"));
        }
    }
    Ok(Some(out.join(" ")))
}

#[cfg(test)]
mod tests;
