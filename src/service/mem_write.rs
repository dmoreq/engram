//! Memory writes: note validation, normalization, citation-lock ref hashing,
//! revision outcome lines, and local/global store resolution.

use super::*;

fn validate_write_preconditions(
    key: &str,
    global: bool,
    confirm: bool,
    surface: Surface,
) -> Result<()> {
    if key.trim_start().starts_with("reuse-allow/") && global {
        return Err(EgError::Usage(
            "mem write: reuse-allow notes must be local, not --global".to_string(),
        ));
    }
    if key.trim_start().starts_with("reuse-allow/") && surface == Surface::Mcp && !confirm {
        return Err(EgError::Usage(
            "mem write: MCP allowlist writes require confirm=true".to_string(),
        ));
    }
    Ok(())
}

pub(super) fn build_ref_records(
    refs: &str,
    index_conn: Option<&rusqlite::Connection>,
    root: Option<&Path>,
    canon_root: Option<&Path>,
    is_global: bool,
) -> Vec<crate::db::MemoryRefRecord> {
    refs.split_whitespace()
        .map(|r| {
            let parsed = crate::db::parse_ref_spec(r);
            let anchor_hash = crate::db::compute_ref_anchor_hash(
                index_conn, root, canon_root, &parsed, is_global,
            );
            crate::db::MemoryRefRecord {
                ref_raw: parsed.ref_raw,
                file_path: parsed.file_path,
                symbol_name: parsed.symbol_name,
                anchor_hash,
            }
        })
        .collect()
}

pub(super) fn run_mem_write(
    action: &MemAction,
    root_arg: Option<&Path>,
    surface: Surface,
    judge: &mut Option<crate::query::reuse::judge::JudgeSession>,
) -> Result<ArmOut> {
    let MemAction::Write {
        key,
        body,
        kind,
        tags,
        refs,
        global,
        confirm,
    } = action
    else {
        unreachable!("run_mem_write called with non-Write action");
    };
    let (global, confirm) = (*global, *confirm);
    validate_write_preconditions(key, global, confirm, surface)?;
    let (root, index_conn) = if !global {
        stale_ref_root_and_conn(root_arg, surface)
    } else {
        (None, None)
    };
    let tags_joined = (!tags.is_empty()).then(|| tags.join(" "));
    let refs_joined = (!refs.is_empty()).then(|| refs.join(" "));
    let clean_refs = crate::memory::hygiene::validate_and_normalize_refs(
        refs_joined.as_deref(),
        root.as_deref(),
        index_conn.as_deref(),
        global,
        confirm,
    )?;
    let note = crate::memory::normalize_note(crate::memory::NoteInput {
        key,
        kind,
        tags: tags_joined.as_deref(),
        refs: clean_refs.as_deref(),
        body,
    })?;
    let canon_root = root.as_deref().and_then(|r| std::fs::canonicalize(r).ok());
    let ref_records = build_ref_records(
        &note.refs,
        index_conn.as_deref(),
        root.as_deref(),
        canon_root.as_deref(),
        global,
    );
    let mut conn = open_mem_conn(root_arg, global, crate::db::StoreMode::Store)?;
    let outcome = write_note(&mut conn, &note, &ref_records, surface)?;
    crate::db::evict_mcp_mem_cache();
    super::mem_embed::embed_missing_memories(&conn, judge);
    crate::journal::set_mem_keys(vec![note.key.clone()], "write");
    crate::journal::record_result(crate::journal::OutcomeCounts::uniform(1), false, 0);
    let line = outcome_line(&outcome, &note.key);
    let mut stdout = format!("{}\n{line}\n", crate::memory::MEMORY_CAVEAT);
    append_write_hints(&conn, &note, &ref_records, global, &mut stdout)?;
    let mut stderr = String::new();
    if !global && !ref_records.is_empty() {
        for rec in &ref_records {
            let status = crate::db::resolve_ref_v6(
                index_conn.as_deref(),
                root.as_deref(),
                canon_root.as_deref(),
                rec,
                false,
            );
            if !status.is_verified() {
                stderr.push_str(&format!(
                    "eg: warning: unverified ref '{}' (not found on disk or in index)\n",
                    rec.ref_raw
                ));
            }
        }
    }
    Ok(ArmOut::plain(stdout, stderr))
}

fn append_write_hints(
    conn: &rusqlite::Connection,
    note: &crate::memory::NormalizedNote,
    ref_records: &[crate::db::MemoryRefRecord],
    global: bool,
    stdout: &mut String,
) -> Result<()> {
    let transient: Vec<&str> = note
        .refs
        .split_whitespace()
        .filter(|r| !global && r.starts_with(".tmp/"))
        .collect();
    if !transient.is_empty() {
        stdout.push_str(&format!(
            "warning: '.tmp/' refs may be deleted ({}) — also anchor a durable repo path or symbol if one applies\n",
            transient.join(", ")
        ));
    }
    if !global && !ref_records.is_empty() {
        let mut seen_files = std::collections::HashSet::new();
        for rec in ref_records {
            if rec.file_path.is_empty() || !seen_files.insert(rec.file_path.as_str()) {
                continue;
            }
            let (count, keys) =
                crate::db::overlapping_ref_keys(conn, &note.key, &rec.file_path, 3)?;
            if count > 0 {
                stdout.push_str(&format!(
                    "hint: {count} other note(s) anchor '{}' ({}) — reuse an existing key to update in place if same topic\n",
                    rec.file_path,
                    keys.join(", ")
                ));
            }
        }
    }
    if note.kind == crate::memory::MemKind::Directive {
        if !crate::memory::directive::directive_has_avoid(&note.body) {
            stdout.push_str(&format!(
                "hint: directive has no 'AVOID:' line — include 'DO: ...' and 'AVOID: ...' lines via mem write {} to prevent ambiguous interpretation\n",
                note.key
            ));
        }
        let first_tag = note.tags.split_whitespace().find(|tag| {
            *tag == "always"
                || crate::memory::directive::DOMAIN_FACETS
                    .iter()
                    .any(|(facet, _)| facet == tag)
        });
        if let Some(tag) = first_tag {
            let keys = crate::db::overlapping_directive_keys(conn, &note.key, tag, 3)?;
            if !keys.is_empty() {
                stdout.push_str(&format!(
                    "hint: existing directive(s) share tag '{tag}' ({}) — update an existing key in place if refining the same preference\n",
                    keys.join(", ")
                ));
            }
        }
    }
    Ok(())
}

fn write_note(
    conn: &mut rusqlite::Connection,
    note: &crate::memory::NormalizedNote,
    ref_records: &[crate::db::MemoryRefRecord],
    surface: Surface,
) -> Result<crate::db::MemWriteOutcome> {
    let session = crate::journal::session_tag();
    let now = crate::db::unix_now();
    crate::db::memory_write(
        conn,
        &crate::db::MemNoteInput {
            key: &note.key,
            kind: note.kind.as_str(),
            tags: &note.tags,
            refs: &note.refs,
            ref_records,
            session: &session,
            body: &note.body,
            source: surface.as_str(),
            created_at: None,
            updated_at: None,
            initial_rev: None,
        },
        now,
    )
}

fn outcome_line(outcome: &crate::db::MemWriteOutcome, key: &str) -> String {
    match outcome {
        crate::db::MemWriteOutcome::Written {
            rev,
            superseded_rev,
        } => match superseded_rev {
            Some(old) => format!("ok: '{key}' rev {rev} written (supersedes rev {old})"),
            None => format!("ok: '{key}' rev {rev} written"),
        },
        crate::db::MemWriteOutcome::Duplicate { rev } => {
            format!("ok: '{key}' unchanged at rev {rev} (identical content)")
        }
    }
}

pub(super) struct MemQueryArgs<'a> {
    pub(super) terms: &'a [String],
    pub(super) all: bool,
    pub(super) limit: usize,
    pub(super) filter: crate::db::MemFilter,
    pub(super) index_conn: Option<&'a rusqlite::Connection>,
    pub(super) root: Option<&'a Path>,
    pub(super) canon_root: Option<&'a Path>,
    pub(super) reference: Option<&'a str>,
    pub(super) max_bytes: Option<usize>,
    pub(super) compact: bool,
    pub(super) stale: bool,
    pub(super) q_vec: Option<(&'a [f32], &'a str)>,
}

pub(super) struct MemoryStores {
    pub local: Option<MemConn>,
    pub global: Option<MemConn>,
}

pub(super) fn resolve_memory_stores(
    root_arg: Option<&Path>,
    surface: Surface,
) -> Result<MemoryStores> {
    let local = match crate::walk::discover_root(root_arg) {
        Ok(root) => match open_mem_conn_for_surface(Some(&root), false, surface) {
            Ok(conn) => Some(conn),
            Err(EgError::NoMemory(_)) => None,
            Err(e) => return Err(e),
        },
        Err(e) if root_arg.is_some() => return Err(e),
        Err(_) => None,
    };
    let global = match open_mem_conn_for_surface(None, true, surface) {
        Ok(conn) => Some(conn),
        Err(EgError::NoMemory(_)) => None,
        Err(e) => return Err(e),
    };
    Ok(MemoryStores { local, global })
}

pub(super) fn no_memory_store_error(root_arg: Option<&Path>) -> EgError {
    if let Ok(root) = crate::walk::discover_root(root_arg) {
        crate::db::no_memory_error(&root)
    } else {
        EgError::NoMemory("no memory store found — write with eg mem write".to_string())
    }
}
