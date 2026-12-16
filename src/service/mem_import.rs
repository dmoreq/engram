//! JSONL import: stream parsing and transactional batch write.

use std::io::Read;

use super::*;

pub(super) fn run_mem_import(
    path: &str,
    force: bool,
    global: bool,
    root_arg: Option<&Path>,
) -> Result<ArmOut> {
    let text = read_input(path)?;
    let now = crate::db::unix_now();
    let mut parsed = dedup_by_key(parse_jsonl(&text)?);
    if parsed.len() > crate::memory::MAX_IMPORT_NOTES {
        return Err(EgError::Usage(format!(
            "mem import: {} notes exceeds the {}-note cap",
            parsed.len(),
            crate::memory::MAX_IMPORT_NOTES
        )));
    }
    if parsed.is_empty() {
        return Err(EgError::NoResults(
            "mem import: no importable notes".to_string(),
        ));
    }
    if parsed
        .iter()
        .any(|note| note.key.starts_with("reuse-allow/"))
    {
        return Err(EgError::Usage(
            "mem import: reuse-allow notes require an explicit mem write with confirm".to_string(),
        ));
    }

    let (root, index_conn) = if !global {
        stale_ref_root_and_conn(root_arg, Surface::Cli)
    } else {
        (None, None)
    };
    let canon_root = root.as_deref().and_then(|r| std::fs::canonicalize(r).ok());
    for note in &mut parsed {
        if !note.refs.is_empty() {
            let checked = crate::memory::hygiene::validate_and_normalize_refs(
                Some(&note.refs),
                root.as_deref(),
                index_conn.as_deref(),
                global,
                false,
            )?;
            note.refs = crate::memory::normalize_note(crate::memory::NoteInput {
                key: &note.key,
                kind: note.kind.as_str(),
                tags: Some(&note.tags),
                refs: checked.as_deref(),
                body: &note.body,
            })?
            .refs;
        }
    }
    let ref_vecs: Vec<Vec<crate::db::MemoryRefRecord>> = parsed
        .iter()
        .map(|note| {
            build_ref_records(
                &note.refs,
                index_conn.as_deref(),
                root.as_deref(),
                canon_root.as_deref(),
                global,
            )
        })
        .collect();

    let mut conn = open_mem_conn(root_arg, global, crate::db::StoreMode::Store)?;
    let session = crate::journal::session_tag();
    let inputs: Vec<crate::db::MemNoteInput<'_>> = parsed
        .iter()
        .zip(ref_vecs.iter())
        .map(|(note, recs)| crate::db::MemNoteInput {
            key: &note.key,
            kind: note.kind.as_str(),
            tags: &note.tags,
            refs: &note.refs,
            ref_records: recs,
            session: &session,
            body: &note.body,
            source: "import",
            created_at: note.created_at,
            updated_at: note.updated_at,
            initial_rev: Some(note.rev.max(1)),
        })
        .collect();
    let stats = crate::db::memory_write_batch(&mut conn, &inputs, now, force)?;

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
            "{}\nok: imported {}, skipped {}, conflicts {}\n",
            crate::memory::MEMORY_CAVEAT,
            stats.imported,
            stats.skipped,
            stats.conflicts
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

fn parse_jsonl(text: &str) -> Result<Vec<(usize, crate::memory::NormalizedImport)>> {
    let mut out = Vec::new();
    let mut saw_json = false;
    for (index, raw) in text.lines().enumerate() {
        let raw = raw.trim();
        if raw.is_empty() {
            continue;
        }
        let value: serde_json::Value = serde_json::from_str(raw).map_err(|e| {
            EgError::Usage(format!("mem import: line {}: invalid JSON: {e}", index + 1))
        })?;
        saw_json = true;
        if value.get("superseded_by").is_some_and(|v| !v.is_null()) {
            continue;
        }
        out.push((index, crate::memory::parse_import_json(&value, index + 1)?));
    }
    if !saw_json {
        return Err(EgError::Usage("mem import: no notes found".to_string()));
    }
    Ok(out)
}

fn dedup_by_key(
    parsed: Vec<(usize, crate::memory::NormalizedImport)>,
) -> Vec<crate::memory::NormalizedImport> {
    let mut slots: std::collections::HashMap<String, usize> = std::collections::HashMap::new();
    let mut out: Vec<(usize, crate::memory::NormalizedImport)> = Vec::new();
    for (line_idx, note) in parsed {
        if let Some(&slot) = slots.get(&note.key) {
            let new_rank = (note.rev, note.updated_at.unwrap_or(0), line_idx);
            let old_rank = (
                out[slot].1.rev,
                out[slot].1.updated_at.unwrap_or(0),
                out[slot].0,
            );
            if new_rank > old_rank {
                out[slot] = (line_idx, note);
            }
        } else {
            slots.insert(note.key.clone(), out.len());
            out.push((line_idx, note));
        }
    }
    out.into_iter().map(|(_, n)| n).collect()
}
