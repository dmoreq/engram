//! Memory writes: note validation, normalization, revision outcome lines,
//! and local/global store resolution.

use super::*;

/// Persist one note (validation, normalization, and the write outcome line).
fn validate_write_preconditions(
    key: &str,
    scope: &str,
    supersedes: Option<&str>,
    global: bool,
    confirm: bool,
    surface: Surface,
) -> Result<crate::memory::MemScope> {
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
    if let Some(target) = supersedes {
        if target.trim() == key.trim() {
            return Err(EgError::Usage(
                "mem write: --supersedes must name a different key (same-key updates go through the revision chain)"
                    .to_string(),
            ));
        }
    }
    crate::memory::MemScope::parse(scope).ok_or_else(|| {
        EgError::Usage(format!(
            "mem write: scope must be 'durable' or 'session' (got '{scope}')"
        ))
    })
}

#[allow(clippy::too_many_arguments)]
pub(super) fn run_mem_write(
    key: &str,
    body: &str,
    kind: &str,
    tags: &[String],
    refs: &[String],
    scope: &str,
    ttl: Option<u64>,
    supersedes: Option<&str>,
    global: bool,
    touch: bool,
    confirm: bool,
    root_arg: Option<&Path>,
    surface: Surface,
) -> Result<ArmOut> {
    let parsed_scope =
        validate_write_preconditions(key, scope, supersedes, global, confirm, surface)?;
    let (root, index_conn) = if !global {
        stale_ref_root_and_conn(root_arg, surface)
    } else {
        (None, None)
    };
    let tags_joined = (!tags.is_empty()).then(|| tags.join(" "));
    let refs_joined = (!refs.is_empty()).then(|| refs.join(" "));
    let hygiene_out = crate::memory::hygiene::validate_and_normalize_refs(
        refs_joined.as_deref(),
        root.as_deref(),
        index_conn.as_deref(),
        parsed_scope,
        global,
        confirm,
    )?;
    let note = crate::memory::normalize_note(crate::memory::NoteInput {
        key,
        kind,
        tags: tags_joined.as_deref(),
        refs: hygiene_out.refs.as_deref(),
        scope,
        body,
        ttl,
    })?;
    let mut conn = open_mem_conn(root_arg, global, crate::db::StoreMode::Store)?;
    let outcome = write_note(&mut conn, &note, surface, supersedes, touch)?;
    crate::journal::record_result(crate::journal::OutcomeCounts::uniform(1), false, 0);
    let line = outcome_line(&outcome, &note.key);
    let mut stdout = format!("{}\n{line}\n", crate::memory::MEMORY_CAVEAT);
    if hygiene_out.changed {
        stdout.push_str(&format!("normalized refs: {}\n", note.refs));
    }
    let mut stderr = String::new();
    for w in hygiene_out.warnings {
        stderr.push_str(&w);
        stderr.push('\n');
    }
    if !global && !note.refs.is_empty() {
        for r in note.refs.split_whitespace() {
            let resolved =
                crate::db::resolve_ref_detail(index_conn.as_deref(), root.as_deref(), r, i64::MAX);
            if !resolved.status.is_verified() {
                stderr.push_str(&format!(
                    "eg: warning: unverified ref '{r}' (not found on disk or in index)\n"
                ));
            }
        }
    }
    Ok(ArmOut::plain(stdout, stderr))
}

fn write_note(
    conn: &mut rusqlite::Connection,
    note: &crate::memory::NormalizedNote,
    surface: Surface,
    supersedes: Option<&str>,
    touch: bool,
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
            scope: note.scope.as_str(),
            session: &session,
            body: &note.body,
            source: surface.as_str(),
            expires_at: if note.ttl_secs == 0 {
                0
            } else {
                now + note.ttl_secs
            },
            created_at: None,
            supersedes,
            touch,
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
        crate::db::MemWriteOutcome::Touched { rev } => {
            format!("ok: '{key}' touched at rev {rev} (timestamp refreshed)")
        }
    }
}

/// The query-shaped fields of `MemQuery`, bundled once and passed to the
/// single-store and merged-store listings (the Data Clump those functions used
/// to receive as loose parameters; `include_superseded` rides in `filter`).
pub(super) struct MemQueryArgs<'a> {
    pub(super) terms: &'a [String],
    pub(super) all: bool,
    pub(super) limit: usize,
    pub(super) filter: crate::db::MemFilter,
    pub(super) index_conn: Option<&'a rusqlite::Connection>,
    pub(super) root: Option<&'a Path>,
    pub(super) reference: Option<&'a str>,
    pub(super) explain: bool,
    pub(super) max_bytes: Option<usize>,
}

pub(super) struct MemoryStores {
    pub local: Option<rusqlite::Connection>,
    pub global: Option<rusqlite::Connection>,
}

/// Open the memory stores both `mem query` and `mem get` read: the local store
/// (only when root discovery and the open succeed) and the global one.
pub(super) fn resolve_memory_stores(root_arg: Option<&Path>) -> Result<MemoryStores> {
    let local = match crate::walk::discover_root(root_arg) {
        Ok(root) => match open_mem_conn(Some(&root), false, crate::db::StoreMode::Query) {
            Ok(conn) => Some(conn),
            Err(EgError::NoMemory(_)) => None,
            Err(e) => return Err(e),
        },
        Err(e) if root_arg.is_some() => return Err(e),
        Err(_) => None,
    };
    let global = match open_mem_conn(None, true, crate::db::StoreMode::Query) {
        Ok(conn) => Some(conn),
        Err(EgError::NoMemory(_)) => None,
        Err(e) => return Err(e),
    };
    Ok(MemoryStores { local, global })
}

/// The shared "no memory store anywhere" error: name the local root when
/// discovery worked, the generic write hint otherwise.
pub(super) fn no_memory_store_error(root_arg: Option<&Path>) -> EgError {
    if let Ok(root) = crate::walk::discover_root(root_arg) {
        crate::db::no_memory_error(&root)
    } else {
        EgError::NoMemory("no memory store found — write with eg mem write".to_string())
    }
}
