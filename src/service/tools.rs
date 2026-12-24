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
    /// Advertised in `eg mcp --compact` schemas. Optional knobs off the core
    /// agent route stay accepted but hidden to keep the compact payload small.
    pub compact: bool,
}

/// Mark an optional param hidden from the compact schema (still accepted).
const fn hidden(mut p: ParamSpec) -> ParamSpec {
    p.compact = false;
    p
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
    description: "Max rows (50)",
    compact: true,
};

const DEPTH_PARAM: ParamSpec = ParamSpec {
    name: "depth",
    kind: ParamKind::Int {
        min: 1,
        max: Some(crate::query::MAX_DEPTH as i64),
    },
    required: false,
    description: "Depth (default 1)",
    compact: true,
};

const NAME_PARAM: ParamSpec = ParamSpec {
    name: "name",
    kind: ParamKind::Str,
    required: true,
    description: "Symbol or qualname",
    compact: true,
};

const FILE_PARAM: ParamSpec = ParamSpec {
    name: "file",
    kind: ParamKind::Str,
    required: true,
    description: "Indexed file path",
    compact: true,
};

const KEY_PARAM: ParamSpec = ParamSpec {
    name: "key",
    kind: ParamKind::Str,
    required: true,
    description: "Note key",
    compact: true,
};

macro_rules! p_str {
    ($name:literal, $req:literal, $desc:literal) => {
        ParamSpec {
            name: $name,
            kind: ParamKind::Str,
            required: $req,
            description: $desc,
            compact: true,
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
            compact: true,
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
            compact: true,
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
            compact: true,
        }
    };
}

pub const TOOL_SPECS: &[ToolSpec] = &[
    ToolSpec {
        name: "build",
        description: "Index repo (atomic)",
        params: &[
            p_bool!("force", "Re-extract all"),
            ParamSpec {
                name: "max_parse_error_rate",
                kind: ParamKind::Float { min: 0.0, max: 1.0 },
                required: false,
                description: "Abort above rate (0.05)",
                compact: false,
            },
            p_bool!("embed", "Pre-embed eligible symbols after indexing"),
        ],
        compact: true,
    },
    ToolSpec {
        name: "callers",
        description: "Callers of symbol (name/qualname/path:line, not a file); depth for transitive",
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
        description: "Symbol context: def, sig, body, callers, callees; batch via names[]",
        params: &[
            p_str!("name", false, "Symbol/qualname/path:line (omit with names)"),
            p_str_arr!("names", "Batch 1..=20 of name/path:line (not with name)"),
            p_int!("limit", 1, Some(50), false, "Rows/section (10)"),
            p_bool!("body", "Include body"),
            p_int!(
                "max_lines",
                1,
                Some(crate::query::MAX_BODY_LINES as i64),
                false,
                "Body lines, body=true (80)"
            ),
            hidden(p_int!("max_bytes", 128, Some(32768), false, "Byte cap (128..=32768)")),
            p_int!("hops", 1, Some(2), false, "Ego-graph hops (1..=2)"),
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
        description: "Callers of <file> or of symbol; diff=true for git diff; split_tests sections",
        params: &[
            p_str!("file", false, "Indexed path (omit with diff or symbol)"),
            p_bool!("diff", "Git diff mode (not with file)"),
            hidden(p_bool!("staged", "Staged diff (with diff)")),
            hidden(p_str!("base", false, "Base ref for diff (not staged)")),
            p_str!("symbol", false, "One resolved symbol (optional file narrows lookup)"),
            p_bool!("sites", "All call sites"),
            DEPTH_PARAM,
            p_str!("edges", false, "Edges: calls,imports,inherits,all"),
            p_bool!("co_change", "Append git co-change pairs"),
            p_bool!("split_tests", "Partition rows into production:/tests:"),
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
        description: "Symbols in a file/directory by line; ranked=PPR architectural map",
        params: &[
            p_str!("file", true, "File or directory path"),
            p_bool!("outline", "Add signatures"),
            p_bool!("ranked", "Rank by PageRank/PPR map"),
            p_bool!("diff", "Seed PPR from git diff"),
            p_str!("seed", false, "Seed terms/paths for PPR"),
            hidden(p_int!(
                "max_tokens",
                128,
                Some(crate::query::MAX_MAP_TOKENS as i64),
                false,
                "Token budget (1200)"
            )),
            LIMIT_PARAM,
        ],
        compact: true,
    },
    ToolSpec {
        name: "reuse",
        description: "Scan for duplicate logic. Verify a matching helper in source and call it. limit=0 counts; deep enables semantic checks.",
        params: &[
            p_str_arr!("paths", "Paths (default git diff)"),
            p_bool!("all", "Scan entire repo instead of git diff"),
            p_int!("limit", 0, Some(100), false, "Max results; 0=count-only"),
            p_str!(
                "min_confidence",
                false,
                "low,provisional,medium,high (medium)"
            ),
            hidden(p_bool!("explain", "Add reason codes")),
            hidden(p_bool!("show_suppressed", "Include allowlisted")),
            p_bool!("deep", "Semantic clones + gray-zone arbitration"),
        ],
        compact: true,
    },
    ToolSpec {
        name: "search",
        description: "Symbol search (pass 'terms', not 'query'; pass 'root' in worktrees)",
        params: &[
            p_str!("terms", true, "Terms (splits camel/snake_case)"),
            LIMIT_PARAM,
            hidden(p_int!("max_bytes", 128, Some(32768), false, "Byte cap (128..=32768)")),
            p_bool!("semantic", "Force hybrid semantic+FTS5 RRF search"),
        ],
        compact: true,
    },
    ToolSpec {
        name: "arch",
        description: "Architectural & slimming network analysis (cycles+FAS, DRSpaces hotspots, coupling, slim)",
        params: &[
            p_str!(
                "focus",
                false,
                "all, cycles, coupling, drspaces, slim (all)"
            ),
            p_str!("path", false, "Repo-relative file or directory prefix"),
            p_bool!("diff", "Evaluate git diff against architectural invariants"),
            p_bool!("staged", "Analyze staged diff (requires diff=true)"),
            p_str!("base", false, "Base git ref for diff (requires diff=true)"),
            p_str!("level", false, "Cycle granularity: package or file (package)"),
            p_int!("limit", 1, Some(100), false, "Max items per section (10)"),
            p_int!(
                "max_bytes",
                256,
                Some(crate::query::MAX_ARCH_MAX_BYTES as i64),
                false,
                "Byte cap (4096)"
            ),
        ],
        compact: false,
    },
    ToolSpec {
        name: "mem_write",
        description: "Save memory note (prose); same content=no-op, change=new rev",
        params: &[
            p_str!("key", true, "Key (<=200 chars, no control chars)"),
            p_str!("body", true, "Note prose (<=8192 bytes)"),
            p_str!(
                "kind",
                true,
                "decision, gotcha, fact, procedure, directive"
            ),
            p_str!("tags", false, "Space-sep lowercase tags"),
            p_str!("refs", false, "Space/comma-sep paths/symbols"),
            p_bool!("global", "Write to global store"),
            p_bool!("confirm", "Required for reuse-allow/override refs"),
        ],
        compact: true,
    },
    ToolSpec {
        name: "mem_query",
        description: "Rank memory notes by terms. Copy the full value after key= for follow-up calls. Use terms or all=true.",
        params: &[
            p_str!("terms", false, "Terms (not with all)"),
            p_bool!("all", "List by recency, not rank"),
            hidden(p_str!("ref", false, "Filter by path or symbol")),
            hidden(p_str!(
                "kind",
                false,
                "decision, gotcha, fact, procedure, directive"
            )),
            p_int!("limit", 1, Some(100), false, "Max rows (default 5)"),
            p_bool!("global", "Global only (default both)"),
            hidden(p_bool!("local", "Local only (not with global)")),
            p_int!("max_bytes", 128, Some(32768), false, "Byte cap (128..=32768)"),
            p_bool!("compact", "Compact single-line cards"),
            hidden(p_bool!("stale", "Only notes with [stale-ref]")),
        ],
        compact: true,
    },
    ToolSpec {
        name: "mem_touch",
        description: "Refresh anchored_at without revision churn",
        params: &[
            KEY_PARAM,
            p_bool!("global", "Touch in global store"),
        ],
        compact: false,
    },
    ToolSpec {
        name: "mem_get",
        description: "Get memory note for exact key plus revision count",
        params: &[
            KEY_PARAM,
            p_bool!("global", "Fetch from global store"),
        ],
        compact: true,
    },
];
