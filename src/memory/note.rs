//! Note normalization and validation: key/body/tags/refs/ttl bounds,
//! secret screening, and the content hash.

use super::secret::contains_suspected_secret;
use super::*;

/// Normalized note input after validation: tags lowercased, whitespace-collapsed;
/// refs whitespace-collapsed (case preserved — qualnames are case-sensitive).
/// `kind` and `scope` are the parsed taxonomy variants; storage renders their
/// spelling through `as_str()` at the bind boundary. `ttl_secs` is the relative
/// lifetime: 0 for durable notes (never expires), the explicit `--ttl` or the
/// 7-day OQ2 default for session notes. The write path stamps the absolute
/// `expires_at = now + ttl_secs` (pure module: no clock).
#[derive(Debug)]
pub struct NormalizedNote {
    pub key: String,
    pub kind: MemKind,
    pub tags: String,
    pub refs: String,
    pub scope: MemScope,
    pub body: String,
    pub ttl_secs: i64,
}

/// Raw `mem write` input before normalization: one bundle both surfaces
/// build (CLI flags and MCP arguments), so a new field is one struct change
/// instead of a longer parameter list. Field semantics match the flags:
/// `tags`/`refs` are optional raw sets, `ttl` is the explicit `--ttl`.
pub struct NoteInput<'a> {
    pub key: &'a str,
    pub kind: &'a str,
    pub tags: Option<&'a str>,
    pub refs: Option<&'a str>,
    pub scope: &'a str,
    pub body: &'a str,
    pub ttl: Option<u64>,
}

/// Validate and normalize a `mem write` input. Scope rules (Phase 2):
/// `durable` never expires and rejects `--ttl`; `session` expires at
/// `now + ttl`, defaulting to the 7-day OQ2 constant without one.
fn normalize_body_and_meta(body: &str, raw_tags: &str, raw_refs: &str) -> Result<(String, String)> {
    validate_body(body)?;
    if contains_suspected_secret(raw_tags) || contains_suspected_secret(raw_refs) {
        return Err(EgError::Usage(SUSPECTED_SECRET_MSG.into()));
    }
    let tags = normalize_tags(raw_tags)?;
    let refs = normalize_refs(raw_refs)?;
    Ok((tags, refs))
}

pub fn normalize_note(input: NoteInput<'_>) -> Result<NormalizedNote> {
    let NoteInput {
        key,
        kind,
        tags,
        refs,
        scope,
        body,
        ttl,
    } = input;
    let key = validate_key(key)?;
    let kind = MemKind::parse(kind).ok_or_else(|| {
        EgError::Usage(format!(
            "mem write: kind must be one of {} (got '{kind}')",
            MEM_KINDS.map(MemKind::as_str).join("|")
        ))
    })?;
    let (tags, refs) = normalize_body_and_meta(body, tags.unwrap_or(""), refs.unwrap_or(""))?;
    let (scope, ttl_secs) = normalize_ttl(scope, ttl)?;
    Ok(NormalizedNote {
        key: key.to_string(),
        kind,
        tags,
        refs,
        scope,
        body: body.to_string(),
        ttl_secs,
    })
}

fn validate_key(key: &str) -> Result<&str> {
    let key = key.trim();
    if key.is_empty() {
        return Err(EgError::Usage("mem write: key must not be empty".into()));
    }
    if key.len() > MAX_KEY_BYTES {
        return Err(EgError::Usage(format!(
            "mem write: key exceeds {MAX_KEY_BYTES} bytes"
        )));
    }
    if key.chars().any(|c| c.is_control()) {
        return Err(EgError::Usage(
            "mem write: key must not contain control characters".into(),
        ));
    }
    if contains_suspected_secret(key) {
        return Err(EgError::Usage(SUSPECTED_SECRET_MSG.into()));
    }
    Ok(key)
}

fn validate_body(body: &str) -> Result<()> {
    let body_len = body.len();
    if body.trim().is_empty() {
        return Err(EgError::Usage("mem write: body must not be empty".into()));
    }
    if body_len > MAX_BODY_BYTES {
        return Err(EgError::Usage(format!(
            "mem write: body exceeds {MAX_BODY_BYTES} bytes (got {body_len})"
        )));
    }
    if contains_suspected_secret(body) {
        return Err(EgError::Usage(SUSPECTED_SECRET_MSG.into()));
    }
    Ok(())
}

fn normalize_token_set(
    raw: &str,
    max: usize,
    max_len: usize,
    label: &str,
    lowercase: bool,
    strip_dot_slash: bool,
) -> Result<String> {
    let mut tokens: Vec<String> = Vec::new();
    for mut tok in raw.split_whitespace() {
        if strip_dot_slash {
            while let Some(rest) = tok.strip_prefix("./") {
                tok = rest;
            }
            if tok.is_empty() {
                continue;
            }
        }
        if tokens.len() >= max {
            return Err(EgError::Usage(format!(
                "mem write: more than {max} {label}"
            )));
        }
        if tok.len() > max_len {
            return Err(EgError::Usage(format!(
                "mem write: {label} token exceeds {max_len} bytes: '{tok}'"
            )));
        }
        tokens.push(if lowercase {
            tok.to_ascii_lowercase()
        } else {
            tok.to_string()
        });
    }
    tokens.sort();
    if strip_dot_slash {
        tokens.dedup();
    }
    Ok(tokens.join(" "))
}

/// Canonical set form: tags are lowercased and sorted so the stored bytes —
/// and therefore the content hash — are order-insensitive.
fn normalize_tags(raw: &str) -> Result<String> {
    normalize_token_set(raw, MAX_TAGS, MAX_TAG_BYTES, "tags", true, false)
}

/// Refs use the same canonical set rule (a set of qualnames/paths).
fn normalize_refs(raw: &str) -> Result<String> {
    normalize_token_set(raw, MAX_REFS, MAX_REF_BYTES, "refs", false, true)
}

/// Validate the raw scope flag and resolve the relative lifetime together:
/// `durable` never expires and rejects `--ttl`; `session` expires at
/// `now + ttl`, defaulting to the 7-day OQ2 constant without one. Returns the
/// parsed variant so the note carries the enum, not the string.
fn normalize_ttl(scope: &str, ttl: Option<u64>) -> Result<(MemScope, i64)> {
    let scope = MemScope::parse(scope).ok_or_else(|| {
        EgError::Usage(format!(
            "mem write: scope must be '{}' or '{}' (got '{scope}')",
            MemScope::Durable.as_str(),
            MemScope::Session.as_str()
        ))
    })?;
    let ttl_secs = match scope {
        MemScope::Durable => {
            if ttl.is_some() {
                return Err(EgError::Usage(
                    "mem write: --ttl is only valid with --scope session".to_string(),
                ));
            }
            0
        }
        MemScope::Session => match ttl {
            None => DEFAULT_SESSION_TTL_SECS,
            Some(t) if t == 0 || t > MAX_SESSION_TTL_SECS => {
                return Err(EgError::Usage(format!(
                    "mem write: --ttl must be in 1..={MAX_SESSION_TTL_SECS} seconds"
                )));
            }
            Some(t) => t as i64,
        },
    };
    Ok((scope, ttl_secs))
}

/// Accept both the Markdown array form and the JSONL whitespace-string form.
fn string_list(value: Option<&serde_json::Value>) -> Vec<String> {
    match value {
        Some(serde_json::Value::Array(items)) => items
            .iter()
            .filter_map(|v| v.as_str())
            .map(str::to_string)
            .collect(),
        Some(serde_json::Value::String(s)) => s.split_whitespace().map(str::to_string).collect(),
        _ => Vec::new(),
    }
}

/// A validated imported note, with the expiry already resolved to an absolute
/// unix deadline (never a relative TTL, so replay cannot drift the clock).
#[derive(Debug)]
pub struct NormalizedImport {
    pub key: String,
    pub kind: MemKind,
    pub tags: String,
    pub refs: String,
    pub scope: MemScope,
    pub body: String,
    pub expires_at: i64,
    /// Authorship date preserved from the export when present.
    pub created_at: Option<i64>,
    /// The deadline is already past: the caller skips this note and counts it.
    pub expired: bool,
}

/// Parse, validate, and normalize one exported JSONL object into a [`NormalizedImport`].
pub fn parse_import_json(
    value: &serde_json::Value,
    line_no: usize,
    now: i64,
) -> Result<NormalizedImport> {
    if let Some(fmt_val) = value.get("format") {
        let format = fmt_val.as_str().ok_or_else(|| {
            EgError::Usage("mem import: 'format' must be a string (expected engram-note/1)".into())
        })?;
        if format != "engram-note/1" {
            return Err(EgError::Usage(format!(
                "mem import: unsupported note format '{format}' (expected engram-note/1)"
            )));
        }
    }
    let body = value
        .get("body")
        .and_then(|v| v.as_str())
        .ok_or_else(|| EgError::Usage(format!("mem import: line {line_no}: missing 'body'")))?
        .to_string();
    let key_raw = value
        .get("key")
        .and_then(|v| v.as_str())
        .unwrap_or_default();
    let kind_raw = value.get("kind").and_then(|v| v.as_str()).unwrap_or("");
    let kind = MemKind::parse(kind_raw).ok_or_else(|| {
        EgError::Usage(format!(
            "mem import: kind must be one of {} (got '{kind_raw}')",
            MEM_KINDS.map(MemKind::as_str).join("|")
        ))
    })?;
    let scope_raw = value
        .get("scope")
        .and_then(|v| v.as_str())
        .unwrap_or("durable");
    let scope = MemScope::parse(scope_raw).ok_or_else(|| {
        EgError::Usage(format!(
            "mem import: scope must be 'durable' or 'session' (got '{scope_raw}')"
        ))
    })?;
    let raw_expires = value
        .get("expires_at")
        .and_then(|v| v.as_i64())
        .unwrap_or(0);
    let created_at = value
        .get("created_at")
        .and_then(|v| v.as_i64())
        .filter(|ts| *ts > 0);
    let key = validate_key(key_raw)?.to_string();
    let raw_tags = string_list(value.get("tags")).join(" ");
    let raw_refs = string_list(value.get("refs")).join(" ");
    let (tags, refs) = normalize_body_and_meta(&body, &raw_tags, &raw_refs)?;
    let expires_at = resolve_import_expiry(scope, raw_expires, now)?;
    Ok(NormalizedImport {
        key,
        kind,
        tags,
        refs,
        scope,
        body,
        expires_at,
        created_at,
        expired: expires_at != 0 && expires_at <= now,
    })
}

/// Resolve the absolute import deadline. `durable` never expires; `session`
/// keeps the exported deadline, defaulting to the 7-day OQ2 constant when the
/// export carries 0, and clamping to the 10-year ceiling.
fn resolve_import_expiry(scope: MemScope, expires_at: i64, now: i64) -> Result<i64> {
    match scope {
        MemScope::Durable => Ok(0),
        MemScope::Session => {
            if expires_at < 0 {
                return Err(EgError::Usage(
                    "mem import: session expires_at must not be negative".into(),
                ));
            }
            if expires_at == 0 {
                Ok(now + DEFAULT_SESSION_TTL_SECS)
            } else {
                Ok(expires_at.min(now + MAX_SESSION_TTL_SECS as i64))
            }
        }
    }
}

/// Content hash over the normalized (kind, body, tags, refs, scope) tuple with
/// a unit separator so field boundaries cannot collide. Dedup works on the
/// normalized form: two writes differing only in tag order or whitespace are
/// the same content.
pub fn mem_content_hash(kind: &str, body: &str, tags: &str, refs: &str, scope: &str) -> u64 {
    crate::hash::fnv1a64(
        format!("{kind}\u{1f}{body}\u{1f}{tags}\u{1f}{refs}\u{1f}{scope}").as_bytes(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalize_refs_strips_dot_slash_and_deduplicates() {
        assert_eq!(
            normalize_refs("./src/main.rs src/main.rs ././docs/a.md ./").unwrap(),
            "docs/a.md src/main.rs"
        );
        assert_eq!(normalize_refs("./").unwrap(), "");
    }
}

// ---------------------------------------------------------------------------
// Resolver fusion (D4-A): bounded signals, min-max normalization, fixed
// weights, deterministic tie-breaks.
// ---------------------------------------------------------------------------
