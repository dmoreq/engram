//! Multi-crate Cargo workspace import rewriting: maps `use sibling_crate::*`
//! (marked `maybe_external` with the local module prefix) to the sibling's
//! indexed `lib_root` before external-import pruning runs.

use super::*;

fn strip_rust_scope_prefix<'a>(fctx: &FileCtx, path: &'a str) -> &'a str {
    for prefix in [
        Some(fctx.module.as_str()),
        fctx.crate_root.as_deref(),
        fctx.lib_root.as_deref(),
    ]
    .into_iter()
    .flatten()
    {
        if prefix.is_empty() {
            continue;
        }
        if let Some(rest) = path.strip_prefix(prefix).and_then(|s| s.strip_prefix('.')) {
            return rest;
        }
    }
    path
}

fn rewrite_crate_prefixed_path(
    module_paths: &HashSet<String>,
    rust_crates: &HashMap<String, String>,
    fctx: &FileCtx,
    path: &str,
) -> Option<String> {
    if module_paths.contains(path) {
        return None;
    }
    let stripped = strip_rust_scope_prefix(fctx, path);
    let (crate_seg, rest) = match stripped.split_once('.') {
        Some((c, r)) => (c, Some(r)),
        None => (stripped, None),
    };
    let lib_root = rust_crates.get(crate_seg)?;
    let rewritten = match rest {
        Some(r) if !lib_root.is_empty() => format!("{lib_root}.{r}"),
        Some(r) => r.to_string(),
        None => lib_root.clone(),
    };
    (!rewritten.is_empty()).then_some(rewritten)
}

fn rewrite_target(
    module_paths: &HashSet<String>,
    rust_crates: &HashMap<String, String>,
    fctx: &FileCtx,
    target: &mut ImportTarget,
) -> bool {
    let rewritten = match target {
        ImportTarget::Module { path } | ImportTarget::ModuleRoot { path } => {
            rewrite_crate_prefixed_path(module_paths, rust_crates, fctx, path)
        }
        ImportTarget::Symbol { module, .. } => {
            rewrite_crate_prefixed_path(module_paths, rust_crates, fctx, module)
        }
    };
    let Some(new_mod) = rewritten else {
        return false;
    };
    match target {
        ImportTarget::Module { path } | ImportTarget::ModuleRoot { path } => {
            *path = new_mod;
        }
        ImportTarget::Symbol { module, .. } => {
            *module = new_mod;
        }
    }
    true
}

fn rewrite_file_stars(
    module_paths: &HashSet<String>,
    rust_crates: &HashMap<String, String>,
    fctx: &mut FileCtx,
) {
    let mut stars = std::mem::take(&mut fctx.bindings.stars);
    let mut ext_stars = std::mem::take(&mut fctx.bindings.maybe_external_stars);
    let mut star_scopes = std::mem::take(&mut fctx.bindings.star_scopes);
    for (m, line) in &mut stars {
        let key = (m.clone(), *line);
        if !ext_stars.contains(&key) {
            continue;
        }
        let Some(new_mod) = rewrite_crate_prefixed_path(module_paths, rust_crates, fctx, m) else {
            continue;
        };
        ext_stars.remove(&key);
        if let Some(sc) = star_scopes.remove(&key) {
            star_scopes.insert((new_mod.clone(), *line), sc);
        }
        *m = new_mod;
    }
    fctx.bindings.stars = stars;
    fctx.bindings.maybe_external_stars = ext_stars;
    fctx.bindings.star_scopes = star_scopes;
}

fn rewrite_file_aliases(
    module_paths: &HashSet<String>,
    rust_crates: &HashMap<String, String>,
    fctx: &mut FileCtx,
) {
    let mut aliases = std::mem::take(&mut fctx.bindings.aliases);
    let mut ext_aliases = std::mem::take(&mut fctx.bindings.maybe_external_aliases);
    for (alias, entries) in &mut aliases {
        for (scope, target) in entries.iter_mut() {
            let key = (scope.clone(), alias.clone());
            if ext_aliases.contains(&key) && rewrite_target(module_paths, rust_crates, fctx, target)
            {
                ext_aliases.remove(&key);
            }
        }
    }
    fctx.bindings.aliases = aliases;
    fctx.bindings.maybe_external_aliases = ext_aliases;
}

pub(super) fn rewrite_workspace_rust_imports(t: &mut Tables) {
    if t.rust_crates.is_empty() {
        return;
    }
    let module_paths = &t.module_paths;
    let rust_crates = &t.rust_crates;
    for fctx in &mut t.file_ctx {
        if fctx.lang != Lang::Rust {
            continue;
        }
        let mut new_edges = std::mem::take(&mut fctx.import_edges);
        for e in &mut new_edges {
            if e.maybe_external && rewrite_target(module_paths, rust_crates, fctx, &mut e.target) {
                e.maybe_external = false;
            }
        }
        fctx.import_edges = new_edges;
        rewrite_file_stars(module_paths, rust_crates, fctx);
        rewrite_file_aliases(module_paths, rust_crates, fctx);
    }
}
