//! Interface-diff propagation planner and resolution-gap healing.

use super::*;

/// Planner state carried across propagation rounds: the current resolution,
/// the ids it matched, which delta files were already evaluated, and how many
/// evaluation rounds were spent.
pub(in crate::build) struct DeltaPlan {
    resolution: crate::extract::Resolution,
    preserved: crate::build::diff::PreservedIdMap,
    mismatched: HashSet<String>,
    expanded: HashSet<String>,
    seeds: HashSet<String>,
    needs_resolve: bool,
    rounds: usize,
}

/// Plan the delta: Stage 1 resolution over the disk-changed files, then a
/// bounded fixed point over structural dependents, one-hop inbound callers, and
/// resolution gaps. Every round re-resolves and re-diffs the accumulated delta,
/// so a file enters the propagation frontier only when its *own* interface
/// changed, not merely because it was pulled in.
pub(in crate::build) fn plan_build(
    prep: &mut BuildPrep,
    fe: &mut FreshExtract,
) -> Result<PlanOutcome> {
    let old = prep.old.take();
    let Some(old) = old.as_ref() else {
        // No previous index (first build or `--force`): one resolution pass,
        // no stable ids to preserve.
        let resolution = crate::extract::resolve(
            std::mem::take(&mut fe.extractions),
            crate::extract::CarriedIndex::default(),
        );
        return Ok(PlanOutcome::Planned(Box::new(PlannedBuild {
            resolution,
            preserved: Default::default(),
        })));
    };
    let rels = prep.delta_rels();
    let mut plan = seed_plan(prep, fe, old, &rels)?;
    let Some(structural) = structural_closure(old, prep, &plan.seeds)? else {
        return Ok(PlanOutcome::NeedsFullRebuild);
    };
    first_wave(prep, fe, old, &mut plan, structural)?;
    if fixed_point(prep, fe, old, &mut plan)? {
        return Ok(PlanOutcome::NeedsFullRebuild);
    }
    Ok(PlanOutcome::Planned(Box::new(PlannedBuild {
        resolution: plan.resolution,
        preserved: plan.preserved,
    })))
}

/// Stage 1: resolve the disk-changed files against the carried index, match
/// stable ids, and seed the frontier with every file whose change can
/// invalidate another file's resolution.
fn seed_plan(
    prep: &BuildPrep,
    fe: &FreshExtract,
    old: &rusqlite::Connection,
    rels: &[String],
) -> Result<DeltaPlan> {
    let carried_index = crate::db::load_carried(old, &prep.cls.carried, &prep.old_map)?;
    let resolution = crate::extract::resolve(fe.extractions.clone(), carried_index);
    let (preserved, mismatched) =
        crate::build::diff::match_stable_ids(old, &prep.old_map, &resolution, rels)?;
    let fresh = crate::build::diff::fresh_interfaces(&resolution, rels);
    let changed = crate::build::diff::changed_interfaces(old, &fresh, rels)?;
    let mut seeds: HashSet<String> = prep.deleted_paths().into_iter().collect();
    for (fi, rel) in rels.iter().enumerate() {
        if propagation_seed(prep, fe, fi, rel, &changed, &mismatched) {
            seeds.insert(rel.clone());
        }
    }
    Ok(DeltaPlan {
        resolution,
        preserved,
        mismatched,
        expanded: rels.iter().cloned().collect(),
        seeds,
        needs_resolve: false,
        rounds: 0,
    })
}

/// Transitive structural closure over carried dependents (subclasses, field
/// holders, star barrels, re-export importers). `None` means the closure did
/// not converge inside the round budget and the caller must rebuild in full.
fn structural_closure(
    old: &rusqlite::Connection,
    prep: &BuildPrep,
    seeds: &HashSet<String>,
) -> Result<Option<HashSet<String>>> {
    let mut structural: HashSet<String> = HashSet::new();
    let mut frontier: Vec<String> = seeds.iter().cloned().collect();
    frontier.sort();
    let mut rounds = 0usize;
    while !frontier.is_empty() {
        let next = expand_frontier(old, prep, &frontier, &structural)?;
        if next.is_empty() {
            break;
        }
        // Only an expansion that is actually needed spends a round.
        if rounds >= MAX_PROPAGATION_ROUNDS {
            return Ok(None);
        }
        rounds += 1;
        structural.extend(next.iter().cloned());
        frontier = next;
    }
    Ok(Some(structural))
}

/// One closure step: carried structural dependents of `frontier` that the
/// closure has not seen yet. A changed file is by definition not carried, so
/// the *results* are what must be carried, never the frontier itself.
fn expand_frontier(
    old: &rusqlite::Connection,
    prep: &BuildPrep,
    frontier: &[String],
    known: &HashSet<String>,
) -> Result<Vec<String>> {
    let mut next: Vec<String> = crate::build::diff::structural_followers(old, frontier)?
        .into_iter()
        .filter(|rel| prep.cls.carried.contains(rel) && !known.contains(rel))
        .collect();
    next.sort();
    Ok(next)
}

/// First wave: structural dependents plus one hop of inbound callers of the
/// seed set. Callers re-extract to rebind their sites; they do not propagate
/// further on their own unless their interface also changed.
fn first_wave(
    prep: &mut BuildPrep,
    fe: &mut FreshExtract,
    old: &rusqlite::Connection,
    plan: &mut DeltaPlan,
    structural: HashSet<String>,
) -> Result<()> {
    let mut batch = structural.clone();
    batch.extend(inbound_wave(old, &plan.seeds, &structural)?);
    absorb_rels(prep, fe, batch)?;
    Ok(())
}

/// One hop of inbound edges whose destination is defined in `seeds` or its
/// structural closure, minus files already marked for re-extraction.
fn inbound_wave(
    old: &rusqlite::Connection,
    seeds: &HashSet<String>,
    structural: &HashSet<String>,
) -> Result<HashSet<String>> {
    let mut targets: Vec<String> = seeds.iter().cloned().collect();
    targets.extend(structural.iter().cloned());
    targets.sort();
    Ok(crate::build::diff::inbound_callers(old, &targets)?
        .into_iter()
        .filter(|rel| !structural.contains(rel))
        .collect())
}

/// Bounded fixed point: re-resolve, re-diff, and pull in the dependents of any
/// evaluated file whose own interface changed, plus the files whose resolution
/// gaps the delta can now heal. Evaluation rounds share the propagation budget;
/// healing-only rounds are bounded by their own gap rows.
/// Returns `true` when the propagation budget was exhausted and the caller
/// must rebuild in full.
fn fixed_point(
    prep: &mut BuildPrep,
    fe: &mut FreshExtract,
    old: &rusqlite::Connection,
    plan: &mut DeltaPlan,
) -> Result<bool> {
    loop {
        let rels = prep.delta_rels();
        let pending: Vec<String> = rels
            .iter()
            .filter(|rel| !plan.expanded.contains(rel.as_str()))
            .cloned()
            .collect();
        let healed = plan_gap_files(old, prep, fe, &rels)?;
        if pending.is_empty() && healed.is_empty() {
            if plan.needs_resolve {
                re_resolve(prep, fe, old, plan, &[])?;
            }
            return Ok(false);
        }
        let Some(batch) = next_batch(
            &mut BatchCtx {
                prep,
                fe,
                old,
                plan,
                rels: &rels,
            },
            pending,
            healed,
        )?
        else {
            return Ok(true);
        };
        if absorb_rels(prep, fe, batch)? == 0 {
            // Resolution is already current and nothing new moved.
            return Ok(false);
        }
        plan.needs_resolve = true;
    }
}

struct BatchCtx<'a> {
    prep: &'a mut BuildPrep,
    fe: &'a mut FreshExtract,
    old: &'a rusqlite::Connection,
    plan: &'a mut DeltaPlan,
    rels: &'a [String],
}

/// Build one round's absorption batch. `Ok(None)` means the propagation budget
/// is exhausted: the caller reruns the whole build. Healing-only rounds absorb
/// without an evaluation round — an unchanged file cannot change its own
/// interface, and its absorbed files are evaluated by the next round.
fn next_batch(
    bctx: &mut BatchCtx<'_>,
    pending: Vec<String>,
    healed: HashSet<String>,
) -> Result<Option<HashSet<String>>> {
    let BatchCtx {
        prep,
        fe,
        old,
        plan,
        rels,
    } = bctx;
    let mut batch = healed;
    if pending.is_empty() {
        return Ok(Some(batch));
    }
    if plan.rounds >= MAX_PROPAGATION_ROUNDS {
        return Ok(None);
    }
    plan.rounds += 1;
    let changed = re_resolve(prep, fe, old, plan, &pending)?;
    let mut expand = Vec::new();
    for rel in &pending {
        let fi = rels.iter().position(|r| r == rel).unwrap_or(usize::MAX);
        if propagation_seed(prep, fe, fi, rel, &changed, &plan.mismatched) {
            expand.push(rel.clone());
        }
        plan.expanded.insert(rel.clone());
    }
    if !expand.is_empty() {
        let seeds: HashSet<String> = expand.iter().cloned().collect();
        let Some(closure) = structural_closure(old, prep, &seeds)? else {
            return Ok(None);
        };
        batch.extend(closure.iter().cloned());
        batch.extend(inbound_wave(old, &seeds, &closure)?);
    }
    Ok(Some(batch))
}

/// Resolve the accumulated delta against the remaining carried set and refresh
/// the stable-id match. With `pending`, also diff those files' interfaces.
fn re_resolve(
    prep: &mut BuildPrep,
    fe: &mut FreshExtract,
    old: &rusqlite::Connection,
    plan: &mut DeltaPlan,
    pending: &[String],
) -> Result<HashSet<String>> {
    let rels = prep.delta_rels();
    let carried_index = crate::db::load_carried(old, &prep.cls.carried, &prep.old_map)?;
    plan.resolution = crate::extract::resolve(fe.extractions.clone(), carried_index);
    let (preserved, mismatched) =
        crate::build::diff::match_stable_ids(old, &prep.old_map, &plan.resolution, &rels)?;
    plan.preserved = preserved;
    plan.mismatched = mismatched;
    plan.needs_resolve = false;
    if pending.is_empty() {
        return Ok(HashSet::new());
    }
    let fresh = crate::build::diff::fresh_interfaces(&plan.resolution, &rels);
    crate::build::diff::changed_interfaces(old, &fresh, pending)
}

/// True when a delta file must pull in other files: it is new, either parse
/// status is not `ok`, it re-exports a module root, its own interface changed,
/// or its stable ids could not be matched by cardinality.
pub(in crate::build) fn propagation_seed(
    prep: &BuildPrep,
    fe: &FreshExtract,
    fi: usize,
    rel: &str,
    changed: &HashSet<String>,
    mismatched: &HashSet<String>,
) -> bool {
    let new_file = !prep.old_map.contains_key(rel);
    let old_ok = prep
        .old_map
        .get(rel)
        .is_none_or(|stat| stat.parse_status == "ok");
    let new_ok = fe.rows.get(fi).is_none_or(|row| row.parse_status == "ok");
    let module_root = fe
        .extractions
        .get(fi)
        .is_some_and(|fx| fx.module_root_export);
    new_file
        || !old_ok
        || !new_ok
        || module_root
        || changed.contains(rel)
        || mismatched.contains(rel)
}

/// Amendment 15 (R6d A4): the fast path must heal resolution gaps. When the
/// delta introduces symbol names that did not exist in the old index, a carried
/// file whose unresolved call (or AMBIGUOUS edge) mentions one of those names
/// can now resolve — re-extract exactly those files. A duplicate group whose
/// count changed is the same shape of change in the other direction.
/// Bounded by gap rows, not by corpus size.
pub(in crate::build) fn plan_gap_files(
    old: &rusqlite::Connection,
    prep: &BuildPrep,
    fe: &FreshExtract,
    delta: &[String],
) -> Result<HashSet<String>> {
    let mut changed = delta.to_vec();
    changed.extend(prep.deleted_paths());
    changed.sort();
    let old_changed_quals = crate::db::qualnames_for_files(old, &changed)?;
    let mut query_quals: HashSet<String> = old_changed_quals.iter().cloned().collect();
    for fx in &fe.extractions {
        for sym in &fx.symbols {
            query_quals.insert(sym.qualname.clone());
        }
    }
    let query_list: Vec<String> = query_quals.into_iter().collect();
    let old_qual_files = crate::db::symbol_qualname_files_for(old, &query_list)?;
    let old_counts = crate::db::symbol_counts_for_files(old, &changed)?;
    let mut fresh = collect_fresh_quals(fe, delta, &old_qual_files);
    let mut changed_quals = std::mem::take(&mut fresh.duplicate_quals);
    changed_quals.extend(changed_qualnames(
        &old_changed_quals,
        &prep.cls.carried,
        &old_qual_files,
        &fresh.files,
    ));
    changed_quals.extend(reduced_counts(&old_counts, &fresh));
    let mut gap = HashSet::new();
    if !fresh.new_names.is_empty() {
        gap.extend(crate::db::gap_files_for_new_names(old, &fresh.new_names)?);
    }
    if !changed_quals.is_empty() {
        gap.extend(crate::db::gap_files_for_candidate_changes(
            old,
            &changed_quals,
        )?);
    }
    Ok(gap)
}

/// Qualnames whose duplicate count changed inside a delta file. A shrink
/// leaves fewer candidates for the same bare name, so carried AMBIGUOUS sites
/// naming it must re-extract; a growth is already covered by `new_names` and
/// the file-set comparison.
fn reduced_counts(
    old_counts: &HashMap<(String, String), i64>,
    fresh: &FreshQuals,
) -> HashSet<String> {
    let mut out = HashSet::new();
    for per_file in fresh.counts.values() {
        for (qual, count) in per_file {
            let reduced = old_counts
                .get(&(qual.clone(), qual.clone()))
                .is_some_and(|old| old != count);
            if reduced {
                out.insert(qual.clone());
            }
        }
    }
    out
}

#[derive(Default)]
pub(in crate::build) struct FreshQuals {
    new_names: HashSet<String>,
    duplicate_quals: HashSet<String>,
    files: HashMap<String, HashSet<String>>,
    /// `rel -> (qualname -> fresh row count)` over the delta extraction, for
    /// duplicate-count change detection inside one delta file.
    counts: HashMap<String, HashMap<String, i64>>,
}

/// Fresh qualname census: names the old index has never seen, names defined in
/// more than one file, and per-file counts of every defined name.
pub(in crate::build) fn collect_fresh_quals(
    fe: &FreshExtract,
    rels: &[String],
    old_qual_files: &HashMap<String, HashSet<String>>,
) -> FreshQuals {
    let mut out = FreshQuals::default();
    for fx in &fe.extractions {
        let rel = rels.get(fx.file_idx).cloned().unwrap_or_default();
        for sym in &fx.symbols {
            if !old_qual_files.contains_key(&sym.qualname) {
                out.new_names.insert(sym.qualname.clone());
            } else if old_qual_files
                .get(&sym.qualname)
                .is_some_and(|paths| paths.iter().any(|p| p.as_str() != rel))
            {
                out.duplicate_quals.insert(sym.qualname.clone());
            }
            out.files
                .entry(sym.qualname.clone())
                .or_default()
                .insert(rel.clone());
            *out.counts
                .entry(rel.clone())
                .or_default()
                .entry(sym.qualname.clone())
                .or_insert(0) += 1;
        }
    }
    out
}

/// Qualnames whose defining file set changed. A shrink leaves no resolved edge
/// for the closure to follow, so carried sites naming the old qualname must
/// re-extract; a growth can turn an unresolved site into a resolved one.
pub(in crate::build) fn changed_qualnames(
    old_changed_quals: &HashSet<String>,
    carried: &HashSet<String>,
    old_quals: &HashMap<String, HashSet<String>>,
    fresh_quals: &HashMap<String, HashSet<String>>,
) -> Vec<String> {
    let mut out = Vec::new();
    for q in old_changed_quals {
        let Some(old_files) = old_quals.get(q) else {
            continue;
        };
        let mut new_files: HashSet<&str> = old_files
            .iter()
            .filter(|p| carried.contains(*p))
            .map(String::as_str)
            .collect();
        if let Some(files) = fresh_quals.get(q) {
            new_files.extend(files.iter().map(String::as_str));
        }
        if new_files.len() != old_files.len() || new_files.iter().any(|p| !old_files.contains(*p)) {
            out.push(q.clone());
        }
    }
    out
}
