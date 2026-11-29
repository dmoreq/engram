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

#[derive(Subcommand)]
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
        /// Symbol name or dotted qualname
        name: String,
        /// Maximum callers and callees shown per section (default 10, max 50)
        #[arg(long, default_value_t = crate::query::DEFAULT_CONTEXT_LIMIT)]
        limit: usize,
        /// Include the symbol's source body from disk (bounded by --max-lines)
        #[arg(long)]
        body: bool,
        /// Maximum source lines shown when --body is set (default 80, clamped 1..=200)
        #[arg(long, default_value_t = crate::query::DEFAULT_BODY_MAX_LINES)]
        max_lines: usize,
    },
    /// What does this file import (outbound resolved imports)
    Imports {
        /// Repo-relative path of the indexed file
        file: String,
        /// Maximum results shown (default 50, max 10000)
        #[arg(long, default_value_t = crate::query::DEFAULT_LIMIT)]
        limit: usize,
    },
    /// Shortest call path between two symbols via resolved call edges.
    /// Resolved static edges only — dynamic dispatch may hide paths.
    /// A reverse question is the same query with swapped arguments.
    Path {
        /// Symbol the path starts from (bare name or dotted qualname)
        from: String,
        /// Symbol the path must reach (bare name or dotted qualname)
        to: String,
        /// Maximum hops to search (default 10, max 10)
        #[arg(long, default_value_t = crate::query::DEFAULT_PATH_DEPTH)]
        depth: usize,
    },
    /// Files that call into <file> (impact direction: callers of the file)
    Impact {
        /// Repo-relative path of the indexed file
        #[arg(required_unless_present = "diff")]
        file: Option<String>,
        /// Analyze git diff instead of a single file
        #[arg(long, conflicts_with = "file")]
        diff: bool,
        /// Analyze staged git diff (requires --diff)
        #[arg(long, requires = "diff")]
        staged: bool,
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
        /// Maximum results shown (default 50, max 10000)
        #[arg(long, default_value_t = crate::query::DEFAULT_LIMIT)]
        limit: usize,
    },
    /// Per-file unresolved-callee counts (where eg could not resolve calls)
    Unresolved {
        /// List unresolved edge sites with file:line instead of per-file counts
        #[arg(long)]
        names: bool,
        /// Restrict to a repo-relative file or directory prefix
        #[arg(long)]
        path: Option<String>,
        /// How many rows/files to show (default 50, max 10000)
        #[arg(long, default_value_t = crate::query::DEFAULT_LIMIT)]
        limit: usize,
    },
    /// Symbols of one indexed file, ordered by line
    Symbols {
        /// Repo-relative path of the indexed file or directory
        file: String,
        /// Append the one-line signature column
        #[arg(long)]
        outline: bool,
        /// Maximum results shown (default 50, max 10000)
        #[arg(long, default_value_t = crate::query::DEFAULT_LIMIT)]
        limit: usize,
    },
    /// Anti-reinvention candidates: detect duplicate helpers and suggest canonical reuse
    Reuse {
        /// Target file paths or symbol names to inspect for reuse candidates
        #[arg(required = false)]
        paths: Vec<String>,
        /// Maximum candidates shown (default 10, range 0..=100)
        #[arg(long, default_value_t = crate::query::DEFAULT_REUSE_LIMIT)]
        limit: usize,
        /// Extend the callee footprint to second-hop callees (weight 0.5)
        #[arg(long)]
        deep_callee: bool,
        /// Minimum confidence to show: low, provisional, medium, or high
        #[arg(
            long,
            default_value = "low",
            value_parser = ["low", "provisional", "medium", "high"]
        )]
        min_confidence: String,
        /// Propose a signature before writing it; paths are not allowed
        #[arg(long)]
        propose: Option<String>,
        /// Proposed callee names, comma-separated, used with --propose
        #[arg(long, value_delimiter = ',')]
        callees: Vec<String>,
        /// Append detector and reason codes to each candidate
        #[arg(long)]
        explain: bool,
        /// Include allowlisted candidates and report the suppressed count
        #[arg(long)]
        show_suppressed: bool,
        /// Opt-in coverage detectors: class, unresolved, tests
        #[arg(long, value_delimiter = ',')]
        coverage: Vec<String>,
        /// Ask a local eg-judge binary to arbitrate gray-zone candidates
        #[arg(long)]
        judge: bool,
    },
    /// Symbol-level search: bm25-ranked FTS5 over identifier tokens with interface cards
    Search {
        /// Space-separated terms; camelCase/snake_case are split and matched
        terms: String,
        /// Maximum results shown (default 50, max 10000)
        #[arg(long, default_value_t = crate::query::DEFAULT_LIMIT)]
        limit: usize,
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
    /// Read-only health and effectiveness report from telemetry, index, and memory
    Audit {
        /// Emit one JSON document on stdout; diagnostics stay on stderr
        #[arg(long)]
        json: bool,

        /// Audit the machine-wide journal instead of the current repository
        #[arg(long, conflicts_with = "root")]
        global: bool,

        /// Evaluation window in days (1..=90)
        #[arg(long, default_value_t = 7)]
        days: u32,

        /// Baseline window immediately before the evaluation window (3..=90)
        #[arg(long, default_value_t = 7)]
        baseline_days: u32,

        /// Human output includes passing checks
        #[arg(long, conflicts_with = "json")]
        all_checks: bool,

        /// Human output shows repository paths instead of aliases
        #[arg(long, conflicts_with = "json")]
        reveal_paths: bool,

        /// Exit 1 when the report reaches this severity (warn or critical)
        #[arg(long)]
        fail_on: Option<String>,
    },
    /// Project memory: agent-authored notes persisted in .engram/memory.db
    /// (write/query/touch/get/delete/export/import/gc/reindex). Notes are
    /// candidates, never proof.
    #[command(alias = "memory")]
    Mem {
        #[command(subcommand)]
        action: MemAction,
    },
    /// Run the MCP stdio server (newline-delimited JSON-RPC 2.0)
    Mcp {
        /// Expose every tool instead of the core navigation set
        #[arg(long)]
        all_tools: bool,
        /// Expose only the 9 essential agent tools (build, context, callers, impact, path, search, reuse, mem_query, mem_write)
        #[arg(long, conflicts_with = "all_tools")]
        compact: bool,
    },
    /// Serve interactive telemetry, anti-reinvention, and memory dashboard
    Dashboard {
        /// Port to bind the local dashboard web server (default: 7890)
        #[arg(long, default_value_t = 7890)]
        port: u16,
        /// Host address to bind (default: 127.0.0.1)
        #[arg(long, default_value = "127.0.0.1")]
        host: String,
        /// Open dashboard in default web browser automatically
        #[arg(long)]
        open: bool,
        /// Scope dashboard telemetry exclusively to current repository (.engram/)
        #[arg(long)]
        local: bool,
        /// Deprecated alias: global is now the default mode across all repositories
        #[arg(long)]
        global: bool,
    },
    /// Stream live telemetry and query events in terminal (ANSI stream)
    Monitor {
        /// Filter live query events to specific repository name
        #[arg(long)]
        repo: Option<String>,
        /// Filter for critical errors only (exit code >= 3)
        #[arg(long)]
        errors_only: bool,
        /// Scope monitor stream exclusively to current repository (.engram/)
        #[arg(long)]
        local: bool,
    },
}

mod mem;
pub use mem::MemAction;
