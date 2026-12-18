//! Carried-index merging for incremental builds.

use super::*;

/// Merge carried symbols (fast path): join the resolution tables; their rows
/// are already stored and are never re-inserted.
pub(super) fn merge_carried(t: &mut Tables, carried: CarriedIndex) {
    let CarriedIndex {
        symbols: carried_syms,
        inherits: carried_inherits,
        class_fields: carried_fields,
        reexports: carried_reexports,
        module_stars: carried_stars,
    } = carried;
    let mut row_to_idx: HashMap<i64, usize> = HashMap::with_capacity(carried_syms.len());
    for c in carried_syms {
        t.module_paths.insert(c.module.clone());
        debug_assert!(
            t.file_ctx.len() < usize::MAX,
            "carried file_idx sentinel collided with a real file index"
        );
        if !c.return_type.is_empty() {
            t.return_types
                .insert(c.qualname.clone(), c.return_type.clone());
        }
        let sym_idx = t.symbols.len();
        row_to_idx.insert(c.row_id, sym_idx);
        let sym = NewSymbol {
            kind: c.kind,
            name: c.name.clone(),
            qualname: c.qualname.clone(),
            file_idx: usize::MAX,
            line_start: 0,
            line_end: 0,
            signature: String::new(),
            doc_summary: String::new(),
            return_type: c.return_type,
            ast_minhash: c.ast_minhash,
            stmt_hashes: c.stmt_hashes,
            ast_nodes: c.ast_nodes,
            ast_flags: c.ast_flags,
            ..Default::default()
        };
        register_symbol(t, sym, &c.module, Some(c.row_id));
    }
    for (sub_qn, base_qn) in carried_inherits {
        t.class_bases.entry(sub_qn).or_default().push(base_qn);
    }
    for (class_qn, field, target_qn) in carried_fields {
        t.class_fields
            .entry(class_qn)
            .or_default()
            .insert(field, target_qn);
    }
    for (mod_qn, exported_name, dst_row_id) in carried_reexports {
        if let Some(&sym_idx) = row_to_idx.get(&dst_row_id) {
            t.carried_reexports
                .entry(mod_qn)
                .or_default()
                .entry(exported_name)
                .or_default()
                .push(sym_idx);
        }
    }
    for (mod_qn, star_mod) in carried_stars {
        t.carried_stars.entry(mod_qn).or_default().push(star_mod);
    }
}

/// Stack-allocated cycle guard for binding resolution (`<= 8` hops avoids heap
/// allocation on nearly every call site, spilling to `HashSet` only if deeper).
pub(super) struct BindingSeen<'a> {
    stack: [(&'a str, &'a str); 8],
    len: usize,
    overflow: Option<HashSet<(&'a str, &'a str)>>,
}

impl<'a> BindingSeen<'a> {
    pub(super) fn new() -> Self {
        Self {
            stack: [("", ""); 8],
            len: 0,
            overflow: None,
        }
    }

    pub(super) fn insert(&mut self, item: (&'a str, &'a str)) -> bool {
        if let Some(set) = self.overflow.as_mut() {
            return set.insert(item);
        }
        if self.stack[..self.len].contains(&item) {
            return false;
        }
        if self.len < self.stack.len() {
            self.stack[self.len] = item;
            self.len += 1;
            return true;
        }
        let mut set: HashSet<(&'a str, &'a str)> = self.stack.iter().copied().collect();
        let inserted = set.insert(item);
        self.overflow = Some(set);
        inserted
    }
}
