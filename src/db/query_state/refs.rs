use super::*;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedRef {
    pub ref_raw: String,
    pub file_path: String,
    pub symbol_name: String,
    pub line_range: Option<(u64, u64)>,
}

pub(crate) fn clean_ref_path(p: &str) -> String {
    let mut s = p.trim();
    while let Some(rest) = s.strip_prefix("./") {
        s = rest;
    }
    s.to_string()
}

pub(crate) fn normalize_qualname(s: &str) -> String {
    s.trim().replace("::", ".")
}

/// Strip an optional `:line` or `:start-end` suffix (verifying numeric range).
/// Leaves Rust `::` paths untouched.
pub(crate) fn split_line_suffix(r: &str) -> &str {
    split_line_suffix_range(r).0
}

fn split_line_suffix_range(r: &str) -> (&str, Option<(u64, u64)>) {
    let Some((prefix, suffix)) = r.rsplit_once(':') else {
        return (r, None);
    };
    if prefix.ends_with(':') || suffix.is_empty() {
        return (r, None);
    }
    if let Some((a, b)) = suffix.split_once('-') {
        if let (Ok(start), Ok(end)) = (a.parse::<u64>(), b.parse::<u64>()) {
            if start >= 1 && end >= start {
                return (prefix, Some((start, end)));
            }
        }
        return (r, None);
    }
    if let Ok(line) = suffix.parse::<u64>() {
        if line >= 1 {
            return (prefix, Some((line, line)));
        }
    }
    (r, None)
}

pub(crate) fn has_known_file_ext(path: &str) -> bool {
    let Some((_, ext)) = path.rsplit_once('.') else {
        return false;
    };
    matches!(
        ext.to_ascii_lowercase().as_str(),
        "rs" | "py"
            | "ts"
            | "tsx"
            | "js"
            | "jsx"
            | "mjs"
            | "cjs"
            | "md"
            | "txt"
            | "json"
            | "toml"
            | "yaml"
            | "yml"
            | "sql"
            | "sh"
            | "html"
            | "css"
            | "lock"
            | "c"
            | "h"
            | "cpp"
            | "go"
            | "java"
            | "rb"
            | "kt"
            | "swift"
    )
}

pub(crate) fn parse_ref_spec(raw: &str) -> ParsedRef {
    let trimmed = raw.trim();
    if let Some((left, right)) = trimmed.split_once('#') {
        let (l, r) = (left.trim(), right.trim());
        if !l.is_empty() && !r.is_empty() {
            return ParsedRef {
                ref_raw: trimmed.to_string(),
                file_path: clean_ref_path(l),
                symbol_name: normalize_qualname(r),
                line_range: None,
            };
        }
    }
    let (prefix, range) = split_line_suffix_range(trimmed);
    if let Some((start, end)) = range {
        return ParsedRef {
            ref_raw: trimmed.to_string(),
            file_path: clean_ref_path(prefix),
            symbol_name: String::new(),
            line_range: Some((start, end)),
        };
    }
    let clean = clean_ref_path(trimmed);
    if clean.contains("::") || (!clean.contains('/') && !has_known_file_ext(&clean)) {
        ParsedRef {
            ref_raw: trimmed.to_string(),
            file_path: String::new(),
            symbol_name: normalize_qualname(&clean),
            line_range: None,
        }
    } else {
        ParsedRef {
            ref_raw: trimmed.to_string(),
            file_path: clean,
            symbol_name: String::new(),
            line_range: None,
        }
    }
}

pub fn non_zero_hash(h: u64) -> i64 {
    let i = h as i64;
    if i == 0 {
        1
    } else {
        i
    }
}

pub(super) fn validate_contained_file(
    root: &Path,
    canon_root: Option<&Path>,
    rel_path: &str,
) -> Option<(PathBuf, std::fs::Metadata)> {
    let rel = Path::new(rel_path);
    if rel_path.is_empty()
        || rel_path.contains('\\')
        || rel.is_absolute()
        || !rel
            .components()
            .all(|c| matches!(c, std::path::Component::Normal(_)))
    {
        return None;
    }
    let abs = root.join(rel);
    let meta = std::fs::symlink_metadata(&abs).ok()?;
    if meta.file_type().is_symlink() || (!meta.is_file() && !meta.is_dir()) {
        return None;
    }
    let owned_canon;
    let root_canon = match canon_root {
        Some(c) => c,
        None => {
            owned_canon = std::fs::canonicalize(root).ok()?;
            &owned_canon
        }
    };
    let canon_abs = std::fs::canonicalize(&abs).ok()?;
    canon_abs.starts_with(root_canon).then_some((abs, meta))
}

pub(crate) fn hash_file_lines(
    root: &Path,
    canon_root: Option<&Path>,
    rel_path: &str,
    start: u64,
    end: u64,
) -> Option<i64> {
    if start < 1 || end < start {
        return None;
    }
    let (abs, meta) = validate_contained_file(root, canon_root, rel_path)?;
    if !meta.is_file() {
        return None;
    }
    let bytes = crate::walk::read_bounded(&abs).ok()?;
    let text = String::from_utf8_lossy(&bytes).replace("\r\n", "\n");
    let lines: Vec<&str> = text.split('\n').collect();
    let start_idx = (start - 1) as usize;
    if start_idx >= lines.len() {
        return None;
    }
    let end_idx = (end as usize).min(lines.len());
    let joined = lines[start_idx..end_idx].join("\n");
    Some(non_zero_hash(crate::hash::fnv1a64(joined.as_bytes())))
}

#[derive(Clone)]
struct SymMatch {
    file_path: String,
    qualname: String,
    name: String,
    line_start: u64,
    line_end: u64,
}

enum SymbolLookup {
    Unique(SymMatch),
    Missing,
    Ambiguous,
}

fn map_sym_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<SymMatch> {
    Ok(SymMatch {
        file_path: r.get(0)?,
        qualname: r.get(1)?,
        name: r.get(2)?,
        line_start: r.get::<_, i64>(3)? as u64,
        line_end: r.get::<_, i64>(4)? as u64,
    })
}

fn escape_like_pattern(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        if matches!(ch, '\\' | '%' | '_') {
            out.push('\\');
        }
        out.push(ch);
    }
    out
}

fn query_symbol_matches(iconn: &Connection, file_path: &str, symbol_name: &str) -> SymbolLookup {
    let norm = symbol_name.replace("::", ".");
    let mut out = Vec::new();
    if file_path.is_empty() {
        if let Ok(mut stmt) = iconn.prepare_cached(
            "SELECT f.path, s.qualname, s.name, s.line_start, s.line_end
             FROM symbols s JOIN files f ON s.file_id = f.id
             WHERE s.qualname = ?1 OR s.name = ?1",
        ) {
            if let Ok(rows) = stmt.query_map(rusqlite::params![&norm], map_sym_row) {
                out.extend(rows.flatten());
            }
        }
        if out.is_empty() && norm.contains('.') {
            let pat = format!("%.{}", escape_like_pattern(&norm));
            if let Ok(mut stmt) = iconn.prepare_cached(
                "SELECT f.path, s.qualname, s.name, s.line_start, s.line_end
                 FROM symbols s JOIN files f ON s.file_id = f.id
                 WHERE s.qualname LIKE ?1 ESCAPE '\\'",
            ) {
                if let Ok(rows) = stmt.query_map(rusqlite::params![&pat], map_sym_row) {
                    out.extend(rows.flatten());
                }
            }
        }
        return match out.len() {
            0 => SymbolLookup::Missing,
            1 => SymbolLookup::Unique(out.into_iter().next().unwrap()),
            _ => SymbolLookup::Ambiguous,
        };
    }

    if let Ok(mut stmt) = iconn.prepare_cached(
        "SELECT f.path, s.qualname, s.name, s.line_start, s.line_end
         FROM symbols s JOIN files f ON s.file_id = f.id
         WHERE f.path = ?1 AND (s.qualname = ?2 OR s.name = ?2)",
    ) {
        if let Ok(rows) = stmt.query_map(rusqlite::params![file_path, &norm], map_sym_row) {
            out.extend(rows.flatten());
        }
    }
    if out.is_empty() && norm.contains('.') {
        let pat = format!("%.{}", escape_like_pattern(&norm));
        if let Ok(mut stmt) = iconn.prepare_cached(
            "SELECT f.path, s.qualname, s.name, s.line_start, s.line_end
             FROM symbols s JOIN files f ON s.file_id = f.id
             WHERE f.path = ?1 AND s.qualname LIKE ?2 ESCAPE '\\'",
        ) {
            if let Ok(rows) = stmt.query_map(rusqlite::params![file_path, &pat], map_sym_row) {
                out.extend(rows.flatten());
            }
        }
    }
    if out.is_empty() {
        return SymbolLookup::Missing;
    }
    if out.len() == 1 {
        return SymbolLookup::Unique(out.into_iter().next().unwrap());
    }
    let exact_q: Vec<SymMatch> = out.iter().filter(|m| m.qualname == norm).cloned().collect();
    if exact_q.len() == 1 {
        return SymbolLookup::Unique(exact_q.into_iter().next().unwrap());
    }
    let exact_n: Vec<SymMatch> = out.iter().filter(|m| m.name == norm).cloned().collect();
    if exact_n.len() == 1 {
        return SymbolLookup::Unique(exact_n.into_iter().next().unwrap());
    }
    SymbolLookup::Ambiguous
}

pub(crate) fn compute_ref_anchor_hash(
    index_conn: Option<&Connection>,
    root: Option<&Path>,
    canon_root: Option<&Path>,
    parsed: &ParsedRef,
    is_global: bool,
) -> i64 {
    if is_global {
        return 0;
    }
    if !parsed.symbol_name.is_empty() {
        let (Some(iconn), Some(repo)) = (index_conn, root) else {
            return 0;
        };
        return match query_symbol_matches(iconn, &parsed.file_path, &parsed.symbol_name) {
            SymbolLookup::Unique(m) => {
                hash_file_lines(repo, canon_root, &m.file_path, m.line_start, m.line_end)
                    .unwrap_or(0)
            }
            SymbolLookup::Missing | SymbolLookup::Ambiguous => 0,
        };
    }
    if let Some((start, end)) = parsed.line_range {
        return root
            .and_then(|repo| hash_file_lines(repo, canon_root, &parsed.file_path, start, end))
            .unwrap_or(0);
    }
    if let Some(repo) = root {
        if let Some((abs, meta)) = validate_contained_file(repo, canon_root, &parsed.file_path) {
            if meta.is_dir() {
                return 0;
            }
            if meta.is_file() {
                if let Ok(bytes) = crate::walk::read_bounded(&abs) {
                    return non_zero_hash(crate::hash::fnv1a64(&bytes));
                }
            }
        }
    }
    if let Some(iconn) = index_conn {
        if let Ok(h) = iconn.query_row(
            "SELECT content_hash FROM files WHERE path = ?1 LIMIT 1",
            rusqlite::params![&parsed.file_path],
            |r| r.get::<_, i64>(0),
        ) {
            return if h == 0 { 1 } else { h };
        }
    }
    0
}

pub(crate) fn resolve_ref_v6(
    index_conn: Option<&Connection>,
    root: Option<&Path>,
    canon_root: Option<&Path>,
    rec: &MemoryRefRecord,
    is_global: bool,
) -> RefStatus {
    if is_global {
        return RefStatus::Unverified;
    }
    let parsed = parse_ref_spec(&rec.ref_raw);
    if let Some(repo) = root {
        if !parsed.file_path.is_empty()
            && validate_contained_file(repo, canon_root, &parsed.file_path).is_none()
        {
            return RefStatus::Broken;
        }
    }
    if !parsed.symbol_name.is_empty() {
        let Some(iconn) = index_conn else {
            return RefStatus::Unverified;
        };
        match query_symbol_matches(iconn, &parsed.file_path, &parsed.symbol_name) {
            SymbolLookup::Missing => return RefStatus::Broken,
            SymbolLookup::Ambiguous => return RefStatus::Unverified,
            SymbolLookup::Unique(_) => {}
        }
    } else if !parsed.file_path.is_empty() {
        let (mut exists_on_disk, mut is_dir) = (false, false);
        if let Some(repo) = root {
            if let Some((_, meta)) = validate_contained_file(repo, canon_root, &parsed.file_path) {
                exists_on_disk = true;
                is_dir = meta.is_dir();
            }
        }
        if is_dir {
            return RefStatus::Unverified;
        }
        let exists_in_index = index_conn.is_some_and(|iconn| {
            iconn
                .query_row(
                    "SELECT 1 FROM files WHERE path = ?1 LIMIT 1",
                    rusqlite::params![&parsed.file_path],
                    |_| Ok(()),
                )
                .is_ok()
        });
        if !exists_on_disk && !exists_in_index {
            return RefStatus::Broken;
        }
    } else {
        return RefStatus::Broken;
    }

    if rec.anchor_hash == 0 {
        return RefStatus::Unverified;
    }
    let live_hash = compute_ref_anchor_hash(index_conn, root, canon_root, &parsed, false);
    if live_hash == 0 {
        if parsed.line_range.is_some() {
            RefStatus::Modified
        } else {
            RefStatus::Unverified
        }
    } else if live_hash == rec.anchor_hash {
        RefStatus::Valid
    } else {
        RefStatus::Modified
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn symbol_anchor_matches_rust_colon_suffix_and_rejects_missing() {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(
            "CREATE TABLE files (id INTEGER PRIMARY KEY, path TEXT NOT NULL, content_hash INTEGER NOT NULL);
             CREATE TABLE symbols (id INTEGER PRIMARY KEY, file_id INTEGER NOT NULL, file_path TEXT NOT NULL, qualname TEXT NOT NULL, name TEXT NOT NULL, line_start INTEGER NOT NULL, line_end INTEGER NOT NULL);",
        )
        .unwrap();
        conn.execute(
            "INSERT INTO files (id, path, content_hash) VALUES (1, 'src/parser.rs', 42)",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO symbols (id, file_id, file_path, qualname, name, line_start, line_end) VALUES (1, 1, 'src/parser.rs', 'src.parser.Parser.resolve_pending', 'resolve_pending', 3, 3)",
            [],
        )
        .unwrap();

        match query_symbol_matches(&conn, "src/parser.rs", "Parser::resolve_pending") {
            SymbolLookup::Unique(m) => {
                assert_eq!(m.qualname, "src.parser.Parser.resolve_pending");
                assert_eq!(m.line_start, 3);
            }
            _ => panic!("expected Parser::resolve_pending suffix match to resolve uniquely"),
        }

        let missing = MemoryRefRecord {
            ref_raw: "src/parser.rs#Parser::nonexistent".to_string(),
            file_path: "src/parser.rs".to_string(),
            symbol_name: "Parser::nonexistent".to_string(),
            anchor_hash: 0,
        };
        assert_eq!(
            resolve_ref_v6(Some(&conn), None, None, &missing, false),
            RefStatus::Broken
        );
    }
}
