//! Command dispatch: routes each `cli::Cmd` family to its executor
//! and adapts query/graph/traversal results into rendered `ArmOut` text.

use crate::cli::{Cmd, MemAction};

use super::*;

pub(super) fn run_with_judge(
    cmd: &Cmd,
    root_arg: Option<&Path>,
    surface: Surface,
    judge: &mut Option<crate::query::reuse::judge::JudgeSession>,
) -> Result<ArmOut> {
    match cmd {
        Cmd::Build {
            force,
            max_parse_error_rate,
            embed,
        } => {
            let (line, mut stderr, shown) = crate::build::run_build_for_surface(
                root_arg,
                *force,
                *max_parse_error_rate,
                surface == Surface::Mcp,
            )?;
            if *embed {
                if let Ok(root) = crate::walk::discover_root(root_arg) {
                    match crate::query::reuse::judge::ensure_session(judge) {
                        Ok(sess) => {
                            let res = crate::query::reuse::judge::lazy_embed::populate_missing_embeddings_from_root(
                                &root, sess, None, None,
                            );
                            stderr.push_str(&format!(
                                "[eg] embedded {}/{} symbols\n",
                                res.done, res.total
                            ));
                        }
                        Err(note) => {
                            stderr.push_str(&format!("[eg] build --embed skipped: {note}\n"));
                        }
                    }
                }
            }
            Ok(ArmOut {
                stdout: format!("{line}\n"),
                stderr,
                shown: Some(shown),
                truncated: false,
            })
        }
        Cmd::Doctor { invalidate } => run_doctor(root_arg, *invalidate),
        Cmd::Usage { quality, global } => run_usage(root_arg, *quality, *global),
        Cmd::Session {
            json,
            since,
            compare,
            session,
            agent,
            window,
            engine_only,
            engine_deep,
        } => super::session::run_session(
            root_arg,
            &super::session::SessionParams {
                json: *json,
                since: *since,
                session: session.as_deref(),
                agent: agent.as_deref(),
                compare: *compare,
                window: window.as_deref(),
                engine_only: *engine_only,
                engine_deep: *engine_deep,
            },
        ),
        Cmd::Mem { action } => match action {
            MemAction::Write { .. } => run_mem_write(action, root_arg, surface, judge),
            MemAction::Touch { key, global } => run_mem_touch(key, *global, root_arg, surface),
            MemAction::Query { .. } => run_mem_query(action, root_arg, surface, judge),
            MemAction::Get { key, global } => run_mem_get(key, *global, root_arg, surface),
            MemAction::Delete { key, global } => run_mem_delete(key, *global, root_arg),
            MemAction::Export { global } => run_mem_export(*global, root_arg),
            MemAction::Import {
                path,
                force,
                global,
            } => run_mem_import(path, *force, *global, root_arg, judge),
        },
        _ => run_query(cmd, root_arg, surface, judge),
    }
}

fn run_doctor(root_arg: Option<&Path>, invalidate: bool) -> Result<ArmOut> {
    let root = crate::walk::discover_root(root_arg)?;
    let lines = if invalidate {
        crate::doctor::invalidate(&root)?
    } else {
        crate::doctor::report(&root)?
    };
    Ok(ArmOut::plain(join_lines(lines), String::new()))
}

fn run_usage(root_arg: Option<&Path>, quality: bool, global: bool) -> Result<ArmOut> {
    if global {
        let lines = crate::journal::global_summary(quality)?;
        return Ok(ArmOut::plain(join_lines(lines), String::new()));
    }
    let root = match crate::walk::discover_root(root_arg) {
        Ok(r) => r,
        Err(e) => {
            return Err(EgError::NoResults(format!(
                "{e}\n(hint: to view machine-wide telemetry across all repos, run: eg usage --global)"
            )));
        }
    };
    match crate::journal::summary(&root, quality) {
        Ok(lines) => Ok(ArmOut::plain(join_lines(lines), String::new())),
        Err(EgError::NoResults(msg)) => Err(EgError::NoResults(format!(
            "{msg}\n(hint: to view machine-wide telemetry across all repos, run: eg usage --global)"
        ))),
        Err(e) => Err(e),
    }
}

/// Reject invalid reuse/impact arguments before the index is opened; returns
/// the parsed impact edge kinds (`None` for every other command).
fn precheck_query(cmd: &Cmd) -> Result<Option<Vec<crate::extract::EdgeKind>>> {
    match cmd {
        Cmd::Impact { edges, .. } => Ok(Some(crate::query::parse_edge_kinds(edges)?)),
        Cmd::Reuse {
            limit,
            min_confidence,
            ..
        } => {
            if *limit > 100 {
                return Err(EgError::Usage("limit must be 0..=100".to_string()));
            }
            if !min_confidence.is_empty()
                && crate::query::reuse::ReuseConfidence::parse(min_confidence).is_none()
            {
                return Err(EgError::Usage(
                    "min-confidence must be low|provisional|medium|high".to_string(),
                ));
            }
            Ok(None)
        }
        _ => Ok(None),
    }
}

fn run_query(
    cmd: &Cmd,
    root_arg: Option<&Path>,
    surface: Surface,
    judge_session: &mut Option<crate::query::reuse::judge::JudgeSession>,
) -> Result<ArmOut> {
    let impact_kinds = precheck_query(cmd)?;
    let (root, conn) = open_query_for_surface(root_arg, surface)?;
    let ctx = crate::query::QueryCtx {
        conn: &conn,
        root: &root,
    };
    match cmd {
        Cmd::Impact { .. } => run_impact(&ctx, cmd, impact_kinds.unwrap_or_default()),
        Cmd::Unresolved {
            names,
            internal,
            path,
            limit,
        } => {
            let out = if *names {
                crate::query::unresolved_names(&ctx, path.as_deref(), *limit, *internal)?
            } else {
                crate::query::unresolved(&ctx, path.as_deref(), *limit, *internal)?
            };
            Ok(ArmOut::from_line_query(out))
        }
        Cmd::Reuse { .. } => run_reuse(&ctx, cmd, judge_session),
        Cmd::Search {
            terms,
            limit,
            max_bytes,
            semantic,
        } => Ok(ArmOut::from_line_query(crate::query::search_with_session(
            &ctx,
            terms,
            *limit,
            *max_bytes,
            *semantic,
            judge_session,
        )?)),
        Cmd::Arch {
            focus,
            path,
            diff,
            staged,
            base,
            level,
            limit,
            max_bytes,
        } => {
            let focus = crate::query::ArchFocus::parse(focus).ok_or_else(|| {
                EgError::Usage("arch: focus must be all|cycles|coupling|drspaces|slim".to_string())
            })?;
            let level = crate::query::ArchLevel::parse(level)
                .ok_or_else(|| EgError::Usage("arch: level must be package|file".to_string()))?;
            if (*staged || base.is_some()) && !*diff {
                return Err(EgError::Usage(
                    "arch: --staged and --base require --diff".to_string(),
                ));
            }
            Ok(ArmOut::from_line_query(crate::query::run_arch(
                &ctx,
                crate::query::ArchOpts {
                    focus,
                    path: path.clone(),
                    diff: *diff,
                    staged: *staged,
                    base: base.clone(),
                    level,
                    limit: *limit,
                    max_bytes: *max_bytes,
                },
            )?))
        }
        Cmd::Stats { path } => {
            let line = crate::insights::stats(&ctx, path.as_deref())?;
            crate::journal::record_result(crate::journal::OutcomeCounts::uniform(1), false, 0);
            Ok(ArmOut {
                stdout: format!("{line}\n"),
                stderr: String::new(),
                shown: Some(1),
                truncated: false,
            })
        }
        _ => run_graph_query(&ctx, cmd),
    }
}

/// Graph navigation and symbol-listing commands.
fn run_graph_query(ctx: &crate::query::QueryCtx, cmd: &Cmd) -> Result<ArmOut> {
    match cmd {
        Cmd::Callers { name, limit, depth } => {
            let mut arm = emit(crate::query::callers(
                ctx,
                name,
                crate::query::GraphQueryOpts {
                    limit: *limit,
                    depth: *depth,
                },
            )?)?;
            let mut mem_lines = Vec::new();
            crate::query::mem_surface::append_anchored_memories(
                ctx,
                &[],
                std::slice::from_ref(name),
                &mut mem_lines,
            );
            if !mem_lines.is_empty() {
                arm.stdout.push_str(&join_lines(mem_lines));
            }
            Ok(arm)
        }
        Cmd::Callees { name, limit, depth } => emit(crate::query::callees(
            ctx,
            name,
            crate::query::GraphQueryOpts {
                limit: *limit,
                depth: *depth,
            },
        )?),
        Cmd::Context {
            names,
            limit,
            body,
            max_lines,
            max_bytes,
            hops,
        } => Ok(ArmOut::from_line_query(crate::query::context_many(
            ctx,
            names,
            *limit,
            crate::query::ContextOpts {
                body: *body,
                max_lines: *max_lines,
                max_bytes: *max_bytes,
                hops: *hops,
            },
        )?)),
        Cmd::Imports { file, limit } => emit(crate::query::imports(ctx, file, *limit)?),
        Cmd::Symbols {
            file,
            outline,
            ranked,
            diff,
            seed,
            max_tokens,
            limit,
        } => {
            if *ranked || *diff || seed.is_some() || max_tokens.is_some() {
                Ok(ArmOut::from_line_query(crate::query::ranked_symbols_map(
                    ctx,
                    file,
                    *limit,
                    crate::query::PprMapOpts {
                        diff: *diff,
                        seed: seed.clone(),
                        max_tokens: max_tokens.unwrap_or(crate::query::DEFAULT_MAP_TOKENS),
                    },
                )?))
            } else {
                Ok(ArmOut::from_line_query(crate::query::symbols(
                    ctx,
                    file,
                    *limit,
                    crate::query::SymbolsOpts { outline: *outline },
                )?))
            }
        }
        _ => unreachable!("run_query called with a non-query command"),
    }
}

fn run_impact(
    ctx: &crate::query::QueryCtx,
    cmd: &Cmd,
    kinds: Vec<crate::extract::EdgeKind>,
) -> Result<ArmOut> {
    let Cmd::Impact {
        file,
        diff,
        staged,
        base,
        symbol,
        sites,
        depth,
        co_change,
        split_tests,
        limit,
        ..
    } = cmd
    else {
        unreachable!("run_impact called with a non-impact command");
    };
    let opts = crate::query::ImpactOpts {
        sites: *sites,
        depth: *depth,
        kinds,
        co_change: *co_change,
        symbol: symbol.clone(),
        split_tests: *split_tests,
    };
    if *diff {
        let out = crate::query::impact_diff(ctx, *staged, base.as_deref(), *limit, opts)?;
        return Ok(ArmOut::from_line_query(out));
    }
    if base.is_some() {
        return Err(EgError::Usage("--base requires --diff".into()));
    }
    if *staged {
        return Err(EgError::Usage("--staged requires --diff".into()));
    }
    let file_target = file.as_deref().filter(|s| !s.is_empty());
    let sym_target = symbol.as_deref().filter(|s| !s.is_empty());
    if file_target.is_none() && sym_target.is_none() {
        return Err(EgError::Usage(
            "impact requires <file>, --symbol, or --diff".into(),
        ));
    }
    let opts = crate::query::ImpactOpts {
        sites: opts.sites,
        depth: opts.depth,
        kinds: opts.kinds,
        co_change: opts.co_change,
        symbol: sym_target.map(str::to_string),
        split_tests: opts.split_tests,
    };
    let target = file_target.unwrap_or("");
    let out = if *co_change {
        crate::query::impact_cochange(ctx, target, *limit, opts)?
    } else {
        crate::query::impact_with_memory(ctx, target, *limit, opts)?
    };
    Ok(ArmOut::from_line_query(out))
}

fn run_reuse(
    ctx: &crate::query::QueryCtx,
    cmd: &Cmd,
    judge_session: &mut Option<crate::query::reuse::judge::JudgeSession>,
) -> Result<ArmOut> {
    let Cmd::Reuse {
        paths,
        all,
        limit,
        min_confidence,
        explain,
        show_suppressed,
        deep,
    } = cmd
    else {
        unreachable!("run_reuse called with a non-reuse command");
    };
    let min_conf = if min_confidence.is_empty() {
        crate::query::reuse::ReuseConfidence::Medium
    } else {
        crate::query::reuse::ReuseConfidence::parse(min_confidence).ok_or_else(|| {
            EgError::Usage("min-confidence must be low|provisional|medium|high".to_string())
        })?
    };
    let args = crate::query::reuse::ReuseRunArgs {
        paths: paths.clone(),
        all: *all,
        limit: *limit,
        min_confidence: min_conf,
        explain: *explain,
        show_suppressed: *show_suppressed,
        deep: *deep,
    };
    let out = crate::query::run_reuse_with_session(ctx, args, judge_session)?;
    Ok(ArmOut::from_line_query(out))
}
