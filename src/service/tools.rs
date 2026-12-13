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
    /// Minimal `eg mcp --compact` surface: the 10 essential agent tools.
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
        compact: true,
    },
    ToolSpec {
        name: "callers",
        description: "Callers of symbol (name, qualname, or path:line — not file path/terms); depth for transitive",
        params: &[NAME_PARAM, DEPTH_PARAM, LIMIT_PARAM],
        compact: true,
    },
    ToolSpec {
        name: "callees",
        description: "What this symbol calls (transitive with depth)",
        params: &[NAME_PARAM, DEPTH_PARAM, LIMIT_PARAM],
        compact: false,
    },
    ToolSpec {
        name: "context",
        description: "Symbol context (name, qualname, or path:line — not file path): def, sig, optional body, callers, callees; supports batch names[]",
        params: &[
            p_str!("name", false, "Symbol, qualname, or path:line (omit when passing names)"),
            p_str_arr!("names", "Batch of 1..=20 symbols, qualnames, or path:line pointers (omit when passing name)"),
            p_int!("limit", 1, Some(50), false, "Rows/section (default 10)"),
            p_bool!("body", "Include bounded symbol body from disk"),
            p_int!(
                "max_lines",
                1,
                Some(crate::query::MAX_BODY_LINES as i64),
                false,
                "Max body lines when body=true (default 80, max 200)"
            ),
            p_int!("max_bytes", 128, Some(32768), false, "Max output bytes (clamped 128..=32768)"),
        ],
        compact: true,
    },
    ToolSpec {
        name: "imports",
        description: "Outbound resolved imports for a file (external/unresolved omitted)",
        params: &[FILE_PARAM, LIMIT_PARAM],
        compact: false,
    },
    ToolSpec {
        name: "impact",
        description: "Files calling <file> or git diff (diff=true): 1 row/file, sites=true, edges/depth, or affected tests",
        params: &[
            p_str!("file", false, "Indexed repo-relative file path (omit when diff=true)"),
            p_bool!("diff", "Analyze git diff instead of a single file"),
            p_bool!("staged", "Analyze staged git diff (requires diff=true)"),
            p_str!("base", false, "Base git ref for branch/PR diff (e.g. origin/main; requires diff=true, not with staged)"),
            p_str!("symbol", false, "Restrict impact to one resolved symbol in file (narrower than the whole file)"),
            p_bool!("sites", "List all call sites"),
            DEPTH_PARAM,
            p_str!("edges", false, "Edges: calls,imports,inherits,all (default calls,imports,inherits)"),
            p_bool!("co_change", "Append git co-change pairs from commit history"),
            p_bool!("split_tests", "Partition rows into production: and tests: sections"),
            LIMIT_PARAM,
        ],
        compact: true,
    },
    ToolSpec {
        name: "unresolved",
        description: "Unresolved edge sites: per-file counts (default) or names=true file:line rows; internal=true keeps only names present in the index",
        params: &[
            p_bool!("names", "List unresolved edge sites with file:line instead of per-file counts"),
            p_bool!("internal", "Only show names that exist in the index (resolver gaps)"),
            p_str!("path", false, "Restrict to a repo-relative file or directory prefix"),
            LIMIT_PARAM,
        ],
        compact: false,
    },
    ToolSpec {
        name: "symbols",
        description: "Symbols in an indexed file or directory path (not a symbol name), ordered by line; outline=true adds signatures",
        params: &[
            p_str!("file", true, "Repo-relative file or directory path"),
            p_bool!("outline", "Append one-line signature"),
            LIMIT_PARAM,
        ],
        compact: true,
    },
    ToolSpec {
        name: "reuse",
        description: "Detect duplicates, suggest reuse; paths scopes scan, limit=0 count-only, judge=true arbitrates gray-band",
        params: &[
            p_str_arr!("paths", "Files/symbols (default: all)"),
            p_int!("limit", 0, Some(100), false, "Max results; 0 = count-only (default 10)"),
            p_str!("min_confidence", false, "Min: low, provisional, medium, high (default low)"),
            p_bool!("explain", "Add detector/reason codes"),
            p_bool!("show_suppressed", "Include allowlisted + count"),
            p_bool!("judge", "Arbitrate gray-zone via eg-judge"),
        ],
        compact: true,
    },
    ToolSpec {
        name: "search",
        description: "Symbol search: bm25 + caller-ranked interface cards",
        params: &[
            p_str!("terms", true, "Space-separated terms (splits camel/snake_case)"),
            LIMIT_PARAM,
            p_int!("max_bytes", 128, Some(32768), false, "Max output bytes (clamped 128..=32768)"),
        ],
        compact: true,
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
        ],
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
            p_int!("max_bytes", 128, Some(32768), false, "Max output bytes (clamped 128..=32768)"),
            p_bool!("stale", "Only notes with [stale-ref] ([modified-ref] or [broken-ref])"),
        ],
        compact: true,
    },
    ToolSpec {
        name: "mem_touch",
        description: "Refresh anchored_at (last verified) on active revision without revision churn",
        params: &[
            KEY_PARAM,
            p_bool!("global", "Touch in global store"),
        ],
        compact: true,
    },
    ToolSpec {
        name: "mem_get",
        description: "Get current memory note for exact key plus revision count",
        params: &[
            KEY_PARAM,
            p_bool!("global", "Fetch from global store"),
            p_bool!("include_superseded", "Include latest superseded/retired revision if no active revision"),
        ],
        compact: false,
    },
];
