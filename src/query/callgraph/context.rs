//! One-call symbol context: definition row plus direct caller and callee pages.

use std::io::Read;

use super::frame::{direct_callees, direct_callers};
use super::*;

/// Display options for `eg context`: `--body` includes the symbol's source
/// body from disk bounded by `--max-lines` (clamped `1..=200`).
#[derive(Debug, Clone, Copy)]
pub struct ContextOpts {
    pub body: bool,
    pub max_lines: usize,
}

impl Default for ContextOpts {
    fn default() -> Self {
        Self {
            body: false,
            max_lines: DEFAULT_BODY_MAX_LINES,
        }
    }
}

#[derive(Clone)]
struct DefRow {
    path: String,
    line: i64,
    line_end: i64,
    kind: String,
    qualname: String,
    signature: String,
    return_type: String,
}

fn load_definition(conn: &Connection, id: i64) -> Result<DefRow> {
    let def_sql = "SELECT s.file_path, s.line_start, s.line_end, s.kind, s.qualname, s.signature, s.return_type
                   FROM symbols s WHERE s.id = ?1";
    conn.query_row(def_sql, [id], |r| {
        Ok(DefRow {
            path: r.get(0)?,
            line: r.get(1)?,
            line_end: r.get(2)?,
            kind: r.get(3)?,
            qualname: r.get(4)?,
            signature: r.get(5)?,
            return_type: r.get(6)?,
        })
    })
    .map_err(Into::into)
}

/// One-call symbol context (Amendment 17): definition line with signature,
/// direct callers, and direct callees — replaces composing callers/callees/
/// symbols for "what does this symbol do and who uses it" questions.
pub fn context(
    ctx: &QueryCtx<'_>,
    name: &str,
    limit: usize,
    opts: ContextOpts,
) -> Result<LineQuery> {
    let QueryCtx { conn, .. } = *ctx;
    let limit = clamp_limit(limit)?.min(50);
    let (ids, _) = resolve_targets(ctx, name, None)?;
    let id = ids[0];

    let def = load_definition(conn, id)?;
    let (callers, callers_total) = direct_callers(conn, &[id], limit)?;
    let (callees, callees_total) = direct_callees(conn, &[id], limit)?;

    let mut files = BTreeSet::new();
    files.insert(def.path.clone());
    files.extend(callers.iter().map(|p| p.file.clone()));
    files.extend(callees.iter().map(|p| p.file.clone()));

    let (header, stale) = staleness_header(ctx, &files);
    let total = callers_total + callees_total;
    let shown = callers.len() + callees.len();
    let ambiguous = callers
        .iter()
        .chain(callees.iter())
        .filter(|p| !p.tag.is_empty())
        .count();
    crate::journal::record_result(
        crate::journal::OutcomeCounts::of(shown, total),
        stale,
        ambiguous,
    );

    let out = format_context_lines(
        ctx,
        id,
        &def,
        ContextRender {
            header,
            limit,
            opts,
            callers: Section {
                items: &callers,
                total: callers_total,
            },
            callees: Section {
                items: &callees,
                total: callees_total,
            },
        },
    )?;
    let mut lq = LineQuery::new(out, String::new(), shown);
    lq.truncated = shown < total;
    Ok(lq)
}

struct Section<'a> {
    items: &'a [Pointer],
    total: usize,
}

struct ContextRender<'a> {
    header: Option<String>,
    limit: usize,
    opts: ContextOpts,
    callers: Section<'a>,
    callees: Section<'a>,
}

fn format_def_line(def: &DefRow) -> String {
    let mut sig = if def.signature.is_empty() {
        String::new()
    } else {
        format!(" {}", sanitize(&def.signature))
    };
    if !def.return_type.is_empty() && !def.signature.contains(&def.return_type) {
        sig.push_str(&format!(" -> {}", sanitize(&def.return_type)));
    }
    let lines = (def.line_end - def.line + 1).max(1);
    format!(
        "{}:{}-{} {} {} [{lines}L]{sig}",
        sanitize(&def.path),
        def.line,
        def.line_end,
        sanitize(&def.kind),
        sanitize(&def.qualname),
    )
}

fn append_memory_guards(root: &std::path::Path, def: &DefRow, out: &mut Vec<String>) {
    // Rust qualnames use '.', not '::' — the dot-rsplit works for every
    // language's dotted qualname; the old '::' split returned the whole name
    // for Rust and missed the method for memory-note guards.
    let last_segment = def
        .qualname
        .rsplit_once('.')
        .map(|(_, s)| s.to_string())
        .unwrap_or_else(|| def.qualname.clone());
    let guards = crate::memory::find_guarding_notes_filtered(
        root,
        &[&def.path],
        &[&def.qualname, last_segment.as_str()],
        &["decision", "gotcha"],
        2,
    );
    let memory_lines = crate::memory::cap_ambient_memory_lines(
        guards
            .iter()
            .map(|g| {
                format!(
                    "memory: [{}] {}: {}",
                    sanitize(&g.kind),
                    sanitize(&g.key),
                    sanitize(&g.summary)
                )
            })
            .collect(),
        crate::memory::AMBIENT_MEMORY_CAP_BYTES,
    );
    out.extend(memory_lines);
}

fn append_section(label: &str, section: Section<'_>, out: &mut Vec<String>) {
    out.push(format!(
        "{label} (showing {} of {}):",
        section.items.len(),
        section.total
    ));
    out.extend(section.items.iter().map(|p| p.render()));
}

fn format_context_lines(
    ctx: &QueryCtx<'_>,
    id: i64,
    def: &DefRow,
    render: ContextRender<'_>,
) -> Result<Vec<String>> {
    let mut out = vec![CONTEXT_CAVEAT.to_string()];
    if let Some(header) = render.header {
        out.push(header);
    }
    out.push(format_def_line(def));
    append_memory_guards(ctx.root, def, &mut out);

    if matches!(
        SymbolKind::parse(&def.kind),
        Some(SymbolKind::Class | SymbolKind::Trait | SymbolKind::Interface)
    ) {
        append_type_details(ctx.conn, id, &def.qualname, render.limit, &mut out)?;
    }

    if render.opts.body {
        out.extend(read_symbol_body(ctx.root, def, render.opts.max_lines));
    }

    append_section("callers", render.callers, &mut out);
    append_section("callees", render.callees, &mut out);
    Ok(out)
}

fn append_type_details(
    conn: &Connection,
    id: i64,
    qualname: &str,
    limit: usize,
    out: &mut Vec<String>,
) -> Result<()> {
    let lim = limit as i64;
    let mut bases_stmt = conn.prepare(&format!(
        "SELECT COALESCE(ds.qualname, e.dst_name)
         FROM edges e LEFT JOIN symbols ds ON ds.id = e.dst_id
         WHERE e.src_id = ?1 AND e.kind = '{}'
         ORDER BY 1 LIMIT ?2",
        EdgeKind::Inherits.as_str()
    ))?;
    let bases: Vec<String> = bases_stmt
        .query_map(rusqlite::params![id, lim], |r| r.get::<_, String>(0))?
        .collect::<std::result::Result<Vec<_>, _>>()?
        .into_iter()
        .map(|b| sanitize(&b))
        .collect();
    if !bases.is_empty() {
        out.push(format!("bases: {}", bases.join(", ")));
    }

    let mut impl_stmt = conn.prepare(&format!(
        "SELECT s.qualname
         FROM edges e JOIN symbols s ON s.id = e.src_id
         WHERE e.dst_id = ?1 AND e.kind = '{}'
         ORDER BY s.file_path, s.line_start, s.qualname LIMIT ?2",
        EdgeKind::Inherits.as_str()
    ))?;
    let impls: Vec<String> = impl_stmt
        .query_map(rusqlite::params![id, lim], |r| r.get::<_, String>(0))?
        .collect::<std::result::Result<Vec<_>, _>>()?
        .into_iter()
        .map(|s| sanitize(&s))
        .collect();
    if !impls.is_empty() {
        out.push(format!("implementors: {}", impls.join(", ")));
    }

    let mut fields_stmt = conn.prepare(
        "SELECT field, target_qualname FROM class_fields
         WHERE class_qualname = ?1
         ORDER BY field, target_qualname LIMIT ?2",
    )?;
    let fields: Vec<String> = fields_stmt
        .query_map(rusqlite::params![qualname, lim], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
        })?
        .collect::<std::result::Result<Vec<_>, _>>()?
        .into_iter()
        .map(|(f, t)| {
            if t.is_empty() {
                sanitize(&f)
            } else {
                format!("{}: {}", sanitize(&f), sanitize(&t))
            }
        })
        .collect();
    if !fields.is_empty() {
        out.push(format!("fields: {}", fields.join(", ")));
    }
    Ok(())
}

/// Open and read `rel` under `root`, rejecting `..` traversal, symlink escapes,
/// non-files, and files exceeding `crate::walk::MAX_FILE_SIZE` (1 MiB).
fn read_contained_file(root: &Path, rel: &str) -> std::result::Result<Vec<u8>, &'static str> {
    let canon_root = root.canonicalize().map_err(|_| "body: (unavailable)")?;
    let canon_target = root
        .join(rel)
        .canonicalize()
        .map_err(|_| "body: (missing)")?;
    if !canon_target.starts_with(&canon_root) {
        return Err("body: (rejected: path outside repository root)");
    }
    let file = std::fs::File::open(&canon_target).map_err(|_| "body: (missing)")?;
    let meta = file.metadata().map_err(|_| "body: (unavailable)")?;
    if !meta.is_file() {
        return Err("body: (unavailable)");
    }
    if meta.len() > crate::walk::MAX_FILE_SIZE {
        return Err("body: (skipped: file exceeds 1 MiB)");
    }
    let mut bytes = Vec::with_capacity(meta.len() as usize);
    file.take(crate::walk::MAX_FILE_SIZE + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| "body: (unavailable)")?;
    if bytes.len() as u64 > crate::walk::MAX_FILE_SIZE {
        return Err("body: (skipped: file exceeds 1 MiB)");
    }
    Ok(bytes)
}

/// Slice `[line_start..=line_end]` (1-based) from `bytes`, clamping
/// `max_lines` to `1..=MAX_BODY_LINES` and appending `... truncated (+M lines)`.
fn slice_symbol_body(bytes: &[u8], def: &DefRow, max_lines: usize) -> Vec<String> {
    let max_lines = max_lines.clamp(1, MAX_BODY_LINES);
    let text = String::from_utf8_lossy(bytes);
    let lines: Vec<&str> = text.lines().collect();
    if lines.is_empty() || def.line < 1 {
        return vec!["body: (empty)".to_string()];
    }
    let start_idx = usize::try_from(def.line - 1).unwrap_or(0);
    if start_idx >= lines.len() {
        return vec!["body: (unavailable: file shortened)".to_string()];
    }
    let end_idx = usize::try_from(def.line_end.max(def.line) - 1)
        .unwrap_or(start_idx)
        .min(lines.len() - 1);
    let slice = &lines[start_idx..=end_idx];
    let shown = slice.len().min(max_lines);
    let mut out = Vec::with_capacity(shown + 2);
    out.push("body:".to_string());
    out.extend(slice[..shown].iter().map(|l| (*l).to_string()));
    if slice.len() > shown {
        out.push(format!("... truncated (+{} lines)", slice.len() - shown));
    }
    out
}

/// Read the indexed symbol's source slice `[line_start..=line_end]` from disk.
fn read_symbol_body(root: &Path, def: &DefRow, max_lines: usize) -> Vec<String> {
    match read_contained_file(root, &def.path) {
        Ok(bytes) => slice_symbol_body(&bytes, def, max_lines),
        Err(msg) => vec![msg.to_string()],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn context_surfaces_type_details_and_return_type() {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(
            "CREATE TABLE files (id INTEGER PRIMARY KEY, path TEXT NOT NULL, size INTEGER DEFAULT 0, mtime INTEGER DEFAULT 0, content_hash INTEGER DEFAULT 0);
             CREATE TABLE symbols (id INTEGER PRIMARY KEY, kind TEXT, name TEXT, qualname TEXT, file_id INTEGER, file_path TEXT, line_start INTEGER, line_end INTEGER, signature TEXT DEFAULT '', return_type TEXT DEFAULT '');
             CREATE TABLE edges (id INTEGER PRIMARY KEY, src_id INTEGER, dst_id INTEGER, dst_name TEXT, kind TEXT, confidence TEXT, site_line INTEGER);
             CREATE TABLE class_fields (file_id INTEGER, class_qualname TEXT, field TEXT, target_qualname TEXT);
             INSERT INTO files (id, path) VALUES (1, 'a.py');
             INSERT INTO symbols VALUES (1, 'class', 'Base', 'a.Base', 1, 'a.py', 1, 3, 'class Base:', '');
             INSERT INTO symbols VALUES (2, 'class', 'Child', 'a.Child', 1, 'a.py', 5, 10, 'class Child(Base):', '');
             INSERT INTO symbols VALUES (3, 'class', 'Leaf', 'a.Leaf', 1, 'a.py', 12, 15, 'class Leaf(Child):', '');
             INSERT INTO symbols VALUES (4, 'function', 'make', 'a.make', 1, 'a.py', 17, 19, 'def make()', 'a.Child');
             INSERT INTO edges VALUES (1, 2, 1, 'Base', 'inherits', 'resolved', 5);
             INSERT INTO edges VALUES (2, 3, 2, 'Child', 'inherits', 'resolved', 12);
             INSERT INTO class_fields VALUES (1, 'a.Child', 'count', 'int');",
        )
        .unwrap();
        let ctx = QueryCtx {
            conn: &conn,
            root: std::path::Path::new("."),
        };
        let out = context(&ctx, "a.Child", 10, ContextOpts::default())
            .unwrap()
            .lines
            .join("\n");
        assert!(out.contains("a.py:5-10 class a.Child [6L]"), "{out}");
        assert!(out.contains("bases: a.Base"), "{out}");
        assert!(out.contains("implementors: a.Leaf"), "{out}");
        assert!(out.contains("fields: count: int"), "{out}");

        let fn_out = context(&ctx, "a.make", 10, ContextOpts::default())
            .unwrap()
            .lines
            .join("\n");
        assert!(
            fn_out.contains("a.py:17-19 function a.make [3L] def make() -> a.Child"),
            "{fn_out}"
        );
    }

    #[test]
    fn read_contained_file_rejects_dotdot_traversal() {
        assert_eq!(
            read_contained_file(Path::new("src"), "../Cargo.toml"),
            Err("body: (rejected: path outside repository root)")
        );
    }
}
