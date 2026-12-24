//! CLI subcommand definitions for `eg mem`.

use clap::Subcommand;

#[derive(Debug, Subcommand)]
pub enum MemAction {
    /// Persist a note (agent-authored prose; identical content under the same
    /// key is a no-op, different content updates the revision)
    Write {
        /// Stable identity for the note (<= 200 chars, no control characters)
        key: String,
        /// Note body, agent-authored prose (<= 8192 bytes)
        #[arg(long)]
        body: String,
        /// One of: decision, gotcha, fact, procedure, directive
        #[arg(long)]
        kind: String,
        /// Whitespace-separated lowercase tags (<= 16 x 32 chars). Accepts
        /// several values or a repeated flag.
        #[arg(long, num_args = 1..)]
        tags: Vec<String>,
        /// Space- or comma-separated qualnames / repo paths the note is about
        /// (<= 16 x 256 chars). Accepts several values or a repeated flag.
        #[arg(long, num_args = 1..)]
        refs: Vec<String>,
        /// Persist to the cross-project global memory store (~/.engram/memory.db)
        #[arg(long)]
        global: bool,
        /// Confirm an allowlist write (`reuse-allow/...`) or override ref hygiene checks
        #[arg(long)]
        confirm: bool,
    },
    /// Rank notes for the terms (bm25 + ref-token overlap + recency)
    Query {
        /// Space-separated terms (mutually exclusive with --all)
        terms: Vec<String>,
        /// List notes by recency instead of ranking
        #[arg(long)]
        all: bool,
        /// Restrict search to notes referencing this path or symbol
        #[arg(long = "ref")]
        reference: Option<String>,
        /// Restrict to one kind: decision, gotcha, fact, procedure, directive
        #[arg(long)]
        kind: Option<String>,
        /// Maximum results shown (default 5, max 100)
        #[arg(long, default_value_t = crate::memory::DEFAULT_MEM_LIMIT)]
        limit: usize,
        /// Restrict search exclusively to the global store (~/.engram/memory.db)
        #[arg(long)]
        global: bool,
        /// Restrict to the project store only (default searches local and global)
        #[arg(long)]
        local: bool,
        /// Maximum output bytes for rendered notes (clamped to 128..=32768)
        #[arg(long)]
        max_bytes: Option<usize>,
        /// Render compact single-line cards
        #[arg(long)]
        compact: bool,
        /// Only return notes with [stale-ref] (broken or modified local refs)
        #[arg(long)]
        stale: bool,
    },
    /// Refresh anchored_at (last verified) without revision churn
    Touch {
        /// The note's stable identity
        key: String,
        /// Touch in the cross-project global memory store (~/.engram/memory.db)
        #[arg(long)]
        global: bool,
    },
    /// Show the note for one exact key plus its revision count
    Get {
        /// The note's stable identity
        key: String,
        /// Fetch from the cross-project global memory store (~/.engram/memory.db)
        #[arg(long)]
        global: bool,
    },
    /// Hard-delete one key
    Delete {
        /// The note's stable identity
        key: String,
        /// Delete from the cross-project global memory store (~/.engram/memory.db)
        #[arg(long)]
        global: bool,
    },
    /// Write notes to stdout as JSONL; the caveat goes to stderr so
    /// pipelines parse stdout
    Export {
        /// Export from the cross-project global memory store (~/.engram/memory.db)
        #[arg(long)]
        global: bool,
    },
    /// Restore notes from a JSONL export (use '-' for stdin).
    /// Conflicting keys are skipped unless --force overwrites them.
    Import {
        /// Input file path, or '-' to read stdin
        path: String,
        /// Overwrite a key whose local content differs (default: reject and skip)
        #[arg(long)]
        force: bool,
        /// Import into the cross-project global memory store (~/.engram/memory.db)
        #[arg(long)]
        global: bool,
    },
}
