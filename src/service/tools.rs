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
    description: "Max results (default 50)",
};

const DEPTH_PARAM: ParamSpec = ParamSpec {
    name: "depth",
    kind: ParamKind::Int {
        min: 1,
        max: Some(crate::query::MAX_DEPTH as i64),
    },
    required: false,
    description: "Transitive depth (default 1)",
};

const NAME_PARAM: ParamSpec = ParamSpec {
    name: "name",
    kind: ParamKind::Str,
    required: true,
    description: "Symbol name or qualname",
};

const FILE_PARAM: ParamSpec = ParamSpec {
    name: "file",
    kind: ParamKind::Str,
    required: true,
    description: "Repo-relative indexed file path",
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
        description: "Index repo into .engram/index.db (atomic replacement)",
        params: &[
            p_bool!("force", "Re-extract all files and bypass parse-error abort"),
            ParamSpec {
                name: "max_parse_error_rate",
                kind: ParamKind::Float { min: 0.0, max: 1.0 },
                required: false,
                description: "Abort above this parse-error file fraction (default 0.05)",
            },
        ],
        core: true,
        compact: true,
    },
    ToolSpec {
        name: "callers",
        description: "Who calls this symbol (name, qualname, or path:line — not a file path or search terms); use depth for transitive callers",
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
        description: "Shortest call path between two symbols (path:line hops over resolved edges; dynamic dispatch may hide paths)",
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
        description: "Symbol context (name, qualname, or path:line — not a file path): definition, signature, callers, callees; limit bounds per-section rows",
        params: &[
            NAME_PARAM,
            p_int!("limit", 1, Some(50), false, "Rows per section (default 10)"),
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
        description: "Files calling into <file> (one row per file with site count; sites=true lists all sites; edges/depth extend closure)",
        params: &[
            FILE_PARAM,
            p_bool!("sites", "List every call site"),
            DEPTH_PARAM,
            p_str!("edges", false, "Edge kinds: calls,imports,inherits,all (default calls,imports,inherits)"),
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
        description: "Detect duplicate helpers and suggest canonical reuse; pass paths for focused scans, limit=0 for count-only, judge=true for gray-band arbitration",
        params: &[
            p_str_arr!("paths", "Files or symbols to scan (default: entire index)"),
            p_int!("limit", 0, Some(100), false, "Max candidates; 0 = count-only (default 10)"),
            p_bool!("deep_callee", "Include second-hop callees (weight 0.5)"),
            p_str!("min_confidence", false, "Min confidence: low, provisional, medium, high (default low)"),
            p_str!("propose", false, "Propose a signature before writing; paths not allowed"),
            p_str_arr!("callees", "Proposed callee names (with propose)"),
            p_bool!("explain", "Append detector and reason codes"),
            p_bool!("show_suppressed", "Include allowlisted candidates and suppressed count"),
            p_str_arr!("coverage", "Opt-in detectors: class, unresolved, tests"),
            p_bool!("judge", "Arbitrate gray-zone candidates with eg-judge"),
        ],
        core: true,
        compact: true,
    },
    ToolSpec {
        name: "search",
        description: "Symbol search: bm25 and caller-ranked interface cards",
        params: &[
            p_str!("terms", true, "Space-separated terms (camelCase/snake_case split)"),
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
        description: "Persist memory note (agent-authored prose, never source dumps); identical content is no-op, different opens new revision",
        params: &[
            p_str!("key", true, "Stable key (<= 200 chars, no control chars)"),
            p_str!("body", true, "Note prose (<= 8192 bytes)"),
            p_str!("kind", true, "Kind: decision, gotcha, fact, task, procedure"),
            p_str!("tags", false, "Space-separated lowercase tags (<= 16 x 32 chars)"),
            p_str!("refs", false, "Space-separated qualnames/repo-relative paths (durable rejects .tmp/, .gitignore, external without confirm=true)"),
            p_str!("scope", false, "durable (default, never expires) or session (expires after ttl, default 7d)"),
            p_int!("ttl", 1, None, false, "Session TTL in seconds; only with scope=session (default 604800 = 7d)"),
            p_str!("supersedes", false, "Key this note replaces (unknown target = exit 1)"),
            p_bool!("global", "Write to global store (~/.engram/memory.db)"),
            p_bool!("touch", "Refresh created_at and re-assert TTL (expires_at) on matching content_hash"),
            p_bool!("confirm", "Required for reuse-allow/ writes and durable ref hygiene overrides"),
            p_int!("expected_rev", 1, None, false, "Succeed only if active revision matches"),
        ],
        core: true,
        compact: true,
    },
    ToolSpec {
        name: "mem_query",
        description: "Rank current memory notes for terms (mutually exclusive with all=true); filter with ref/kind/scope/since/until",
        params: &[
            p_str!("terms", false, "Space-separated terms (mutually exclusive with all)"),
            p_bool!("all", "List current notes by recency instead of ranking"),
            p_str!("ref", false, "Filter by referenced path or symbol"),
            p_str!("kind", false, "Filter by kind: decision, gotcha, fact, task, procedure"),
            p_str!("scope", false, "Filter by scope: durable or session"),
            p_int!("limit", 1, Some(100), false, "Max results (default 10)"),
            p_bool!("include_superseded", "With all=true, include superseded revisions ([superseded])"),
            p_bool!("global", "Search global store only (default: local and global)"),
            p_str!("since", false, "Lower bound on created_at: YYYY-MM-DD, YYYY-MM-DDTHH:MM:SSZ, or @unix-seconds"),
            p_str!("until", false, "Exclusive upper bound on created_at: YYYY-MM-DD, YYYY-MM-DDTHH:MM:SSZ, or @unix-seconds"),
            p_bool!("local", "Search local store only (mutually exclusive with global)"),
            p_bool!("explain", "Add causal why: line per ranked note"),
            p_bool!("legacy", "Use legacy ASCII index (diagnostic)"),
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
