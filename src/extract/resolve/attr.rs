//! Attribute-chain callee resolution: receiver typing, class-path and
//! method lookup, Rust keyword paths, and ubiquitous-method fallbacks.

use super::*;

pub(super) fn resolve_attr_callee(ctx: &CallCtx<'_>, chain: &[String]) -> Outcome {
    resolve_attr_with_type_ref(ctx, chain).0
}

pub(super) fn resolve_attr_with_type_ref(
    ctx: &CallCtx<'_>,
    chain: &[String],
) -> (Outcome, Option<String>) {
    if chain.len() < 2 {
        return (Outcome::Unresolved, None);
    }
    // Macro-scanned simple method call: `["__macro__", recv, method]`.
    if chain[0] == "__macro__" && chain.len() == 3 {
        let recv = &chain[1];
        let method = &chain[2];
        let var_class = resolve_var_class(
            ctx.t,
            ctx.fi,
            recv,
            &ctx.site.scope_func,
            ctx.site.scope_class.as_deref(),
            ctx.site.line,
            ctx.depth,
        );
        if let Some(out) = receiver_typing(ctx, &chain[1..], method, var_class.as_deref()) {
            if !matches!(out, Outcome::Unresolved) {
                return (out, var_class);
            }
        }
        let fallback = rust_unknown_receiver_outcome(ctx.t, ctx.fi, method);
        if !matches!(fallback, Outcome::Unresolved) {
            return (fallback, None);
        }
        return (Outcome::Dropped, None);
    }
    // The method name is the final segment: `Outer.Inner.m()` must resolve
    // `m`, not the nested-class penultimate segment.
    let method = chain.last().unwrap();
    // self/cls (Python) and this (TS) inside a class body.
    if let Some(out) = resolve_receiver_method(ctx, chain, method) {
        return (out, None);
    }
    let var_class = resolve_var_class(
        ctx.t,
        ctx.fi,
        &chain[0],
        &ctx.site.scope_func,
        ctx.site.scope_class.as_deref(),
        ctx.site.line,
        ctx.depth,
    );
    // Receiver typing takes precedence over module interpretation
    // (Amendment 7b): a local binding shadows a same-named module.
    if let Some(out) = receiver_typing(ctx, chain, method, var_class.as_deref()) {
        return (out, var_class);
    }
    // A receiver initialized from a language builtin/global (`const el =
    // document.getElementById(...)`, `const ctx = new AudioContext()`) is a
    // host object, not a repo symbol. Drop before the shadowing check turns
    // `el.classList.add(...)` into an unresolved gap.
    if let Some(init) =
        receiver_binding_chain(ctx.fctx, &ctx.site.scope_func, &chain[0], ctx.site.line)
    {
        if init
            .first()
            .is_some_and(|root| is_builtin(ctx.fctx.lang, root))
        {
            return (Outcome::Dropped, None);
        }
    }
    // A local binding shadows a module/class name; still allow unknown-receiver
    // method fallback unless the local also shadows a same-file symbol.
    let local_shadows_module = is_local_binding(ctx.fctx, ctx.site, &chain[0]);
    let mut out = Outcome::Unresolved;
    if !local_shadows_module && chain[0] != "__macro__" {
        // Class-attribute call: Class.m(...) or pkg.Class.m(...).
        if let Some(cls_out) = class_path_lookup(ctx, chain, method) {
            return (cls_out, None);
        }
        // Rust path keywords. `Self::assoc()` resolves through the
        // enclosing impl target; `self::f()`/`super::f()` walk the module
        // tree from the current or parent module.
        if let Some(kw_out) = resolve_rust_keyword_path(ctx, chain) {
            return (kw_out, None);
        }
        // Module-qualified call through the alias map / module tree. An external
        // origin module arrives as Dropped; the same-file fallback below stays
        // reachable for both outcomes so untyped Rust receivers keep their
        // EXTRACTED edges.
        out = module_chain_outcome(ctx.t, ctx.fi, chain, &ctx.site.scope_func);
        if matches!(out, Outcome::Dropped) {
            return (Outcome::Dropped, None);
        }
        if !matches!(out, Outcome::Unresolved) {
            return (out, None);
        }
        if matches!(ctx.fctx.lang, Lang::Rust | Lang::Python) && matches!(out, Outcome::Unresolved)
        {
            if let Some(chained) = resolve_rust_chained_call(ctx, chain) {
                return (chained, None);
            }
        }
    }
    if ctx.fctx.bindings.external_roots.contains(&chain[0]) {
        return (Outcome::Dropped, None);
    }
    // Unknown Rust receiver: fall back to unique method resolution when
    // ubiquitous trait/stdlib names are excluded and local does not shadow a
    // same-file callable/type. Never bind std/core/alloc chains to repo types.
    if ctx.fctx.lang == Lang::Rust && matches!(chain[0].as_str(), "std" | "core" | "alloc") {
        return (Outcome::Dropped, None);
    }
    let shadows_local_sym =
        local_shadows_module && ctx.t.mod_child(&ctx.fctx.module, &chain[0]).is_some();
    if ctx.fctx.lang == Lang::Rust && chain.len() >= 2 && !shadows_local_sym {
        let method_name = chain.last().unwrap();
        let recv_out = rust_unknown_receiver_outcome(ctx.t, ctx.fi, method_name);
        if !matches!(recv_out, Outcome::Unresolved) {
            return (recv_out, None);
        }
    }
    if chain[0] == "__macro__" {
        return (Outcome::Dropped, None);
    }
    // Attribute calls on a language builtin/global receiver (`Math.floor`,
    // `document.getElementById`, `localStorage.getItem`, `console.log`,
    // `JSON.stringify`) are not repo call sites. The checks above already
    // gave local variables, user classes, and imports that shadow the
    // builtin name their chance, so anything still unresolved here is the
    // builtin itself. Without this the receiver chain leaks into the
    // unresolved-callee counter.
    if matches!(out, Outcome::Unresolved) && is_builtin(ctx.fctx.lang, &chain[0]) {
        return (Outcome::Dropped, None);
    }
    (out, None)
}

pub(super) fn is_rust_transparent_wrapper(name: &str) -> bool {
    matches!(
        name,
        "unwrap"
            | "expect"
            | "unwrap_or"
            | "unwrap_or_else"
            | "unwrap_or_default"
            | "clone"
            | "as_ref"
            | "as_mut"
            | "borrow"
            | "borrow_mut"
            | "deref"
            | "ok"
    )
}

pub(super) fn walk_field_chain(t: &Tables, start_class: &str, fields: &[String]) -> Option<String> {
    let mut cur = start_class.to_string();
    for field in fields {
        if let Some(next) = resolve_self_attr_type(t, &cur, field) {
            cur = next;
        } else if is_rust_transparent_wrapper(field) {
            continue;
        } else {
            return None;
        }
    }
    Some(cur)
}

/// A typed local receiver shadows a same-named module even when the method
/// miss leaves the call unresolved. Supports multi-hop `obj.field.m()`.
pub(super) fn receiver_typing(
    ctx: &CallCtx<'_>,
    chain: &[String],
    method: &str,
    base_class: Option<&str>,
) -> Option<Outcome> {
    if chain.len() < 2 {
        return None;
    }
    let cur_class = walk_field_chain(ctx.t, base_class?, &chain[1..chain.len() - 1])?;
    Some(mro_outcome(ctx.t, &cur_class, method))
}

pub(super) fn class_path_lookup(
    ctx: &CallCtx<'_>,
    chain: &[String],
    method: &str,
) -> Option<Outcome> {
    // R1 fix: a module-bound first segment (import x as y / from pkg
    // import mod) must NOT enter the class branch — `mod.K()` is a
    // constructor through the module path, not a method lookup. And a
    // class-path miss falls through to the module path.
    if chain_is_module_start(ctx.t, ctx.fi, &chain[0], &ctx.site.scope_func) {
        return None;
    }
    // Nested class constructor: `Outer.Inner()` arrives as ["Outer", "Inner"].
    if let Some(class_qn) = resolve_class_of_chain(ctx.t, ctx.fi, chain, &ctx.site.scope_func) {
        if let Some(idx) = unique_class_index(ctx.t, &class_qn) {
            return Some(Outcome::Extracted(idx));
        }
    }
    // Class method call: `Class.m(...)` or `Outer.Inner.m(...)`. A
    // constructor receiver (`Base().m()`, Amendment 18) arrives as
    // ["Base", "m"] and resolves through the same path.
    if chain.len() >= 2 {
        let class_chain = &chain[..chain.len() - 1];
        if let Some(class_qn) =
            resolve_class_of_chain(ctx.t, ctx.fi, class_chain, &ctx.site.scope_func)
        {
            let out = mro_outcome(ctx.t, &class_qn, method);
            if !matches!(out, Outcome::Unresolved) {
                return Some(out);
            }
            // Rust `Enum::Variant(...)`: resolve PascalCase variant calls to the enum symbol.
            if ctx.fctx.lang == Lang::Rust
                && method.chars().next().is_some_and(|c| c.is_uppercase())
            {
                if let Some(idx) = unique_class_index(ctx.t, &class_qn) {
                    return Some(Outcome::Extracted(idx));
                }
            }
        }
    }
    None
}

/// `self`/`cls`/`this` and `super` receivers. `None` means the chain is not
/// one of those receivers and the caller continues with class/module paths.
pub(super) fn resolve_receiver_method(
    ctx: &CallCtx<'_>,
    chain: &[String],
    method: &str,
) -> Option<Outcome> {
    if chain[0] == "self" || chain[0] == "cls" || chain[0] == "this" {
        // An explicit self/cls/this parameter of a nested function
        // shadows the owning method's implicit receiver.
        if is_local_binding(ctx.fctx, ctx.site, &chain[0]) {
            return Some(Outcome::Unresolved);
        }
        let Some(class_qn) = &ctx.site.scope_class else {
            return Some(Outcome::Unresolved);
        };
        if chain.len() == 2 {
            return Some(mro_outcome(ctx.t, class_qn, method));
        }
        if chain.len() >= 3 && (chain[0] == "self" || chain[0] == "this") {
            let Some(cur_class) = walk_field_chain(ctx.t, class_qn, &chain[1..chain.len() - 1])
            else {
                return Some(Outcome::Unresolved);
            };
            return Some(mro_outcome(ctx.t, &cur_class, method));
        }
        return Some(Outcome::Unresolved);
    }
    // super.m(): skip the own class, resolve against its bases.
    if chain[0] == "super" && chain.len() == 2 {
        let Some(class_qn) = &ctx.site.scope_class else {
            return Some(Outcome::Unresolved);
        };
        if let Some(bases) = ctx.t.class_bases.get(class_qn) {
            for base in bases {
                let out = mro_outcome(ctx.t, base, method);
                if !matches!(out, Outcome::Unresolved) {
                    return Some(out);
                }
            }
        }
        return Some(Outcome::Unresolved);
    }
    None
}

/// Shared full-qualname lookup at call sites: excludes `SymbolKind::Module`.
pub(super) fn qualname_outcome(t: &Tables, full: &str) -> Outcome {
    bare_candidates(t, t.by_qualname.get(full).map(Vec::as_slice), full, false)
        .unwrap_or(Outcome::Unresolved)
}

/// Module-qualified call from `self::`/`super::`. The parent directory may
/// not have its own module symbol (src/ layout without mod.rs), so a direct
/// qualname lookup is the fallback after the module tree walk.
pub(super) fn module_scoped_call(t: &Tables, lang: Lang, module: &str, rest: &[String]) -> Outcome {
    let out = chain_from_module(t, lang, module.to_string(), rest);
    if !matches!(out, Outcome::Unresolved) {
        return out;
    }
    let full = format!("{module}.{}", rest.join("."));
    qualname_outcome(t, &full)
}

/// Replace a leading `crate` segment with the crate root dir segment.
pub(super) fn root_chain(root: &str, chain: &[String]) -> Vec<String> {
    let mut out = vec![root.to_string()];
    out.extend_from_slice(&chain[1..]);
    out
}

/// Does the first chain segment bind to a module (alias or bare indexed name)?
pub(super) fn chain_is_module_start(t: &Tables, fi: usize, first: &str, scope: &str) -> bool {
    let fctx = &t.file_ctx[fi];
    match nearest_alias_scoped(fctx, scope, first).map(|(_, target)| target) {
        Some(ImportTarget::ModuleRoot { .. }) | Some(ImportTarget::Module { .. }) => true,
        Some(ImportTarget::Symbol { module, name }) => {
            t.module_paths.contains(&format!("{module}.{name}"))
        }
        None => t.module_paths.contains(first),
    }
}

/// Candidate outcome for a bare-name lookup across one namespace.
/// When `allow_module` is false (call sites), `SymbolKind::Module` is excluded.
pub(super) fn bare_candidates(
    t: &Tables,
    cands: Option<&[usize]>,
    display: &str,
    allow_module: bool,
) -> Option<Outcome> {
    let v = cands?;
    let mut filtered = v
        .iter()
        .copied()
        .filter(|&i| allow_module || t.symbols[i].kind != SymbolKind::Module);
    let first = filtered.next()?;
    if filtered.next().is_some() {
        Some(Outcome::Ambiguous(display.to_string()))
    } else {
        Some(Outcome::Extracted(first))
    }
}

pub(super) fn scope_visible(binding_scope: &str, scope: &str) -> bool {
    binding_scope.is_empty()
        || scope == binding_scope
        || scope
            .strip_prefix(binding_scope)
            .is_some_and(|r| r.starts_with('.'))
}

/// Nearest import binding for `name` at `scope`: an exact local scope (or a
/// nested function under it) beats a file-level binding.
pub(super) fn nearest_alias_scoped<'a>(
    fctx: &'a FileCtx,
    scope: &str,
    name: &str,
) -> Option<(&'a str, &'a ImportTarget)> {
    let entries = fctx.bindings.aliases.get(name)?;
    let mut best: Option<&'a (String, ImportTarget)> = None;
    for entry in entries {
        let binding_scope = entry.0.as_str();
        if scope_visible(binding_scope, scope)
            && best.is_none_or(|b| binding_scope.len() >= b.0.len())
        {
            best = Some(entry);
        }
    }
    best.map(|(binding_scope, target)| (binding_scope.as_str(), target))
}

/// A parameter or local variable in the current or an enclosing function
/// shadows module and file-level bindings. Python class scope is not lexical.
pub(super) fn is_local_binding(fctx: &FileCtx, site: &CallSite, name: &str) -> bool {
    local_before_scope(fctx, site, name, &fctx.module)
}

/// Stop at the import's own scope. Only a closer binding can hide its alias.
pub(super) fn local_before_scope(
    fctx: &FileCtx,
    site: &CallSite,
    name: &str,
    boundary: &str,
) -> bool {
    // Anonymous callback parameters shadow only inside their line range.
    if fctx.bindings.arrow_params.iter().any(|p| {
        (p.scope_func == site.scope_func
            || site
                .scope_func
                .strip_prefix(&p.scope_func)
                .is_some_and(|r| r.starts_with('.')))
            && p.var == name
            && p.start_line <= site.line
            && site.line <= p.end_line
    }) {
        return true;
    }
    let mut scope = site.scope_func.as_str();
    while !scope.is_empty() && scope != boundary {
        if fctx
            .bindings
            .locals
            .get(scope)
            .is_some_and(|s| s.contains(name))
        {
            return true;
        }
        // An assignment shadows only from its own line onward; a later
        // assignment must not erase an earlier valid bare call.
        if let Some(events) = fctx
            .bindings
            .assignments
            .get(scope)
            .and_then(|m| m.get(name))
        {
            if events.first().is_some_and(|(line, _)| *line <= site.line) {
                return true;
            }
        }
        let Some((parent, _)) = scope.rsplit_once('.') else {
            break;
        };
        if Some(parent) == site.scope_class.as_deref() {
            break;
        }
        scope = parent;
    }
    false
}
