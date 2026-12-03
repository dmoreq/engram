//! JSONL import: stream parsing and transactional batch write. The parser is
//! pure text handling; the store is opened only after every note validates, so
//! a rejected import writes nothing.

use std::io::Read;

use super::*;

type ParsedNote = (crate::memory::NoteFrontmatter, String);

/// Import one file (or stdin) into the memory store. `force` is required to
/// overwrite a key whose local content differs; identical content is a no-op.
pub(super) fn run_mem_import(
    path: &str,
    force: bool,
    global: bool,
    root_arg: Option<&Path>,
) -> Result<ArmOut> {
    let text = read_input(path)?;
    let parsed = parse_jsonl(&text)?;
    if parsed.len() > crate::memory::MAX_IMPORT_NOTES {
        return Err(EgError::Usage(format!(
            "mem import: {} notes exceeds the {}-note cap",
            parsed.len(),
            crate::memory::MAX_IMPORT_NOTES
        )));
    }
    reject_duplicate_keys(&parsed)?;

    let now = crate::db::unix_now();
    let mut normalized = Vec::with_capacity(parsed.len());
    let mut expired = 0usize;
    for (fm, body) in &parsed {
        let note = crate::memory::normalize_import_note(fm, body, now)?;
        if note.expired {
            expired += 1;
            continue;
        }
        normalized.push(note);
    }
    if normalized.is_empty() && expired == 0 {
        return Err(EgError::NoResults(
            "mem import: no importable notes".to_string(),
        ));
    }
    if normalized
        .iter()
        .any(|note| note.key.starts_with("reuse-allow/"))
    {
        return Err(EgError::Usage(
            "mem import: reuse-allow notes require an explicit mem write with confirm".to_string(),
        ));
    }

    // Open/create the store only after every note passed validation.
    let mut conn = open_mem_conn(root_arg, global, crate::db::StoreMode::Store)?;
    let session = crate::journal::session_tag();
    let inputs: Vec<crate::db::MemNoteInput<'_>> = normalized
        .iter()
        .map(|note| crate::db::MemNoteInput {
            key: &note.key,
            kind: note.kind.as_str(),
            tags: &note.tags,
            refs: &note.refs,
            scope: note.scope.as_str(),
            session: &session,
            body: &note.body,
            source: "import",
            expires_at: note.expires_at,
            created_at: note.created_at,
            supersedes: None,
            touch: false,
        })
        .collect();
    let mut stats = crate::db::memory_write_batch(&mut conn, &inputs, now, force)?;
    stats.expired += expired;

    if stats.imported == 0 && stats.conflicts > 0 {
        return Err(EgError::Usage(format!(
            "mem import: {} conflict(s) skipped; re-run with --force to overwrite",
            stats.conflicts
        )));
    }
    crate::journal::record_result(
        crate::journal::OutcomeCounts::uniform(stats.imported),
        false,
        0,
    );
    let mut stderr = String::new();
    if stats.conflicts > 0 {
        stderr.push_str(&format!(
            "eg: import: {} conflict(s) skipped; re-run with --force to overwrite\n",
            stats.conflicts
        ));
    }
    Ok(ArmOut::plain(
        format!(
            "{}\nok: imported {}, skipped {}, conflicts {}, expired {}\n",
            crate::memory::MEMORY_CAVEAT,
            stats.imported,
            stats.skipped,
            stats.conflicts,
            stats.expired
        ),
        stderr,
    ))
}

fn read_input(path: &str) -> Result<String> {
    if path == "-" {
        let mut buf = String::new();
        std::io::stdin()
            .take(crate::memory::MAX_IMPORT_FILE_BYTES as u64 + 1)
            .read_to_string(&mut buf)
            .map_err(|e| EgError::Internal(format!("io error: {e}")))?;
        if buf.len() > crate::memory::MAX_IMPORT_FILE_BYTES {
            return Err(EgError::Usage(format!(
                "mem import: stdin exceeds {} bytes",
                crate::memory::MAX_IMPORT_FILE_BYTES
            )));
        }
        return Ok(buf);
    }
    let resolved = std::path::Path::new(path);
    let meta = std::fs::symlink_metadata(resolved).map_err(|e| match e.kind() {
        std::io::ErrorKind::NotFound => {
            EgError::NoResults(format!("mem import: '{path}' not found"))
        }
        _ => EgError::Internal(format!("io error: {e}")),
    })?;
    if meta.file_type().is_symlink() {
        return Err(EgError::Usage(format!(
            "mem import: '{path}' is a symlink; import a regular file"
        )));
    }
    if meta.is_dir() {
        return Err(EgError::Usage(format!(
            "mem import: '{path}' is a directory; import one file or '-'"
        )));
    }
    if !meta.is_file() {
        return Err(EgError::Usage(format!(
            "mem import: '{path}' is not a regular file"
        )));
    }
    if meta.len() > crate::memory::MAX_IMPORT_FILE_BYTES as u64 {
        return Err(EgError::Usage(format!(
            "mem import: '{path}' exceeds {} bytes",
            crate::memory::MAX_IMPORT_FILE_BYTES
        )));
    }
    std::fs::read_to_string(resolved).map_err(|e| EgError::Internal(format!("io error: {e}")))
}

/// JSONL parser: one exported note object per line. The shipped export omits
/// `format`, so it is injected before the shared front-matter parser runs.
fn parse_jsonl(text: &str) -> Result<Vec<ParsedNote>> {
    let mut out = Vec::new();
    for (index, raw) in text.lines().enumerate() {
        let raw = raw.trim();
        if raw.is_empty() {
            continue;
        }
        let value: serde_json::Value = serde_json::from_str(raw).map_err(|e| {
            EgError::Usage(format!("mem import: line {}: invalid JSON: {e}", index + 1))
        })?;
        let body = value
            .get("body")
            .and_then(|v| v.as_str())
            .ok_or_else(|| {
                EgError::Usage(format!("mem import: line {}: missing 'body'", index + 1))
            })?
            .to_string();
        let mut obj = value;
        if obj.get("format").is_none() {
            if let Some(map) = obj.as_object_mut() {
                map.insert(
                    "format".to_string(),
                    serde_json::Value::String(crate::memory::IMPORT_FORMAT.to_string()),
                );
            }
        }
        let frontmatter = crate::memory::NoteFrontmatter::from_json(&obj)?;
        out.push((frontmatter, body));
    }
    if out.is_empty() {
        return Err(EgError::Usage("mem import: no notes found".to_string()));
    }
    Ok(out)
}

/// A key may appear at most once per import; a second appearance is ambiguous
/// (two revisions in one batch) and is rejected before any write.
fn reject_duplicate_keys(parsed: &[ParsedNote]) -> Result<()> {
    let mut seen = std::collections::HashSet::new();
    for (frontmatter, _) in parsed {
        let key = frontmatter.key.trim();
        if !seen.insert(key.to_string()) {
            return Err(EgError::Usage(format!(
                "mem import: duplicate key '{key}' in one import"
            )));
        }
    }
    Ok(())
}
