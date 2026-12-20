//! Build-time pure-SQLite carry-forward of unchanged `symbol_embeddings` rows.

use std::collections::{BTreeMap, HashMap};
use std::path::Path;

use crate::db::{CarriedEmbedding, SymbolEmbeddingRow};
use crate::extract::{NewSymbol, SymbolKind};
use crate::query::reuse::judge::registry::language_name;
use crate::query::reuse::judge::{is_embeddable_span, read_safe_lines, slice_lines};
use crate::query::reuse::language_family_for;

pub(super) fn load_carried(old: Option<&rusqlite::Connection>) -> Vec<CarriedEmbedding> {
    old.and_then(|c| crate::db::load_carried_embeddings(c).ok())
        .unwrap_or_default()
}

pub(super) fn carry_forward_embeddings(
    root: &Path,
    symbols: &[NewSymbol],
    file_paths: &[String],
    unchanged_files: &[bool],
    sym_ids: &[i64],
    carried: &[CarriedEmbedding],
) -> Vec<SymbolEmbeddingRow> {
    if carried.is_empty() {
        return Vec::new();
    }
    let mut carried_map: HashMap<(&str, &str), Vec<&CarriedEmbedding>> = HashMap::new();
    for c in carried {
        carried_map
            .entry((c.file_path.as_str(), c.qualname.as_str()))
            .or_default()
            .push(c);
    }
    let mut canon_root: Option<std::path::PathBuf> = None;
    let by_file = group_eligible_symbols(symbols, sym_ids);
    let mut out = Vec::new();
    for (file_idx, file_syms) in by_file {
        let path = &file_paths[file_idx];
        if unchanged_files.get(file_idx).copied().unwrap_or(false) {
            carry_unchanged_file_embeddings(path, &file_syms, &carried_map, &mut out);
            continue;
        }
        let canon = match canon_root.as_ref() {
            Some(c) => c,
            None => {
                let Ok(c) = std::fs::canonicalize(root) else {
                    return out;
                };
                canon_root.insert(c)
            }
        };
        carry_file_embeddings((root, canon), path, &file_syms, &carried_map, &mut out);
    }
    out
}

fn carry_unchanged_file_embeddings(
    path: &str,
    file_syms: &[(&NewSymbol, i64)],
    carried_map: &HashMap<(&str, &str), Vec<&CarriedEmbedding>>,
    out: &mut Vec<SymbolEmbeddingRow>,
) {
    let mut used: HashMap<(&str, &str), usize> = HashMap::new();
    for &(sym, sym_id) in file_syms {
        let Some(lang_name) = language_name(language_family_for(path, sym.ast_flags)) else {
            continue;
        };
        let key = (path, sym.qualname.as_str());
        let Some(candidates) = carried_map.get(&key) else {
            continue;
        };
        let idx = used.entry(key).or_insert(0);
        // Only carry unambiguously ordered entries for duplicate-qualname symbols
        // (`@property` getter/setter, overloads); skip if candidate count differs.
        let Some(c) = candidates.get(*idx).copied() else {
            continue;
        };
        *idx += 1;
        if c.lang != lang_name {
            continue;
        }
        out.push(SymbolEmbeddingRow {
            symbol_id: sym_id,
            lang: c.lang.clone(),
            model_stamp: c.model_stamp.clone(),
            body_hash: c.body_hash,
            dim: c.dim,
            vec: c.vec.clone(),
            search_vec: c.search_vec.clone(),
        });
    }
}

fn group_eligible_symbols<'a>(
    symbols: &'a [NewSymbol],
    sym_ids: &[i64],
) -> BTreeMap<usize, Vec<(&'a NewSymbol, i64)>> {
    let mut by_file: BTreeMap<usize, Vec<(&'a NewSymbol, i64)>> = BTreeMap::new();
    for (sym, &sym_id) in symbols.iter().zip(sym_ids.iter()) {
        if sym.is_test
            || !matches!(sym.kind, SymbolKind::Function | SymbolKind::Method)
            || !is_embeddable_span(sym.line_start as i64, sym.line_end as i64)
        {
            continue;
        }
        by_file.entry(sym.file_idx).or_default().push((sym, sym_id));
    }
    by_file
}

/// `roots` is `(root, canonical root)`.
fn carry_file_embeddings(
    roots: (&Path, &Path),
    path: &str,
    file_syms: &[(&NewSymbol, i64)],
    carried_map: &HashMap<(&str, &str), Vec<&CarriedEmbedding>>,
    out: &mut Vec<SymbolEmbeddingRow>,
) {
    let (root, canon_root) = roots;
    let needs_read = file_syms
        .iter()
        .any(|(sym, _)| carried_map.contains_key(&(path, sym.qualname.as_str())));
    if !needs_read {
        return;
    }
    let Some(lines) = read_safe_lines(root, canon_root, path) else {
        return;
    };
    for &(sym, sym_id) in file_syms {
        let Some(lang_name) = language_name(language_family_for(path, sym.ast_flags)) else {
            continue;
        };
        let Some(candidates) = carried_map.get(&(path, sym.qualname.as_str())) else {
            continue;
        };
        let Some(body) = slice_lines(&lines, sym.line_start, sym.line_end) else {
            continue;
        };
        let body_hash = crate::hash::fnv1a64(body.as_bytes()) as i64;
        if let Some(c) = candidates
            .iter()
            .copied()
            .find(|c| c.lang == lang_name && c.body_hash == body_hash)
        {
            out.push(SymbolEmbeddingRow {
                symbol_id: sym_id,
                lang: c.lang.clone(),
                model_stamp: c.model_stamp.clone(),
                body_hash,
                dim: c.dim,
                vec: c.vec.clone(),
                search_vec: c.search_vec.clone(),
            });
        }
    }
}
