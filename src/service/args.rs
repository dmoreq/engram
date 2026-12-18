//! MCP argument parsing: typed `ArgReader` bounds checks and per-family
//! conversion from tool JSON args into `CommandRequest`s.

use super::*;

/// The `ParamSpec` declaring argument `name` of tool `tool`. Every Int/Float
/// read goes through its spec so the declared bounds execute at the MCP
/// boundary instead of living only in the JSON Schema renderer; a missing
/// entry is an internal error (an argument wired into `from_tool_args`
/// without a TOOL_SPECS declaration).
fn param_spec(tool: &str, name: &str) -> Result<&'static ParamSpec> {
    TOOL_SPECS
        .iter()
        .find(|t| t.name == tool)
        .and_then(|t| t.params.iter().find(|p| p.name == name))
        .ok_or_else(|| {
            EgError::Internal(format!(
                "argument '{name}' of tool '{tool}' has no ParamSpec declaration"
            ))
        })
}

/// Build a `CommandRequest` from MCP tool arguments (untrusted JSON: every
/// field is type-checked here; anything else is a usage error).
/// Typed reader over untrusted MCP tool arguments.
struct ArgReader<'a>(&'a serde_json::Value);

impl ArgReader<'_> {
    fn s(&self, key: &str) -> Option<String> {
        self.0.get(key).and_then(|v| v.as_str()).map(str::to_string)
    }

    fn s_opt_spec(&self, tool: &str, name: &str) -> Result<Option<String>> {
        match self.0.get(name) {
            None | Some(serde_json::Value::Null) => Ok(None),
            Some(serde_json::Value::String(s)) => Ok(Some(s.clone())),
            Some(_) => Err(EgError::Usage(format!("{tool}: '{name}' must be a string"))),
        }
    }

    fn b_spec(&self, tool: &str, name: &str) -> Result<bool> {
        match self.0.get(name) {
            None | Some(serde_json::Value::Null) => Ok(false),
            Some(serde_json::Value::Bool(b)) => Ok(*b),
            Some(_) => Err(EgError::Usage(format!(
                "{tool}: '{name}' must be a boolean"
            ))),
        }
    }

    fn req(&self, key: &str) -> Result<String> {
        self.s(key)
            .ok_or_else(|| EgError::Usage(format!("missing required argument '{key}'")))
    }

    /// Read an Int argument per its TOOL_SPECS declaration (absent or null
    /// falls back to `default`). A non-integer is a usage error (the module's
    /// untrusted-JSON type contract), and a value above the declared max is
    /// clamped to it — the same clamp the design's cap contract assigns to
    /// every declared max ("N > 10,000 clamped to 10,000"; depth "clamp
    /// 1-10"). Values below min pass through untouched: the documented
    /// below-min policies differ per parameter (`limit` rejects < 1 with
    /// exit 2, depth clamps), so the min stays with the consumer that owns
    /// that contract. A param added to TOOL_SPECS cannot ship without its
    /// max executing here.
    fn n_spec(&self, tool: &str, name: &str, default: usize) -> Result<usize> {
        Ok(self.n_opt_spec(tool, name)?.unwrap_or(default))
    }

    /// The Option form for Int arguments that are genuinely optional inputs
    /// (`ttl`, `mem_export` limit): `None` only when the key is absent/null.
    fn n_opt_spec(&self, tool: &str, name: &str) -> Result<Option<usize>> {
        let ParamKind::Int { max, .. } = param_spec(tool, name)?.kind else {
            return Err(EgError::Internal(format!(
                "argument '{name}' of tool '{tool}' is not declared as Int"
            )));
        };
        let Some(v) = self.0.get(name).filter(|v| !v.is_null()) else {
            return Ok(None);
        };
        let mut n = v.as_u64().ok_or_else(|| {
            EgError::Usage(format!(
                "argument '{name}' must be a non-negative integer, got {v}"
            ))
        })? as usize;
        if let Some(max) = max {
            n = n.min(max.max(0) as usize);
        }
        Ok(Some(n))
    }

    /// Read a Float argument per its TOOL_SPECS declaration (absent or null
    /// falls back to `default`). A non-number is a usage error; out-of-range
    /// or non-finite values are rejected, matching the one declared Float's
    /// consumer contract (`build.rs` rejects outside [0, 1]).
    fn f_spec(&self, tool: &str, name: &str, default: f64) -> Result<f64> {
        let ParamKind::Float { min, max } = param_spec(tool, name)?.kind else {
            return Err(EgError::Internal(format!(
                "argument '{name}' of tool '{tool}' is not declared as Float"
            )));
        };
        let Some(v) = self.0.get(name).filter(|v| !v.is_null()) else {
            return Ok(default);
        };
        let x = v
            .as_f64()
            .filter(|x| x.is_finite() && *x >= min && *x <= max)
            .ok_or_else(|| {
                EgError::Usage(format!(
                    "argument '{name}' must be a finite number in [{min}, {max}], got {v}"
                ))
            })?;
        Ok(x)
    }

    /// Read a StrArray argument, executing the declared `maxItems` bound
    /// (MAX_STR_ARRAY_ITEMS, the same constant the JSON Schema renderer
    /// emits) here at the MCP boundary like every other declared bound:
    /// arrays above the cap are truncated to it, the clamp policy `n_opt_spec`
    /// applies to declared Int maxima. Every element is type-checked before
    /// the cap truncates.
    fn str_array(&self, name: &str) -> Result<Vec<String>> {
        let Some(v) = self.0.get(name).filter(|v| !v.is_null()) else {
            return Ok(Vec::new());
        };
        let arr = v.as_array().ok_or_else(|| {
            EgError::Usage(format!("argument '{name}' must be an array of strings"))
        })?;
        let mut out = Vec::with_capacity(arr.len().min(MAX_STR_ARRAY_ITEMS));
        for item in arr {
            let s = item.as_str().ok_or_else(|| {
                EgError::Usage(format!("argument '{name}' elements must be strings"))
            })?;
            out.push(s.to_string());
        }
        out.truncate(MAX_STR_ARRAY_ITEMS);
        Ok(out)
    }
}

/// Usage error for a tool name the `from_tool_args*` family does not route;
/// shared so the message cannot drift between the families.
fn unknown_tool(tool: &str) -> EgError {
    EgError::Usage(format!("unknown tool '{tool}'"))
}

pub fn from_tool_args(tool: &str, args: &serde_json::Value) -> Result<crate::cli::Cmd> {
    let a = ArgReader(args);
    if tool.starts_with("mem_") {
        from_mem_tool(tool, &a)
    } else {
        from_graph_tool(tool, &a)
    }
}

fn from_graph_tool(tool: &str, a: &ArgReader<'_>) -> Result<crate::cli::Cmd> {
    use crate::cli::Cmd;
    match tool {
        "build" => Ok(Cmd::Build {
            force: a.b_spec(tool, "force")?,
            max_parse_error_rate: a.f_spec(
                tool,
                "max_parse_error_rate",
                crate::query::DEFAULT_MAX_PARSE_ERROR_RATE,
            )?,
            embed: a.b_spec(tool, "embed")?,
        }),
        "callers" | "callees" => {
            let name = a.req("name")?;
            let limit = a.n_spec(tool, "limit", crate::query::DEFAULT_LIMIT)?;
            let depth = a.n_spec(tool, "depth", crate::query::DEFAULT_DEPTH)?;
            Ok(if tool == "callers" {
                Cmd::Callers { name, limit, depth }
            } else {
                Cmd::Callees { name, limit, depth }
            })
        }
        "context" => from_context(tool, a),
        "imports" => Ok(Cmd::Imports {
            file: a.req("file")?,
            limit: a.n_spec(tool, "limit", crate::query::DEFAULT_LIMIT)?,
        }),
        "impact" => from_impact(tool, a),
        "unresolved" => Ok(Cmd::Unresolved {
            names: a.b_spec(tool, "names")?,
            internal: a.b_spec(tool, "internal")?,
            path: a.s_opt_spec(tool, "path")?,
            limit: a.n_spec(tool, "limit", crate::query::DEFAULT_LIMIT)?,
        }),
        "symbols" => Ok(Cmd::Symbols {
            file: a.req("file")?,
            outline: a.b_spec(tool, "outline")?,
            ranked: a.b_spec(tool, "ranked")?,
            diff: a.b_spec(tool, "diff")?,
            seed: a.s_opt_spec(tool, "seed")?,
            max_tokens: a.n_opt_spec(tool, "max_tokens")?,
            limit: a.n_spec(tool, "limit", crate::query::DEFAULT_LIMIT)?,
        }),
        "reuse" => from_reuse(tool, a),
        "search" => Ok(Cmd::Search {
            terms: a.req("terms")?,
            limit: a.n_spec(tool, "limit", crate::query::DEFAULT_LIMIT)?,
            max_bytes: a.n_opt_spec(tool, "max_bytes")?,
            semantic: a.b_spec(tool, "semantic")?,
        }),
        "arch" => from_arch(tool, a),
        _ => Err(unknown_tool(tool)),
    }
}

fn from_arch(tool: &str, a: &ArgReader<'_>) -> Result<crate::cli::Cmd> {
    let focus = a
        .s_opt_spec(tool, "focus")?
        .unwrap_or_else(|| "all".to_string());
    let level = a
        .s_opt_spec(tool, "level")?
        .unwrap_or_else(|| "package".to_string());
    let path = a.s_opt_spec(tool, "path")?;
    let diff = a.b_spec(tool, "diff")?;
    let staged = a.b_spec(tool, "staged")?;
    let base = a.s_opt_spec(tool, "base")?;
    if diff && path.is_some() {
        return Err(EgError::Usage(
            "arch: pass either 'path' or 'diff', not both".to_string(),
        ));
    }
    if staged && base.is_some() {
        return Err(EgError::Usage(
            "arch: pass either 'staged' or 'base', not both".to_string(),
        ));
    }
    Ok(crate::cli::Cmd::Arch {
        focus,
        path,
        diff,
        staged,
        base,
        level,
        limit: a.n_spec(tool, "limit", 10)?,
        max_bytes: a.n_spec(tool, "max_bytes", crate::query::DEFAULT_ARCH_MAX_BYTES)?,
    })
}

/// Resolve the `name` / `names` pair of `context` into one non-empty batch.
fn context_names(tool: &str, a: &ArgReader<'_>) -> Result<Vec<String>> {
    let single = a.s_opt_spec(tool, "name")?;
    let batch = a.str_array("names")?;
    if single.is_some() && !batch.is_empty() {
        return Err(EgError::Usage(
            "context: pass either 'name' or 'names', not both".to_string(),
        ));
    }
    if !batch.is_empty() {
        if batch.len() > crate::query::MAX_CONTEXT_BATCH {
            return Err(EgError::Usage(format!(
                "context accepts at most {} symbols per call",
                crate::query::MAX_CONTEXT_BATCH
            )));
        }
        if batch.iter().any(|s| s.trim().is_empty()) {
            return Err(EgError::Usage(
                "context: 'names' elements must be non-empty".to_string(),
            ));
        }
        return Ok(batch);
    }
    let Some(n) = single else {
        return Err(EgError::Usage(
            "context requires 'name' or non-empty 'names'".to_string(),
        ));
    };
    if n.trim().is_empty() {
        return Err(EgError::Usage(
            "argument 'name' must be non-empty".to_string(),
        ));
    }
    Ok(vec![n])
}

fn from_context(tool: &str, a: &ArgReader<'_>) -> Result<crate::cli::Cmd> {
    Ok(crate::cli::Cmd::Context {
        names: context_names(tool, a)?,
        limit: a.n_spec(tool, "limit", crate::query::DEFAULT_CONTEXT_LIMIT)?,
        body: a.b_spec(tool, "body")?,
        max_lines: a.n_spec(tool, "max_lines", crate::query::DEFAULT_BODY_MAX_LINES)?,
        max_bytes: a.n_opt_spec(tool, "max_bytes")?,
        hops: a.n_spec(tool, "hops", 1)?,
    })
}

/// Reject contradictory `impact` selectors (file / symbol / diff / staged / base).
fn check_impact_selectors(
    file: &Option<String>,
    symbol: &Option<String>,
    base: &Option<String>,
    modes: (bool, bool),
) -> Result<()> {
    let (diff, staged) = modes;
    if diff && file.is_some() {
        return Err(EgError::Usage("cannot pass both file and diff".to_string()));
    }
    if diff && symbol.is_some() {
        return Err(EgError::Usage(
            "cannot pass both symbol and diff".to_string(),
        ));
    }
    if !diff && file.is_none() && symbol.is_none() {
        return Err(EgError::Usage(
            "impact requires file, symbol, or diff=true".to_string(),
        ));
    }
    if staged && !diff {
        return Err(EgError::Usage("staged requires diff=true".to_string()));
    }
    if base.is_some() && !diff {
        return Err(EgError::Usage("base requires diff=true".to_string()));
    }
    if base.is_some() && staged {
        return Err(EgError::Usage(
            "cannot pass both staged and base".to_string(),
        ));
    }
    Ok(())
}

fn from_impact(tool: &str, a: &ArgReader<'_>) -> Result<crate::cli::Cmd> {
    let file = a.s_opt_spec(tool, "file")?.filter(|s| !s.is_empty());
    let diff = a.b_spec(tool, "diff")?;
    let staged = a.b_spec(tool, "staged")?;
    let base = a.s_opt_spec(tool, "base")?;
    let symbol = a.s_opt_spec(tool, "symbol")?.filter(|s| !s.is_empty());
    check_impact_selectors(&file, &symbol, &base, (diff, staged))?;
    let edges_raw = a
        .s_opt_spec(tool, "edges")?
        .unwrap_or_else(|| crate::query::DEFAULT_IMPACT_EDGES.to_string());
    let _ = crate::query::parse_edge_kinds(&edges_raw)?;
    Ok(crate::cli::Cmd::Impact {
        file,
        diff,
        staged,
        base,
        symbol,
        sites: a.b_spec(tool, "sites")?,
        depth: a.n_spec(tool, "depth", crate::query::DEFAULT_DEPTH)?,
        edges: edges_raw,
        co_change: a.b_spec(tool, "co_change")?,
        split_tests: a.b_spec(tool, "split_tests")?,
        limit: a.n_spec(tool, "limit", crate::query::DEFAULT_LIMIT)?,
    })
}

fn from_reuse(tool: &str, a: &ArgReader<'_>) -> Result<crate::cli::Cmd> {
    if a.0
        .get("limit")
        .and_then(|v| v.as_u64())
        .is_some_and(|n| n > 100)
    {
        return Err(EgError::Usage("limit must be 0..=100".to_string()));
    }
    Ok(crate::cli::Cmd::Reuse {
        paths: a.str_array("paths")?,
        all: a.b_spec(tool, "all")?,
        limit: a.n_spec(tool, "limit", crate::query::DEFAULT_REUSE_LIMIT)?,
        min_confidence: a
            .s_opt_spec(tool, "min_confidence")?
            .unwrap_or_else(|| "medium".to_string()),
        explain: a.b_spec(tool, "explain")?,
        show_suppressed: a.b_spec(tool, "show_suppressed")?,
        deep: a.b_spec(tool, "deep")?,
    })
}

fn suggest_param(key: &str, params: &[ParamSpec]) -> Option<&'static str> {
    let candidates: &[&str] = match key {
        "query" | "q" | "pattern" | "text" | "term" => &["terms"],
        "file" | "dir" | "target" => &["path", "file"],
        "symbol" | "sym" => &["name", "names"],
        "reference" => &["ref"],
        _ => return None,
    };
    candidates
        .iter()
        .copied()
        .find(|cand| params.iter().any(|p| p.name == *cand))
}

fn reject_unknown_mem_keys(tool: &str, args: &serde_json::Value) -> Result<()> {
    let Some(obj) = args.as_object() else {
        return Ok(());
    };
    let Some(spec) = TOOL_SPECS.iter().find(|t| t.name == tool) else {
        return Ok(());
    };
    for key in obj.keys() {
        if key == "root" || (tool == "mem_query" && key == "reference") {
            continue;
        }
        if !spec.params.iter().any(|p| p.name == key) {
            let valid = spec
                .params
                .iter()
                .map(|p| p.name)
                .collect::<Vec<_>>()
                .join(", ");
            let hint = suggest_param(key, spec.params)
                .map(|h| format!(" — did you mean '{h}'?"))
                .unwrap_or_default();
            return Err(EgError::Usage(format!(
                "{tool}: unknown argument '{key}'{hint} (valid: {valid})"
            )));
        }
    }
    Ok(())
}

fn from_mem_tool(tool: &str, a: &ArgReader<'_>) -> Result<crate::cli::Cmd> {
    use crate::cli::{Cmd, MemAction};
    reject_unknown_mem_keys(tool, a.0)?;
    let action = match tool {
        "mem_write" => MemAction::Write {
            key: a.req("key")?,
            body: a.req("body")?,
            kind: a.req("kind")?,
            tags: a.s_opt_spec(tool, "tags")?.into_iter().collect(),
            refs: a.s_opt_spec(tool, "refs")?.into_iter().collect(),
            global: a.b_spec(tool, "global")?,
            confirm: a.b_spec(tool, "confirm")?,
        },
        "mem_touch" => MemAction::Touch {
            key: a.req("key")?,
            global: a.b_spec(tool, "global")?,
        },
        "mem_query" => from_mem_query(tool, a)?,
        "mem_get" => MemAction::Get {
            key: a.req("key")?,
            global: a.b_spec(tool, "global")?,
        },
        _ => return Err(unknown_tool(tool)),
    };
    Ok(Cmd::Mem { action })
}

fn from_mem_query(tool: &str, a: &ArgReader<'_>) -> Result<crate::cli::MemAction> {
    let local = a.b_spec(tool, "local")?;
    let global = a.b_spec(tool, "global")?;
    StoreScope::from_flags(local, global)?;
    let kind = a.s_opt_spec(tool, "kind")?;
    let _ = crate::memory::parse_kind_filter("mem query", kind.as_deref())?;
    let terms = a
        .s_opt_spec(tool, "terms")?
        .map(|t| {
            if t.trim().is_empty() {
                vec![t]
            } else {
                t.split_whitespace().map(str::to_string).collect()
            }
        })
        .unwrap_or_default();
    Ok(crate::cli::MemAction::Query {
        terms,
        all: a.b_spec(tool, "all")?,
        kind,
        limit: a.n_spec(tool, "limit", crate::memory::DEFAULT_MEM_LIMIT)?,
        global,
        reference: match a.s_opt_spec(tool, "ref")? {
            Some(v) => Some(v),
            None => a.s("reference"),
        },
        local,
        max_bytes: a.n_opt_spec(tool, "max_bytes")?,
        compact: a.b_spec(tool, "compact")?,
        stale: a.b_spec(tool, "stale")?,
    })
}
