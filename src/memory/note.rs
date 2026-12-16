//! Note normalization and validation: key/body/tags/refs bounds,
//! secret screening, and the content hash.

use super::secret::contains_suspected_secret;
use super::*;

/// Normalized note input after validation: tags lowercased, whitespace-collapsed;
/// refs whitespace-collapsed (case preserved — qualnames are case-sensitive).
#[derive(Debug)]
pub struct NormalizedNote {
    pub key: String,
    pub kind: MemKind,
    pub tags: String,
    pub refs: String,
    pub body: String,
}

/// Raw `mem write` input before normalization.
pub struct NoteInput<'a> {
    pub key: &'a str,
    pub kind: &'a str,
    pub tags: Option<&'a str>,
    pub refs: Option<&'a str>,
    pub body: &'a str,
}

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
        body,
    } = input;
    let key = validate_key(key)?;
    let kind =
        parse_kind_filter("mem write", Some(kind))?.expect("Some(kind) yields Some(MemKind)");
    let (tags, refs) = normalize_body_and_meta(body, tags.unwrap_or(""), refs.unwrap_or(""))?;
    Ok(NormalizedNote {
        key: key.to_string(),
        kind,
        tags,
        refs,
        body: body.to_string(),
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

/// A validated imported note.
#[derive(Debug)]
pub struct NormalizedImport {
    pub key: String,
    pub kind: MemKind,
    pub tags: String,
    pub refs: String,
    pub body: String,
    pub created_at: Option<i64>,
    pub updated_at: Option<i64>,
    pub rev: i64,
}

/// Parse, validate, and normalize one exported JSONL object into a [`NormalizedImport`].
pub fn parse_import_json(value: &serde_json::Value, line_no: usize) -> Result<NormalizedImport> {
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
    let kind_mapped = if kind_raw == "task" { "fact" } else { kind_raw };
    let kind = MemKind::parse(kind_mapped).ok_or_else(|| {
        EgError::Usage(format!(
            "mem import: kind must be one of {} (got '{kind_raw}')",
            MEM_KINDS.map(MemKind::as_str).join("|")
        ))
    })?;
    let rev = value.get("rev").and_then(|v| v.as_i64()).unwrap_or(1);
    let created_at = value
        .get("created_at")
        .and_then(|v| v.as_i64())
        .filter(|ts| *ts > 0);
    let updated_at = value
        .get("updated_at")
        .and_then(|v| v.as_i64())
        .filter(|ts| *ts > 0)
        .or(created_at);
    let key = validate_key(key_raw)?.to_string();
    let raw_tags = string_list(value.get("tags")).join(" ");
    let raw_refs = string_list(value.get("refs")).join(" ");
    let (tags, refs) = normalize_body_and_meta(&body, &raw_tags, &raw_refs)?;
    Ok(NormalizedImport {
        key,
        kind,
        tags,
        refs,
        body,
        created_at,
        updated_at,
        rev,
    })
}

/// Content hash over the normalized `(kind, body, tags, refs)` tuple with a
/// unit separator so field boundaries cannot collide.
pub fn mem_content_hash(kind: &str, body: &str, tags: &str, refs: &str) -> u64 {
    crate::hash::fnv1a64(format!("{kind}\u{1f}{body}\u{1f}{tags}\u{1f}{refs}").as_bytes())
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
