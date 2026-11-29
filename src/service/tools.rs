//! MCP tool registry: parameter specs and the `TOOL_SPECS` table mirrored
//! one-to-one with the CLI surface.

pub const MAX_STR_ARRAY_ITEMS: usize = 1000;

/// JSON type of one MCP tool argument.
pub enum ParamKind {
    Str,
    Int {
        min: i64,
        max: Option<i64>,
    },
    Float {
        min: f64,
        max: f64,
    },
    Bool,
    /// Array of strings, at most 1000 entries.
    StrArray,
}

pub struct ParamSpec {
    pub name: &'static str,
    pub kind: ParamKind,
    pub required: bool,
    pub description: &'static str,
}

pub struct ToolSpec {
    pub name: &'static str,
    pub description: &'static str,
    pub params: &'static [ParamSpec],
    /// Default `eg mcp` surface (without `--all-tools` or `--compact`): core
    /// navigation and memory tools.
    pub core: bool,
    /// Minimal `eg mcp --compact` surface: the 9 essential agent tools.
    pub compact: bool,
}

const LIMIT_PARAM: ParamSpec = ParamSpec {
    name: "limit",
    kind: ParamKind::Int {
        min: 1,
        max: Some(crate::query::MAX_LIMIT as i64),
    },
    required: false,
    description: "Max rows (default 50)",
};

const DEPTH_PARAM: ParamSpec = ParamSpec {
    name: "depth",
    kind: ParamKind::Int {
        min: 1,
        max: Some(crate::query::MAX_DEPTH as i64),
    },
    required: false,
    description: "Depth (default 1)",
};

const NAME_PARAM: ParamSpec = ParamSpec {
    name: "name",
    kind: ParamKind::Str,
    required: true,
    description: "Symbol or qualname",
};

const FILE_PARAM: ParamSpec = ParamSpec {
    name: "file",
    kind: ParamKind::Str,
    required: true,
    description: "Indexed file path",
};

const KEY_PARAM: ParamSpec = ParamSpec {
    name: "key",
    kind: ParamKind::Str,
    required: true,
    description: "Note key",
};

macro_rules! p_str {
    ($name:literal, $req:literal, $desc:literal) => {
        ParamSpec {
            name: $name,
            kind: ParamKind::Str,
            required: $req,
            description: $desc,
        }
    };
}

macro_rules! p_bool {
    ($name:literal, $desc:literal) => {
        ParamSpec {
            name: $name,
            kind: ParamKind::Bool,
            required: false,
            description: $desc,
        }
    };
}

macro_rules! p_int {
    ($name:literal, $min:literal, $max:expr, $req:literal, $desc:literal) => {
        ParamSpec {
            name: $name,
            kind: ParamKind::Int {
                min: $min,
                max: $max,
            },
            required: $req,
            description: $desc,
        }
    };
}

macro_rules! p_str_arr {
    ($name:literal, $desc:literal) => {
        ParamSpec {
            name: $name,
            kind: ParamKind::StrArray,
            required: false,
            description: $desc,
        }
    };
}

pub const TOOL_SPECS: &[ToolSpec] = &[
    ToolSpec {
        name: "build",
        description: "Index repo into .engram/index.db (atomic)",
        params: &[
            p_bool!("force", "Re-extract all; bypass parse-error abort"),
            ParamSpec {
                name: "max_parse_error_rate",
                kind: ParamKind::Float { min: 0.0, max: 1.0 },
                required: false,
                description: "Abort above error fraction (default 0.05)",
            },
        ],
        core: true,
        compact: true,
    },
    ToolSpec {
        name: "callers",
        description: "Callers of symbol (name, qualname, or path:line — not file path/terms); depth for transitive",
        params: &[NAME_PARAM, DEPTH_PARAM, LIMIT_PARAM],
        core: true,
        compact: true,
    },
    ToolSpec {
        name: "callees",
        description: "What this symbol calls (transitive with depth)",
        params: &[NAME_PARAM, DEPTH_PARAM, LIMIT_PARAM],
        core: true,
        compact: false,
    },
    ToolSpec {
        name: "path",
        description: "Shortest call path (path:line hops on resolved edges; dynamic dispatch may hide paths)",
        params: &[
            p_str!("from", true, "Start symbol"),
            p_str!("to", true, "Target symbol"),
            p_int!("depth", 1, Some(10), false, "Max hops (default 10)"),
        ],
        core: true,
        compact: true,
    },
    ToolSpec {
        name: "context",
        description: "Symbol context (name, qualname, or path:line — not file path): def, sig, optional body, callers, callees",
        params: &[
            NAME_PARAM,
            p_int!("limit", 1, Some(50), false, "Rows/section (default 10)"),
            p_bool!("body", "Include bounded symbol body from disk"),
            p_int!(
                "max_lines",
                1,
                Some(crate::query::MAX_BODY_LINES as i64),
                false,
                "Max body lines when body=true (default 80, max 200)"
            ),
        ],
        core: true,
        compact: true,
    },
    ToolSpec {
        name: "imports",
        description: "Outbound resolved imports for a file (external/unresolved omitted)",
        params: &[FILE_PARAM, LIMIT_PARAM],
        core: true,
        compact: false,
    },
    ToolSpec {
        name: "impact",
        description: "Files calling <file> or git diff (diff=true): 1 row/file, sites=true, edges/depth, or affected tests",
        params: &[
            p_str!("file", false, "Indexed repo-relative file path (omit when diff=true)"),
            p_bool!("diff", "Analyze git diff instead of a single file"),
            p_bool!("staged", "Analyze staged git diff (requires diff=true)"),
            p_bool!("sites", "List all call sites"),
            DEPTH_PARAM,
            p_str!("edges", false, "Edges: calls,imports,inherits,all (default calls,imports,inherits)"),
            p_bool!("co_change", "Append git co-change pairs from commit history"),
            LIMIT_PARAM,
        ],
        core: true,
        compact: true,
    },
    ToolSpec {
        name: "symbols",
        description: "Symbols in an indexed file or directory path (not a symbol name), ordered by line; outline=true adds signatures",
        params: &[
            p_str!("file", true, "Repo-relative file or directory path"),
            p_bool!("outline", "Append one-line signature"),
            LIMIT_PARAM,
        ],
        core: true,
        compact: false,
    },
    ToolSpec {
        name: "reuse",
        description: "Detect duplicates, suggest reuse; paths scopes scan, limit=0 count-only, judge=true arbitrates gray-band",
        params: &[
            p_str_arr!("paths", "Files/symbols (default: all)"),
            p_int!("limit", 0, Some(100), false, "Max results; 0 = count-only (default 10)"),
            p_bool!("deep_callee", "2nd-hop callees (weight 0.5)"),
            p_str!("min_confidence", false, "Min: low, provisional, medium, high (default low)"),
            p_str!("propose", false, "Propose signature; paths not allowed"),
            p_str_arr!("callees", "Proposed callees (with propose)"),
            p_bool!("explain", "Add detector/reason codes"),
            p_bool!("show_suppressed", "Include allowlisted + count"),
            p_str_arr!("coverage", "Opt-in: class, unresolved, tests"),
            p_bool!("judge", "Arbitrate gray-zone via eg-judge"),
        ],
        core: true,
        compact: true,
    },
    ToolSpec {
        name: "search",
        description: "Symbol search: bm25 + caller-ranked interface cards",
        params: &[
            p_str!("terms", true, "Space-separated terms (splits camel/snake_case)"),
            LIMIT_PARAM,
        ],
        core: true,
        compact: true,
    },
    ToolSpec {
        name: "usage",
        description: "Telemetry summary: calls, p50/p95 latency, errors, token savings, reuse stats",
        params: &[
            p_bool!("quality", "Include latency/error breakdown (default false)"),
            p_bool!("global", "Aggregate across all repos (~/.engram/usage.log) (default false)"),
        ],
        core: false,
        compact: false,
    },
    ToolSpec {
        name: "mem_write",
        description: "Save memory note (prose only, no source dumps); same content=no-op, changed=new rev",
        params: &[
            p_str!("key", true, "Key (<=200 chars, no control chars)"),
            p_str!("body", true, "Note prose (<=8192 bytes)"),
            p_str!("kind", true, "decision, gotcha, fact, task, procedure"),
            p_str!("tags", false, "Space-sep lowercase tags (<=16 x 32 chars)"),
            p_str!("refs", false, "Space-sep qualnames/repo paths (durable rejects .tmp/, .gitignore, external unless confirm=true)"),
            p_str!("scope", false, "durable (default, no expiry) or session (ttl, default 7d)"),
            p_int!("ttl", 1, None, false, "Session TTL sec; only with scope=session (default 604800=7d)"),
            p_str!("supersedes", false, "Replaced key (unknown=exit 1)"),
            p_bool!("global", "Write to global ~/.engram/memory.db"),
            p_bool!("touch", "Refresh created_at + re-assert TTL (expires_at) on matching content_hash"),
            p_bool!("confirm", "Required for reuse-allow/ & durable ref overrides"),
            p_int!("expected_rev", 1, None, false, "Require matching active rev"),
        ],
        core: true,
        compact: true,
    },
    ToolSpec {
        name: "mem_query",
        description: "Rank memory notes for terms (not with all=true); filter ref/kind/scope/since/until",
        params: &[
            p_str!("terms", false, "Space-separated terms (not with all)"),
            p_bool!("all", "List by recency instead of ranking"),
            p_str!("ref", false, "Filter by path or symbol"),
            p_str!("kind", false, "decision, gotcha, fact, task, procedure"),
            p_str!("scope", false, "durable or session"),
            p_int!("limit", 1, Some(100), false, "Max rows (default 10)"),
            p_bool!("include_superseded", "With all=true, include [superseded]"),
            p_bool!("global", "Global store only (default: local+global)"),
            p_str!("since", false, "created_at >= YYYY-MM-DD, YYYY-MM-DDTHH:MM:SSZ, or @unix"),
            p_str!("until", false, "created_at < YYYY-MM-DD, YYYY-MM-DDTHH:MM:SSZ, or @unix"),
            p_bool!("local", "Local store only (not with global)"),
            p_bool!("explain", "Add causal why: per ranked note"),
            p_bool!("legacy", "Legacy ASCII index (diagnostic)"),
            p_int!("max_bytes", 128, Some(32768), false, "Max output bytes (clamped 128..=32768)"),
        ],
        core: true,
        compact: true,
    },
    ToolSpec {
        name: "mem_touch",
        description: "Refresh anchored_at (last verified) on active revision without revision churn",
        params: &[
            KEY_PARAM,
            p_bool!("global", "Touch in global store"),
            p_int!("expected_rev", 1, None, false, "Succeed only if active revision matches"),
        ],
        core: true,
        compact: false,
    },
    ToolSpec {
        name: "mem_get",
        description: "Get current memory note for exact key plus revision count",
        params: &[
            KEY_PARAM,
            p_bool!("global", "Fetch from global store"),
            p_bool!("include_superseded", "Include latest superseded/retired revision if no active revision"),
        ],
        core: true,
        compact: false,
    },
    ToolSpec {
        name: "mem_delete",
        description: "Hard-delete all revisions and search rows for key; requires confirm=true",
        params: &[
            KEY_PARAM,
            p_bool!("global", "Delete from global store"),
            p_int!("expected_rev", 1, None, false, "Succeed only if active revision matches"),
            p_bool!("confirm", "Required confirmation for hard-delete (use mem_retire for reversible retirement)"),
        ],
        core: false,
        compact: false,
    },
    ToolSpec {
        name: "mem_retire",
        description: "Soft-retire active revision (purges search index; recoverable via mem_restore); requires confirm=true",
        params: &[
            KEY_PARAM,
            p_bool!("global", "Retire in global store"),
            p_int!("expected_rev", 1, None, false, "Succeed only if active revision matches"),
            p_bool!("confirm", "Required confirmation to retire"),
        ],
        core: false,
        compact: false,
    },
    ToolSpec {
        name: "mem_restore",
        description: "Restore soft-retired note into active search index",
        params: &[
            KEY_PARAM,
            p_bool!("global", "Restore in global store"),
        ],
        core: false,
        compact: false,
    },
    ToolSpec {
        name: "mem_gc",
        description: "Purge expired session notes and superseded revisions >30d",
        params: &[p_bool!("global", "Run GC on global store")],
        core: false,
        compact: false,
    },
    ToolSpec {
        name: "mem_export",
        description: "Export current memory notes as JSONL (default) or fenced Markdown",
        params: &[
            p_str!("format", false, "Format: jsonl (default) or markdown"),
            p_int!("limit", 1, None, false, "Take N most recent notes"),
            p_bool!("global", "Export from global store"),
            p_str!("since", false, "Lower bound on created_at: YYYY-MM-DD, YYYY-MM-DDTHH:MM:SSZ, or @unix-seconds"),
            p_str!("until", false, "Exclusive upper bound on created_at: YYYY-MM-DD, YYYY-MM-DDTHH:MM:SSZ, or @unix-seconds"),
            p_bool!("scan", "Run advisory scan for suspected secrets"),
        ],
        core: false,
        compact: false,
    },
    ToolSpec {
        name: "mem_import",
        description: "Import notes from JSONL or fenced Markdown (CLI accepts '-' for stdin); skips conflicts unless force=true",
        params: &[
            p_str!("path", true, "Repo-relative file over MCP; CLI also accepts '-'"),
            p_str!("format", false, "Format: jsonl or markdown (default: auto-detect)"),
            p_bool!("force", "Overwrite conflicting keys (default: skip)"),
            p_bool!("global", "Import into global store instead of project store"),
        ],
        core: false,
        compact: false,
    },
    ToolSpec {
        name: "mem_reindex",
        description: "Rebuild derived Unicode memory index (notes untouched)",
        params: &[
            p_bool!("global", "Rebuild global store"),
            p_bool!("embed", "Compute embeddings via eg-judge text model (EG_JUDGE_TEXT_MODEL)"),
        ],
        core: false,
        compact: false,
    },
    ToolSpec {
        name: "mem_triage",
        description: "Classify broken/modified memory anchors with git and index evidence",
        params: &[
            p_str!("key", false, "Restrict to one exact key"),
            p_str!("after_key", false, "Cursor: items strictly after this key"),
            p_int!("limit", 1, Some(25), false, "Max items (default 10, max 25)"),
            p_bool!("no_git", "Disable git rename/split enrichment"),
            p_bool!("global", "Triage global store"),
        ],
        core: false,
        compact: false,
    },
    ToolSpec {
        name: "unresolved",
        description: "Per-file unresolved-callee counts or sites (candidates only)",
        params: &[
            p_bool!("names", "List unresolved sites with file:line"),
            p_str!("path", false, "Restrict to repo-relative file/dir prefix"),
            LIMIT_PARAM,
        ],
        core: false,
        compact: false,
    },
    ToolSpec {
        name: "stats",
        description: "Index totals: files, symbols, edges, parse errors, sizes",
        params: &[
            p_str!("path", false, "Restrict to repo-relative file/dir prefix"),
        ],
        core: false,
        compact: false,
    },
];
