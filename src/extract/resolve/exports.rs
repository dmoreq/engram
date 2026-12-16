//! Module export/re-export collection and longest-prefix module walks.

use super::*;

fn collect_file_exports(
    t: &Tables,
    fctx: &FileCtx,
    exports: &mut Vec<ResolvedModuleExport>,
    stars: &mut Vec<ResolvedModuleStar>,
) {
    let file_idx = t.symbols[fctx.module_sym_idx].file_idx;
    for (star_mod, line) in &fctx.bindings.stars {
        let scope = fctx.bindings.star_scope(star_mod, *line);
        if (scope.is_empty() || scope == fctx.module) && star_mod != &fctx.module {
            stars.push(ResolvedModuleStar {
                file_idx,
                module_qualname: fctx.module.clone(),
                star_module: star_mod.clone(),
            });
        }
    }
    for (alias, entries) in &fctx.bindings.aliases {
        for (scope, target) in entries {
            if !scope.is_empty() && scope != &fctx.module {
                continue;
            }
            let ImportTarget::Symbol { module, name } = target else {
                continue;
            };
            let mut seen: HashSet<(&str, &str)> = HashSet::new();
            if let Some(Outcome::Extracted(dst_idx)) =
                follow_binding(t, (module, name), 0, &mut seen, alias)
            {
                exports.push(ResolvedModuleExport {
                    file_idx,
                    module_qualname: fctx.module.clone(),
                    exported_name: alias.clone(),
                    target_sym_idx: dst_idx,
                });
            }
        }
    }
}

pub(super) fn collect_module_exports(
    t: &Tables,
) -> (Vec<ResolvedModuleExport>, Vec<ResolvedModuleStar>) {
    let mut exports = Vec::new();
    let mut stars = Vec::new();
    for fctx in &t.file_ctx {
        collect_file_exports(t, fctx, &mut exports, &mut stars);
    }
    (exports, stars)
}

/// Walk the module tree: consume chain segments while the prefix names an
/// indexed module; return (module, remaining segments).
pub(super) fn longest_module_prefix(
    t: &Tables,
    start: &str,
    rest: &[String],
) -> Option<(String, Vec<String>)> {
    if !t.module_paths.contains(start) {
        let mut probe = start.to_string();
        let mut best: Option<(String, usize)> = None;
        for (i, seg) in rest.iter().enumerate() {
            probe = format!("{probe}.{seg}");
            if t.module_paths.contains(&probe) {
                best = Some((probe.clone(), i + 1));
            }
        }
        let (m, k) = best?;
        return Some((m, rest[k..].to_vec()));
    }
    let mut cur = start.to_string();
    let mut consumed = 0usize;
    for seg in rest {
        let next = format!("{cur}.{seg}");
        if t.module_paths.contains(&next) {
            cur = next;
            consumed += 1;
        } else {
            break;
        }
    }
    Some((cur, rest[consumed..].to_vec()))
}
