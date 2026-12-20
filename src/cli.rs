//! clap definitions and help texts. Impact direction semantics are stated in
//! the help: impact = "files that call into <file>".

use clap::{Parser, Subcommand};

#[derive(Parser)]
#[command(
    name = "eg",
    version,
    about = "Local code knowledge index: who calls this, what does this call, what is impacted by this file.",
    long_about = "eg indexes a repository's symbols and call/inheritance edges into a local\nSQLite index. It is consultative only: no hooks, no daemon, no network,\nno writes outside .engram/."
)]
pub struct Cli {
    /// Repository root (default: nearest git root ancestor of cwd).
    /// Global: valid before or after the subcommand.
    #[arg(long, global = true)]
    pub root: Option<std::path::PathBuf>,

    /// Disable the usage journal for this invocation.
    #[arg(long, global = true)]
    pub no_journal: bool,

    #[command(subcommand)]
    pub cmd: Cmd,
}

#[derive(Debug, Subcommand)]
pub enum Cmd {
    /// Index the repository into .engram/index.db (full atomic replacement)
    Build {
        /// Re-extract everything (disable the unchanged-file fast path) and
        /// bypass the parse-error abort
        #[arg(long)]
        force: bool,
        /// Abort when this fraction of files fails to parse (default 5%)
        #[arg(long, default_value_t = crate::query::DEFAULT_MAX_PARSE_ERROR_RATE)]
        max_parse_error_rate: f64,
        /// Pre-compute semantic symbol embeddings after indexing
        #[arg(long)]
        embed: bool,
    },
    /// Who calls this symbol
    Callers {
        /// Symbol name or dotted qualname (Class.method form disambiguates)
        name: String,
        /// Maximum results shown (default 50, max 10000)
        #[arg(long, default_value_t = crate::query::DEFAULT_LIMIT)]
        limit: usize,
        /// Transitive depth for the caller closure (default 1 = direct callers)
        #[arg(long, default_value_t = crate::query::DEFAULT_DEPTH)]
        depth: usize,
    },
    /// What does this symbol call
    Callees {
        /// Symbol name or dotted qualname (Class.method form disambiguates)
        name: String,
        /// Maximum results shown (default 50, max 10000)
        #[arg(long, default_value_t = crate::query::DEFAULT_LIMIT)]
        limit: usize,
        /// Transitive depth for the call closure (default 1 = direct callees)
        #[arg(long, default_value_t = crate::query::DEFAULT_DEPTH)]
        depth: usize,
    },
    /// One-call symbol context: definition + signature, direct callers, and
    /// direct callees. Resolved static edges plus tagged ambiguous candidates.
    Context {
        /// One or more symbol names or dotted qualnames (max 20)
        #[arg(required = true, num_args = 1..)]
        names: Vec<String>,
        /// Maximum callers and callees shown per section (default 10, max 50)
        #[arg(long, default_value_t = crate::query::DEFAULT_CONTEXT_LIMIT)]
        limit: usize,
        /// Include the symbol's source body from disk (bounded by --max-lines)
        #[arg(long)]
        body: bool,
        /// Maximum source lines shown when --body is set (default 80, clamped 1..=200)
        #[arg(long, default_value_t = crate::query::DEFAULT_BODY_MAX_LINES)]
        max_lines: usize,
        /// Maximum output bytes (clamped to 128..=32768)
        #[arg(long)]
        max_bytes: Option<usize>,
        /// Ego-graph neighborhood hops (1 or 2)
        #[arg(long, default_value_t = 1)]
        hops: usize,
    },
    /// What does this file import (outbound resolved imports)
    Imports {
        /// Repo-relative path of the indexed file
        file: String,
        /// Maximum results shown (default 50, max 10000)
        #[arg(long, default_value_t = crate::query::DEFAULT_LIMIT)]
        limit: usize,
    },
    /// Files that call into <file> or --symbol (impact direction: callers)
    Impact {
        /// Repo-relative path of the indexed file (optional with --diff or --symbol)
        #[arg(required_unless_present_any = ["diff", "symbol"])]
        file: Option<String>,
        /// Analyze git diff instead of a single file
        #[arg(long, conflicts_with = "file")]
        diff: bool,
        /// Analyze staged git diff (requires --diff)
        #[arg(long, requires = "diff")]
        staged: bool,
        /// Analyze branch/PR diff against base git ref (requires --diff, conflicts with --staged)
        #[arg(
            long,
            requires = "diff",
            conflicts_with = "staged",
            conflicts_with = "file"
        )]
        base: Option<String>,
        /// Restrict impact to one symbol (optional <file> narrows lookup; not with --diff)
        #[arg(long, conflicts_with = "diff")]
        symbol: Option<String>,
        /// Show every call-site pointer instead of one row per caller file
        #[arg(long)]
        sites: bool,
        /// Transitive depth (default 1; max 10)
        #[arg(long, default_value_t = crate::query::DEFAULT_DEPTH)]
        depth: usize,
        /// Edge kinds: calls,imports,inherits,all (default calls,imports,inherits)
        #[arg(long, default_value = crate::query::DEFAULT_IMPACT_EDGES)]
        edges: String,
        /// Include git co-change pairs from commit history
        #[arg(long)]
        co_change: bool,
        /// Split rows into production: and tests: sections (by symbols.is_test)
        #[arg(long)]
        split_tests: bool,
        /// Maximum results shown (default 50, max 10000)
        #[arg(long, default_value_t = crate::query::DEFAULT_LIMIT)]
        limit: usize,
    },
    /// Per-file unresolved-callee counts (where eg could not resolve calls)
    Unresolved {
        /// List unresolved edge sites with file:line instead of per-file counts
        #[arg(long)]
        names: bool,
        /// Only show names that exist in the index (resolver gaps)
        #[arg(long)]
        internal: bool,
        /// Restrict to a repo-relative file or directory prefix
        #[arg(long)]
        path: Option<String>,
        /// How many rows/files to show (default 50, max 10000)
        #[arg(long, default_value_t = crate::query::DEFAULT_LIMIT)]
        limit: usize,
    },
    /// Symbols of one indexed file, ordered by line (or PPR-ranked map with --ranked)
    Symbols {
        /// Repo-relative path of the indexed file or directory
        file: String,
        /// Append the one-line signature column
        #[arg(long)]
        outline: bool,
        /// Rank directory/repo symbols by PageRank/PPR under a token budget
        #[arg(long)]
        ranked: bool,
        /// Seed PPR ranking from git diff (implies --ranked)
        #[arg(long)]
        diff: bool,
        /// Seed PPR ranking from space-separated terms or paths (implies --ranked)
        #[arg(long)]
        seed: Option<String>,
        /// Token budget for --ranked map (default 1200, clamped 128..=8192)
        #[arg(long)]
        max_tokens: Option<usize>,
        /// Maximum results shown (default 50, max 10000)
        #[arg(long, default_value_t = crate::query::DEFAULT_LIMIT)]
        limit: usize,
    },
    /// Anti-reinvention candidates: detect duplicate helpers and suggest canonical reuse
    Reuse {
        /// Target file paths or symbol names to inspect for reuse candidates
        #[arg(required = false)]
        paths: Vec<String>,
        /// Scan the entire repository instead of scoping to git diff
        #[arg(long)]
        all: bool,
        /// Maximum candidates shown (default 10, range 0..=100)
        #[arg(long, default_value_t = crate::query::DEFAULT_REUSE_LIMIT)]
        limit: usize,
        /// Minimum confidence to show: low, provisional, medium, or high
        #[arg(
            long,
            default_value = "medium",
            value_parser = ["low", "provisional", "medium", "high"]
        )]
        min_confidence: String,
        /// Append detector and reason codes to each candidate
        #[arg(long)]
        explain: bool,
        /// Include allowlisted candidates and report the suppressed count
        #[arg(long)]
        show_suppressed: bool,
        /// Run Layer 2 semantic clone detection and gray-zone arbitration via the in-process judge (--features judge)
        #[arg(long)]
        deep: bool,
    },
    /// Symbol-level search: bm25-ranked FTS5 over identifier tokens with interface cards
    Search {
        /// Space-separated terms; camelCase/snake_case are split and matched
        terms: String,
        /// Maximum results shown (default 50, max 10000)
        #[arg(long, default_value_t = crate::query::DEFAULT_LIMIT)]
        limit: usize,
        /// Maximum output bytes (clamped to 128..=32768)
        #[arg(long)]
        max_bytes: Option<usize>,
        /// Force hybrid semantic+FTS5 RRF search (auto-activates on 0 lexical hits)
        #[arg(long)]
        semantic: bool,
    },
    /// Architectural & slimming network analysis: cycles + FAS, coupling, crossing hotspots, and slimming
    Arch {
        /// Section focus: all, cycles, coupling, drspaces, or slim
        #[arg(
            long,
            default_value = "all",
            value_parser = ["all", "cycles", "coupling", "drspaces", "slim"]
        )]
        focus: String,
        /// Restrict analysis to a repo-relative file or directory prefix
        #[arg(long)]
        path: Option<String>,
        /// Evaluate git diff changes against architectural invariants
        #[arg(long, conflicts_with = "path")]
        diff: bool,
        /// Analyze staged git diff (requires --diff)
        #[arg(long, requires = "diff")]
        staged: bool,
        /// Analyze branch/PR diff against base git ref (requires --diff, conflicts with --staged)
        #[arg(long, requires = "diff", conflicts_with = "staged")]
        base: Option<String>,
        /// Granularity for cycle detection: package (default) or file
        #[arg(
            long,
            default_value = "package",
            value_parser = ["package", "file"]
        )]
        level: String,
        /// Maximum items per section (default 10)
        #[arg(long, default_value_t = 10)]
        limit: usize,
        /// Maximum output bytes (default 4096, clamped 256..=32768)
        #[arg(long, default_value_t = crate::query::DEFAULT_ARCH_MAX_BYTES)]
        max_bytes: usize,
    },
    /// Index totals: files, symbols, edges, parse errors, sizes
    Stats {
        /// Restrict counts to a repo-relative file or directory prefix
        #[arg(long)]
        path: Option<String>,
    },
    /// Inspect index health (integrity, versions, staleness, orphans)
    Doctor {
        /// Reset the derived .engram state: index, journals, locks, and orphan
        /// files. The project-memory store (.engram/memory.db) is primary data
        /// and is kept — export it with eg mem export if you want a copy.
        #[arg(long)]
        invalidate: bool,
    },
    /// Summarize the usage journal: calls, errors, latency, empty/stale rates.
    Usage {
        /// Show the empty-result split, capped-result count, and percentages
        /// from existing journal fields
        #[arg(long)]
        quality: bool,

        /// Aggregate telemetry globally across all repositories (~/.engram/usage.log)
        #[arg(long)]
        global: bool,
    },
    /// Export session-scoped telemetry (calls, reliability, latency, tokens
    /// saved) from the usage journal for host sidebars and status lines
    Session {
        /// Emit the machine-readable `engram.session/2` JSON document
        #[arg(long)]
        json: bool,

        /// Only journal lines at or after this Unix timestamp (seconds)
        #[arg(long)]
        since: Option<i64>,

        /// Also report the preceding window of equal length (needs --since)
        #[arg(long, requires = "since")]
        compare: bool,

        /// Only journal lines tagged with this session id
        #[arg(long)]
        session: Option<String>,

        /// Only journal lines from this agent (for example `claude-code`)
        #[arg(long)]
        agent: Option<String>,

        /// Aggregation window (`session|1h|24h|7d|30d`)
        #[arg(long, value_name = "WINDOW")]
        window: Option<String>,

        /// Emit only `{schema, engram_version, generated_at, engine}` for fast refresh
        #[arg(long)]
        engine_only: bool,

        /// Emit `{schema, engram_version, generated_at, arch, reuse}` for lazy Engine deep cards
        #[arg(long)]
        engine_deep: bool,
    },
    /// Project memory: agent-authored notes persisted in .engram/memory.db
    /// (write/query/touch/get/delete/export/import). Notes are
    /// candidates, never proof.
    Mem {
        #[command(subcommand)]
        action: MemAction,
    },
    /// Run the MCP stdio server (newline-delimited JSON-RPC 2.0)
    Mcp {
        /// Expose only the 10 essential agent tools (build, context, callers, impact, search, symbols, reuse, mem_query, mem_write, mem_get)
        #[arg(long)]
        compact: bool,
    },
    /// Launch interactive terminal Story dashboard (Recap, Replay, Memory, Health)
    Dashboard {
        /// Scope dashboard telemetry exclusively to current repository (.engram/)
        #[arg(long)]
        local: bool,
        /// Auto-refresh interval in milliseconds (default: 5000, 0 disables)
        #[arg(long, default_value_t = 5000)]
        refresh_ms: u64,
        /// Disable ANSI colors in the terminal UI
        #[arg(long)]
        no_color: bool,
        /// Print session recap once to stdout without opening the interactive UI
        #[arg(long)]
        recap: bool,
        /// UI language (en or vi; overrides $ENGRAM_LANG and locale)
        #[arg(long)]
        lang: Option<String>,
        /// Color theme override (dark or light; auto-detected when omitted)
        #[arg(long)]
        theme: Option<String>,
    },
}

mod mem;
pub use mem::MemAction;
