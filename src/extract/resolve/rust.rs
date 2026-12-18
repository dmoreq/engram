//! Rust-specific resolution: cross-file `impl` target binding, `Self` return
//! types, keyword paths (`Self::`, `self::`, `super::`, `crate::`), chained
//! method/factory calls, and conservative unknown-receiver fallback.

use super::*;

fn resolve_relative_impl_chain(t: &Tables, impl_qn: &str, chain: &[String]) -> Option<String> {
    let mut module = impl_qn.rsplit_once('.')?.0.to_string();
    let mut rest = &chain[1..];
    if chain[0] == "super" {
        module = walk_super_module(&module, &mut rest)?;
    }
    let candidate = if rest.is_empty() {
        module
    } else {
        format!("{module}.{}", rest.join("."))
    };
    unique_class_exists(t, &candidate).then_some(candidate)
}

fn walk_super_module(start: &str, rest: &mut &[String]) -> Option<String> {
    let mut module = start.to_string();
    loop {
        module = module.rsplit_once('.')?.0.to_string();
        if rest.first().map(String::as_str) != Some("super") {
            return Some(module);
        }
        *rest = &rest[1..];
    }
}

fn resolve_rust_impl_chain(
    t: &Tables,
    fi: usize,
    impl_qn: &str,
    chain: &[String],
) -> Option<String> {
    let first = chain.first()?.as_str();
    if first == "self" || first == "super" {
        return resolve_relative_impl_chain(t, impl_qn, chain);
    }
    resolve_class_of_chain(t, fi, chain, impl_qn)
}

fn collect_rust_impl_targets(t: &mut Tables) -> Vec<(usize, String, Vec<String>)> {
    let mut pending = Vec::new();
    for (fi, fctx) in t.file_ctx.iter_mut().enumerate() {
        if fctx.lang != Lang::Rust {
            continue;
        }
        let Some(entries) = fctx.bindings.assignments.remove("__rust_impl__") else {
            continue;
        };
        for (impl_qn, chains) in entries {
            if let Some((_, chain)) = chains.into_iter().next() {
                pending.push((fi, impl_qn, chain));
            }
        }
    }
    pending
}

fn merge_impl_methods(t: &mut Tables, impl_qn: &str, canonical: &str) {
    let Some(methods) = t.class_methods.remove(impl_qn) else {
        return;
    };
    let target_methods = t.class_methods.entry(canonical.to_string()).or_default();
    for (name, idxs) in methods {
        let dst = target_methods.entry(name).or_default();
        for idx in idxs {
            if !dst.contains(&idx) {
                dst.push(idx);
            }
        }
    }
}

/// Bind cross-file `impl Type` scopes to their canonical struct/enum qualname
/// so `x.method()` and `self.method()` resolve across split `impl` files
/// without altering deterministic method symbol qualnames.
pub(super) fn resolve_rust_impl_targets(t: &mut Tables) {
    for (fi, impl_qn, chain) in collect_rust_impl_targets(t) {
        let Some(canonical) = resolve_rust_impl_chain(t, fi, &impl_qn, &chain) else {
            continue;
        };
        if canonical == impl_qn {
            continue;
        }
        t.impl_targets.insert(impl_qn.clone(), canonical.clone());
        merge_impl_methods(t, &impl_qn, &canonical);
        let bases = t.class_bases.entry(impl_qn).or_default();
        if !bases.contains(&canonical) {
            bases.push(canonical);
        }
    }
}

fn rewrite_file_self_returns(t: &Tables, ret_types: &mut [(String, Vec<String>)]) {
    for (func_qn, ret_chain) in ret_types {
        if ret_chain.len() != 1 || ret_chain[0] != "Self" {
            continue;
        }
        let Some((impl_qn, _)) = func_qn.rsplit_once('.') else {
            continue;
        };
        let canonical = t
            .impl_targets
            .get(impl_qn)
            .cloned()
            .or_else(|| unique_class_exists(t, impl_qn).then(|| impl_qn.to_string()));
        if let Some(c) = canonical {
            *ret_chain = c.split('.').map(str::to_string).collect();
        }
    }
}

/// Rewrite Rust `-> Self` (and `&Self`, `&mut Self`, `Option<Self>`, ...)
/// return-type chains to the canonical `impl` target class qualname.
pub(super) fn rewrite_rust_self_return_types(t: &mut Tables) {
    for fi in 0..t.file_ctx.len() {
        if t.file_ctx[fi].lang != Lang::Rust {
            continue;
        }
        let mut ret_types = std::mem::take(&mut t.file_ctx[fi].bindings.return_types);
        rewrite_file_self_returns(t, &mut ret_types);
        t.file_ctx[fi].bindings.return_types = ret_types;
    }
}

fn resolve_self_keyword_path(ctx: &CallCtx<'_>, chain: &[String]) -> Outcome {
    let Some(class_qn) = &ctx.site.scope_class else {
        return Outcome::Unresolved;
    };
    if chain.len() == 2 {
        return mro_outcome(ctx.t, class_qn, &chain[1]);
    }
    if chain.len() >= 3 {
        if let Some(cur_class) = walk_field_chain(ctx.t, class_qn, &chain[1..chain.len() - 1]) {
            return mro_outcome(ctx.t, &cur_class, chain.last().unwrap());
        }
    }
    Outcome::Unresolved
}

fn resolve_mod_keyword_path(ctx: &CallCtx<'_>, chain: &[String]) -> Outcome {
    let mut module = ctx
        .site
        .scope_mod
        .clone()
        .unwrap_or_else(|| ctx.fctx.module.to_string());
    let mut rest: &[String] = &chain[1..];
    if chain[0] == "super::" {
        let Some(parent) = walk_super_module(&module, &mut rest) else {
            return Outcome::Unresolved;
        };
        module = parent;
    }
    let out = module_scoped_call(ctx.t, ctx.fctx.lang, &module, rest);
    if matches!(out, Outcome::Unresolved) && chain.len() >= 3 {
        if let Some(chained) = resolve_rust_chained_call(ctx, chain) {
            return chained;
        }
    }
    out
}

/// Rust path keywords: `Self::`, `self::`, `super::`, and `crate::`. `None`
/// means the chain does not start with one of them.
pub(super) fn resolve_rust_keyword_path(ctx: &CallCtx<'_>, chain: &[String]) -> Option<Outcome> {
    match chain[0].as_str() {
        "Self" => Some(resolve_self_keyword_path(ctx, chain)),
        "self::" | "super::" => Some(resolve_mod_keyword_path(ctx, chain)),
        "crate" => {
            let out = crate_keyword_path(ctx, chain);
            if matches!(out, Outcome::Unresolved) && chain.len() >= 3 {
                if let Some(chained) = resolve_rust_chained_call(ctx, chain) {
                    return Some(chained);
                }
            }
            Some(out)
        }
        _ => None,
    }
}

/// Propagate receiver types across Rust chained calls (`Command::new().arg()`,
/// `make_foo().bar()`, `mod::make_foo().a().b()`), bounded by `ctx.depth`.
pub(super) fn resolve_rust_chained_call(ctx: &CallCtx<'_>, chain: &[String]) -> Option<Outcome> {
    if ctx.depth >= 4 || chain.len() < 2 {
        return None;
    }
    for split in 1..chain.len() {
        let Some(start_class) = resolve_target_class(
            ctx.t,
            ctx.fi,
            &chain[..split],
            &ctx.site.scope_func,
            ctx.site.scope_class.as_deref(),
            ctx.site.line,
            ctx.depth,
        ) else {
            continue;
        };
        let Some(cur_class) = walk_field_chain(ctx.t, &start_class, &chain[split..chain.len() - 1])
        else {
            continue;
        };
        let out = mro_outcome(ctx.t, &cur_class, chain.last().unwrap());
        if !matches!(out, Outcome::Unresolved) {
            return Some(out);
        }
    }
    None
}

pub(super) fn crate_keyword_path(ctx: &CallCtx<'_>, chain: &[String]) -> Outcome {
    let Some(root) = &ctx.fctx.crate_root else {
        return Outcome::Unresolved;
    };
    let out = module_chain_outcome(
        ctx.t,
        ctx.fi,
        &root_chain(root, chain),
        &ctx.site.scope_func,
    );
    if !matches!(out, Outcome::Unresolved) {
        return out;
    }
    // Intermediate segments may be plain namespaces (a src/ tree with no
    // mod.rs): look the whole path up as a qualname under the crate root
    // (Amendment 7a).
    let full = format!("{}.{}", root, chain[1..].join("."));
    let out = qualname_outcome(ctx.t, &full);
    if !matches!(out, Outcome::Unresolved) {
        return out;
    }
    // Binary-only crate (`src/main.rs` without `src/lib.rs`): `crate::`
    // re-exports and items live in `<root>.main` (or `"main"` at repo root).
    if !ctx.t.file_by_module.contains_key(root.as_str()) {
        let main_mod = main_module_for(root);
        let out = chain_from_module(ctx.t, ctx.fctx.lang, main_mod.clone(), &chain[1..]);
        if !matches!(out, Outcome::Unresolved) {
            return out;
        }
        return qualname_outcome(ctx.t, &format!("{main_mod}.{}", chain[1..].join(".")));
    }
    Outcome::Unresolved
}

pub(super) fn main_module_for(root: &str) -> String {
    if root.is_empty() {
        "main".to_string()
    } else {
        format!("{root}.main")
    }
}

/// Method names so common that a same-file match is not evidence of the
/// receiver's type.
fn is_ubiquitous_method(method: &str) -> bool {
    matches!(
        method,
        "new"
            | "default"
            | "clone"
            | "into"
            | "from"
            | "iter"
            | "len"
            | "next"
            | "fmt"
            | "drop"
            | "eq"
            | "cmp"
            | "to_string"
            | "as_ref"
            | "as_mut"
            | "unwrap"
            | "expect"
            | "map"
            | "and_then"
            | "push"
            | "pop"
            | "get"
            | "insert"
            | "remove"
            | "contains"
            | "is_empty"
            | "write"
            | "read"
            | "send"
            | "recv"
            | "poll"
            | "main"
            | "name"
            | "kind"
            | "path"
            | "as_str"
            | "id"
            | "build"
            | "finish"
            | "open"
            | "close"
            | "parse"
    )
}

#[inline]
fn has_dot_prefix(qualname: &str, prefix: &str) -> bool {
    qualname
        .strip_prefix(prefix)
        .is_some_and(|rest| rest.starts_with('.'))
}

#[inline]
fn has_two_part_dot_prefix(qualname: &str, module: &str, name: &str) -> bool {
    qualname
        .strip_prefix(module)
        .and_then(|rest| rest.strip_prefix('.'))
        .and_then(|rest| rest.strip_prefix(name))
        .is_some_and(|rest| rest.starts_with('.'))
}

fn in_rust_import_or_crate_scope(t: &Tables, fctx: &FileCtx, qualname: &str) -> bool {
    if !fctx.module.is_empty() && has_dot_prefix(qualname, &fctx.module) {
        return true;
    }
    for (star_mod, _) in &fctx.bindings.stars {
        if has_dot_prefix(qualname, star_mod) {
            return true;
        }
    }
    for entries in fctx.bindings.aliases.values() {
        for (_, target) in entries {
            let hit = match target {
                ImportTarget::Module { path } | ImportTarget::ModuleRoot { path } => {
                    has_dot_prefix(qualname, path)
                }
                ImportTarget::Symbol { module, name } => {
                    has_two_part_dot_prefix(qualname, module, name)
                }
            };
            if hit {
                return true;
            }
        }
    }
    let _ = t;
    false
}

fn unique_candidate(iter: impl Iterator<Item = usize>) -> Option<usize> {
    let mut found: Option<usize> = None;
    for idx in iter {
        if found.is_some_and(|f| f != idx) {
            return None;
        }
        found = Some(idx);
    }
    found
}

/// Conservatively resolve `receiver.method()` when the receiver type is
/// unknown: same-file unique -> import/crate-scoped unique -> workspace-unique
/// (`AmbiguousTarget` with `dst_id` populated).
pub(super) fn rust_unknown_receiver_outcome(t: &Tables, fi: usize, method: &str) -> Outcome {
    if is_ubiquitous_method(method) {
        return Outcome::Unresolved;
    }
    let Some(idxs) = t.methods_by_name.get(method) else {
        return Outcome::Unresolved;
    };
    if let Some(idx) = unique_candidate(
        idxs.iter()
            .copied()
            .filter(|&i| t.symbols[i].file_idx == fi),
    ) {
        return Outcome::Extracted(idx);
    }
    let fctx = &t.file_ctx[fi];
    let caller_is_test = t.symbols[fctx.module_sym_idx].is_test;
    let non_test_match = |&i: &usize| caller_is_test || !t.symbols[i].is_test;

    if let Some(idx) = unique_candidate(idxs.iter().copied().filter(|i| {
        non_test_match(i) && in_rust_import_or_crate_scope(t, fctx, &t.symbols[*i].qualname)
    })) {
        return Outcome::Extracted(idx);
    }
    if let Some(idx) = unique_candidate(idxs.iter().copied().filter(non_test_match)) {
        return Outcome::AmbiguousTarget(idx, t.symbols[idx].qualname.clone());
    }
    Outcome::Unresolved
}
