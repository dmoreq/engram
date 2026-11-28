//! Interface diffing, stable file/symbol IDs, and bounded propagation queries
//! over the previous index.
//!
//! The incremental contract: a file whose bytes changed is re-extracted, and
//! its *resolved public interface* decides whether anything else must be
//! re-extracted. A body-only edit resolves to an identical interface, so no
//! caller is touched; an interface edit (signature-free by construction:
//! symbols, inheritance, field types, exports, star re-exports) propagates to
//! the structural dependents and one hop of inbound callers.
//!
//! Stable IDs are what make that safe. `files.id` and `symbols.id` are
//! preserved for unchanged logical entities, so carried `edges.dst_id` values
//! stay valid without re-extracting their source files.

use std::collections::{HashMap, HashSet};

use rusqlite::{params_from_iter, Connection};

use crate::error::Result;
use crate::extract::{Confidence, EdgeKind, NewSymbol, Resolution, SymbolKind};

/// Previous-index interfaces keyed by repo-relative path, as the per-table
/// loaders build them.
type OldInterfaces = HashMap<String, ResolvedInterface>;

/// One previous duplicate group: `(file_path, qualname, kind) -> [(id, line)]`
/// in ascending line order, as the stable-id matcher aligns them.
type PreviousGroups = HashMap<(String, String, String), Vec<(i64, i64)>>;

/// Propagation rounds a single build may take before falling back to a full
/// rebuild: a deeper chain means the incremental plan is not converging.
pub const MAX_PROPAGATION_ROUNDS: usize = 8;

/// Per-file resolved public contract, as sorted multisets. Equality is a plain
/// vector comparison, so construction order can never leak into the decision.
///
/// Deliberately excludes `signature`, `is_test`, `line_start`, and `line_end`:
/// those change on edits that cannot affect any other file's resolution.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ResolvedInterface {
    /// (qualname, kind, return_type)
    pub symbols: Vec<(String, String, String)>,
    /// (src_qualname, dst_qualname) over resolved EXTRACTED inherits edges.
    pub inherits: Vec<(String, String)>,
    /// (class_qualname, field, target_qualname)
    pub class_fields: Vec<(String, String, String)>,
    /// (module_qualname, exported_name, target_qualname)
    pub module_exports: Vec<(String, String, String)>,
    /// (module_qualname, star_module)
    pub module_stars: Vec<(String, String)>,
}

/// Stable IDs to reuse when writing: `files` maps a delta path to its previous
/// `files.id`, `symbols` is 1:1 with `Resolution.symbols` (`None` = allocate).
#[derive(Debug, Default)]
pub struct PreservedIdMap {
    pub files: HashMap<String, i64>,
    pub symbols: Vec<Option<i64>>,
}

impl ResolvedInterface {
    /// Sort every multiset in place so equality is a plain vector comparison.
    fn sort(&mut self) {
        self.symbols.sort();
        self.inherits.sort();
        self.class_fields.sort();
        self.module_exports.sort();
        self.module_stars.sort();
    }
}

/// Interfaces of every delta file from the fresh resolution, in one pass.
/// `Resolution.file_idx` values index the extracted batch, so `rels[file_idx]`
/// names the owning file.
pub fn fresh_interfaces(res: &Resolution, rels: &[String]) -> HashMap<String, ResolvedInterface> {
    let mut out: HashMap<String, ResolvedInterface> = HashMap::with_capacity(rels.len());
    for sym in &res.symbols {
        if let Some(rel) = rels.get(sym.file_idx) {
            out.entry(rel.clone()).or_default().symbols.push((
                sym.qualname.clone(),
                sym.kind.as_str().to_string(),
                sym.return_type.clone(),
            ));
        }
    }
    for edge in &res.edges {
        if edge.kind != EdgeKind::Inherits || edge.confidence != Confidence::Extracted {
            continue;
        }
        let (Some(src), Some(dst_idx)) = (res.symbols.get(edge.src_idx), edge.dst_idx) else {
            continue;
        };
        let Some(dst) = res.symbols.get(dst_idx) else {
            continue;
        };
        if !is_mro_edge(src, dst) {
            continue;
        }
        if let Some(rel) = rels.get(src.file_idx) {
            out.entry(rel.clone())
                .or_default()
                .inherits
                .push((src.qualname.clone(), dst.qualname.clone()));
        }
    }
    for field in &res.class_fields {
        if let Some(rel) = rels.get(field.file_idx) {
            out.entry(rel.clone()).or_default().class_fields.push((
                field.class_qualname.clone(),
                field.field.clone(),
                field.target_qualname.clone(),
            ));
        }
    }
    for export in &res.module_exports {
        let Some(rel) = rels.get(export.file_idx) else {
            continue;
        };
        let Some(target) = res.symbols.get(export.target_sym_idx) else {
            continue;
        };
        out.entry(rel.clone()).or_default().module_exports.push((
            export.module_qualname.clone(),
            export.exported_name.clone(),
            target.qualname.clone(),
        ));
    }
    for star in &res.module_stars {
        if let Some(rel) = rels.get(star.file_idx) {
            out.entry(rel.clone())
                .or_default()
                .module_stars
                .push((star.module_qualname.clone(), star.star_module.clone()));
        }
    }
    out.values_mut().for_each(ResolvedInterface::sort);
    out
}

/// The `load_carried_inherits` predicate: trait/interface "implementation"
/// edges are not part of the class MRO contract.
fn is_mro_edge(src: &NewSymbol, dst: &NewSymbol) -> bool {
    !(src.kind == SymbolKind::Class
        && matches!(dst.kind, SymbolKind::Trait | SymbolKind::Interface))
}

/// Interfaces of `rels` read from the previous database: one chunked pass per
/// table, never one query per file. Files absent from the index keep an empty
/// interface, so callers treat them as changed.
pub fn old_interfaces(
    old: &Connection,
    rels: &[String],
) -> Result<HashMap<String, ResolvedInterface>> {
    let mut out: HashMap<String, ResolvedInterface> = HashMap::with_capacity(rels.len());
    old_symbols(old, rels, &mut out)?;
    old_inherits(old, rels, &mut out)?;
    old_class_fields(old, rels, &mut out)?;
    old_exports(old, rels, &mut out)?;
    old_stars(old, rels, &mut out)?;
    for interface in out.values_mut() {
        interface.sort();
    }
    Ok(out)
}

fn old_symbols(old: &Connection, rels: &[String], out: &mut OldInterfaces) -> Result<()> {
    crate::db::for_each_chunk(old, rels, |old, placeholders, chunk| {
        let sql = format!(
            "SELECT file_path, qualname, kind, return_type FROM symbols WHERE file_path IN ({placeholders})"
        );
        let mut stmt = old.prepare(&sql)?;
        let mut rows = stmt.query(params_from_iter(chunk.iter()))?;
        while let Some(r) = rows.next()? {
            out.entry(r.get(0)?)
                .or_default()
                .symbols
                .push((r.get(1)?, r.get(2)?, r.get(3)?));
        }
        Ok(())
    })
}

fn old_inherits(old: &Connection, rels: &[String], out: &mut OldInterfaces) -> Result<()> {
    crate::db::for_each_chunk(old, rels, |old, placeholders, chunk| {
        let sql = format!(
            "SELECT f.path, s.qualname, ds.qualname
             FROM edges e
             JOIN symbols s ON s.id = e.src_id
             JOIN symbols ds ON ds.id = e.dst_id
             JOIN files f ON f.id = s.file_id
             WHERE f.path IN ({placeholders})
               AND e.kind = 'inherits' AND e.dst_id IS NOT NULL
               AND e.confidence = 'EXTRACTED'
               AND NOT (s.kind = 'class' AND ds.kind IN ('trait', 'interface'))"
        );
        let mut stmt = old.prepare(&sql)?;
        let mut rows = stmt.query(params_from_iter(chunk.iter()))?;
        while let Some(r) = rows.next()? {
            out.entry(r.get(0)?)
                .or_default()
                .inherits
                .push((r.get(1)?, r.get(2)?));
        }
        Ok(())
    })
}

fn old_class_fields(old: &Connection, rels: &[String], out: &mut OldInterfaces) -> Result<()> {
    crate::db::for_each_chunk(old, rels, |old, placeholders, chunk| {
        let sql = format!(
            "SELECT f.path, cf.class_qualname, cf.field, cf.target_qualname
             FROM class_fields cf JOIN files f ON f.id = cf.file_id
             WHERE f.path IN ({placeholders})"
        );
        let mut stmt = old.prepare(&sql)?;
        let mut rows = stmt.query(params_from_iter(chunk.iter()))?;
        while let Some(r) = rows.next()? {
            out.entry(r.get(0)?)
                .or_default()
                .class_fields
                .push((r.get(1)?, r.get(2)?, r.get(3)?));
        }
        Ok(())
    })
}

fn old_exports(old: &Connection, rels: &[String], out: &mut OldInterfaces) -> Result<()> {
    crate::db::for_each_chunk(old, rels, |old, placeholders, chunk| {
        let sql = format!(
            "SELECT f.path, me.module_qualname, me.exported_name, s.qualname
             FROM module_exports me
             JOIN files f ON f.id = me.file_id
             JOIN symbols s ON s.id = me.target_sym_id
             WHERE f.path IN ({placeholders})"
        );
        let mut stmt = old.prepare(&sql)?;
        let mut rows = stmt.query(params_from_iter(chunk.iter()))?;
        while let Some(r) = rows.next()? {
            out.entry(r.get(0)?).or_default().module_exports.push((
                r.get(1)?,
                r.get(2)?,
                r.get(3)?,
            ));
        }
        Ok(())
    })
}

fn old_stars(old: &Connection, rels: &[String], out: &mut OldInterfaces) -> Result<()> {
    crate::db::for_each_chunk(old, rels, |old, placeholders, chunk| {
        let sql = format!(
            "SELECT f.path, ms.module_qualname, ms.star_module
             FROM module_stars ms JOIN files f ON f.id = ms.file_id
             WHERE f.path IN ({placeholders})"
        );
        let mut stmt = old.prepare(&sql)?;
        let mut rows = stmt.query(params_from_iter(chunk.iter()))?;
        while let Some(r) = rows.next()? {
            out.entry(r.get(0)?)
                .or_default()
                .module_stars
                .push((r.get(1)?, r.get(2)?));
        }
        Ok(())
    })
}

/// Files among `pending` whose previous interface differs from the fresh one.
/// Batching is scoped to `pending`: every earlier round already decided the
/// rest, so their rows are never re-read.
pub fn changed_interfaces(
    old: &Connection,
    fresh: &HashMap<String, ResolvedInterface>,
    pending: &[String],
) -> Result<HashSet<String>> {
    let previous = old_interfaces(old, pending)?;
    Ok(pending
        .iter()
        .filter(|rel| previous.get(*rel) != fresh.get(*rel))
        .cloned()
        .collect())
}

/// Match fresh symbols to previous rows by `(file_path, qualname, kind)`.
///
/// A unique group keeps its old id. A duplicate group (`N:N`) matches
/// positionally by ascending `line_start` only when both sides have the same
/// count; otherwise the whole group allocates new ids and the file is reported
/// as cardinality-mismatched, which sends it back through propagation.
pub fn match_stable_ids(
    old: &Connection,
    old_map: &HashMap<String, crate::db::FileStat>,
    res: &Resolution,
    rels: &[String],
) -> Result<(PreservedIdMap, HashSet<String>)> {
    let mut map = PreservedIdMap {
        // File identity comes from the walk-prepared stat map: one lookup per
        // delta file, no SQL round trip per file.
        files: rels
            .iter()
            .filter_map(|rel| old_map.get(rel).map(|stat| (rel.clone(), stat.id)))
            .collect(),
        symbols: vec![None; res.symbols.len()],
    };
    let mismatched = match_symbol_ids(old, res, rels, &mut map)?;
    Ok((map, mismatched))
}

/// Match fresh symbols to previous rows by `(file_path, qualname, kind)` in
/// one chunked pass. A unique group keeps its old id; an equal-count duplicate
/// group matches positionally by ascending `line_start`; any other group
/// allocates new ids and marks its file cardinality-mismatched.
fn match_symbol_ids(
    old: &Connection,
    res: &Resolution,
    rels: &[String],
    map: &mut PreservedIdMap,
) -> Result<HashSet<String>> {
    let mut previous: PreviousGroups = HashMap::new();
    crate::db::for_each_chunk(old, rels, |old, placeholders, chunk| {
        let sql = format!(
            "SELECT file_path, qualname, kind, id, line_start
             FROM symbols WHERE file_path IN ({placeholders})"
        );
        let mut stmt = old.prepare(&sql)?;
        let mut rows = stmt.query(params_from_iter(chunk.iter()))?;
        while let Some(r) = rows.next()? {
            previous
                .entry((r.get(0)?, r.get(1)?, r.get(2)?))
                .or_default()
                .push((r.get(3)?, r.get(4)?));
        }
        Ok(())
    })?;
    for group in previous.values_mut() {
        group.sort_by_key(|(_, line)| *line);
    }
    assign_stable_ids(res, rels, &previous, map)
}

/// Align fresh duplicate groups against the previous rows by line order.
fn assign_stable_ids(
    res: &Resolution,
    rels: &[String],
    previous: &PreviousGroups,
    map: &mut PreservedIdMap,
) -> Result<HashSet<String>> {
    let mut fresh: HashMap<(String, String, String), Vec<usize>> = HashMap::new();
    for (idx, sym) in res.symbols.iter().enumerate() {
        if res.existing_ids.get(idx).copied().flatten().is_some() {
            continue;
        }
        let Some(rel) = rels.get(sym.file_idx) else {
            continue;
        };
        fresh
            .entry((
                rel.clone(),
                sym.qualname.clone(),
                sym.kind.as_str().to_string(),
            ))
            .or_default()
            .push(idx);
    }
    let mut mismatched: HashSet<String> = HashSet::new();
    for (key, mut idxs) in fresh {
        let Some(old_group) = previous.get(&key) else {
            continue;
        };
        idxs.sort_by_key(|&i| res.symbols[i].line_start);
        if old_group.len() == idxs.len() {
            for (idx, (old_id, _)) in idxs.iter().zip(old_group) {
                map.symbols[*idx] = Some(*old_id);
            }
        } else {
            mismatched.insert(key.0);
        }
    }
    Ok(mismatched)
}

/// Files that structurally depend on `frontier`: subclasses, `class_fields`
/// holders, star-import barrels, and re-export importers, all resolved over the
/// previous index.
pub fn structural_followers(old: &Connection, frontier: &[String]) -> Result<HashSet<String>> {
    let mut out = HashSet::new();
    if frontier.is_empty() {
        return Ok(out);
    }
    let queries = [
        "SELECT DISTINCT f.path FROM edges e
         JOIN symbols ds ON ds.id = e.dst_id
         JOIN files df ON df.id = ds.file_id
         JOIN symbols s ON s.id = e.src_id
         JOIN files f ON f.id = s.file_id
         WHERE e.kind = 'inherits' AND df.path IN ({})",
        "SELECT DISTINCT f.path FROM class_fields cf
         JOIN symbols d ON d.qualname = cf.target_qualname
         JOIN files df ON df.id = d.file_id
         JOIN files f ON f.id = cf.file_id
         WHERE df.path IN ({})",
        "SELECT DISTINCT f.path FROM module_stars ms
         JOIN symbols d ON d.qualname = ms.star_module
         JOIN files df ON df.id = d.file_id
         JOIN files f ON f.id = ms.file_id
         WHERE df.path IN ({})",
        "SELECT DISTINCT f.path FROM module_exports me
         JOIN symbols d ON d.id = me.target_sym_id
         JOIN files df ON df.id = d.file_id
         JOIN files f ON f.id = me.file_id
         WHERE df.path IN ({})",
    ];
    for template in queries {
        crate::db::for_each_chunk(old, frontier, |old, placeholders, chunk| {
            let sql = template.replace("{}", placeholders);
            crate::db::collect_first_column(old, &sql, chunk, &mut out)
        })?;
    }
    Ok(out)
}

/// One hop of inbound edges (any kind) whose destination is defined in
/// `frontier`. These files re-extract to rebind their call sites; they do not
/// propagate further on their own unless their interface also changed.
pub fn inbound_callers(old: &Connection, frontier: &[String]) -> Result<HashSet<String>> {
    let mut out = HashSet::new();
    if frontier.is_empty() {
        return Ok(out);
    }
    let template = "SELECT DISTINCT f.path FROM edges e
         JOIN symbols s ON s.id = e.src_id
         JOIN files f ON f.id = s.file_id
         JOIN symbols d ON d.id = e.dst_id
         JOIN files df ON df.id = d.file_id
         WHERE e.dst_id IS NOT NULL AND df.path IN ({})";
    crate::db::for_each_chunk(old, frontier, |old, placeholders, chunk| {
        let sql = template.replace("{}", placeholders);
        crate::db::collect_first_column(old, &sql, chunk, &mut out)
    })?;
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn interface_merge_reports_sorted_multisets() {
        let mut a = ResolvedInterface {
            symbols: vec![("m.b".into(), "function".into(), "".into())],
            inherits: vec![("m.C".into(), "m.Base".into())],
            ..Default::default()
        };
        a.sort();
        let mut b = ResolvedInterface {
            symbols: vec![("m.a".into(), "function".into(), "".into())],
            inherits: vec![("m.C".into(), "m.Base".into())],
            ..Default::default()
        };
        b.sort();
        assert_ne!(a, b, "a different symbol set is a different interface");
        // Duplicate (qualname, kind) rows stay a multiset, not a set.
        let mut c = b.clone();
        c.symbols.push(("m.a".into(), "function".into(), "".into()));
        c.sort();
        assert_ne!(b, c, "duplicate symbols must not collapse");
    }
}
