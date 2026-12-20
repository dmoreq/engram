# Architecture: Code Index

The code index answers structural questions — who calls this, what does this
call, which files depend on this file — without running the program, a language
server, or a network call. This page describes how the index is built, stored,
queried, and invalidated.

```mermaid
flowchart LR
    W[walk.rs] --> P[parse.rs: Tree-sitter]
    P --> E[extract/: Symbols & Imports]
    E --> R[resolve.rs: Static Edges]
    R --> B[build.rs: Atomic Swap]
    B --> DB[(index.db)]
    DB --> S[service.rs: CLI & MCP]
```

```mermaid
erDiagram
    files ||--o{ symbols : contains
    files ||--o{ unresolved_calls : records
    symbols ||--o{ edges : src_or_dst
    symbols ||--o| symbol_embeddings : embeds
    files ||--o{ co_changes : pairs_with
```

```mermaid
stateDiagram-v2
    [*] --> Missing
    Missing --> Fresh: eg build
    Fresh --> Stale: source file edited
    Stale --> Rebuilding: eg build / EG_AUTO_BUILD
    Rebuilding --> Fresh: atomic rename swap
    Fresh --> CorruptOrSkew: PRAGMA user_version != 23
    CorruptOrSkew --> Fresh: eg build (clean replace)
```

## Storage

```mermaid
sequenceDiagram
    participant CLI as eg build
    participant Lock as .engram/build.lock
    participant Tmp as .engram/index.db.new
    participant DB as .engram/index.db

    CLI->>Lock: acquire exclusive flock
    CLI->>Tmp: parse + extract + bulk insert (SCHEMA_VERSION=23)
    CLI->>Tmp: create secondary indexes + fsync
    CLI->>DB: atomic rename swap
    CLI->>Lock: release flock
```

| Artifact | Location | Lifetime |
|---|---|---|
| Code index | `.engram/index.db` | Rebuilt by `eg build`; disposable |
| Build lock | `.engram/build.lock` | Held for the duration of one build |
| In-progress index | `.engram/index.db.new` | Renamed onto `index.db` on success |
| Git-ignore marker | `.engram/.gitignore` | Written once, content `*` |

Schema files live in [`schema/`](../../schema):

- [`schema/index.sql`](../../schema/index.sql) — tables, FTS virtual table, and
  the `user_version` contract.
- [`schema/indexes.sql`](../../schema/indexes.sql) — secondary indexes, created
  after the bulk insert so each index is sorted once.

Both are compiled into the binary with `include_str!`; the deployed database is
the only runtime artifact.

`PRAGMA user_version` is stamped with `SCHEMA_VERSION` at build time and
verified on every open. Older and newer databases both exit `5`: the index is
never migrated in place, because a rebuild is faster and cannot corrupt a
partially migrated tree.

## Build lifecycle

1. **Discover** (`src/walk.rs`) — enumerate Git-visible files, honour
   `.gitignore`/`.ignore`, skip `.engram/` by whole path segment,
   reject symlinked ancestors, and cap each file at 1 MiB.
2. **Hash** (`src/hash.rs`) — FNV-1a 64 over the file bytes, combined with size
   and nanosecond mtime to decide whether a file can be carried forward.
3. **Parse** (`src/parse.rs`) — Tree-sitter grammars for Python, JavaScript,
   TypeScript/TSX, Rust, HTML/SVG (`tree-sitter-html`), and CSS
   (`tree-sitter-css`). A parse error is recorded per file, not fatal.
4. **Extract** (`src/extract/walk/`) — symbols (module, class, function, method,
   trait, interface, and the web kinds `element`, `selector`, `style_var`),
   signatures capped at 160 characters, and call, import, inheritance, and
   cross-language web reference sites with their line numbers.
5. **Resolve** (`src/extract/resolve/`) — bind call sites and imports to
   extracted symbols using module/class scopes, aliases, Cargo workspace sibling-crate
   mapping (`rust_workspace.rs`), chained return-type propagation (`depth <= 4`),
   single-implementor trait dispatch, and import-scoped/workspace-unique
   unknown-receiver resolution. One destination yields `EXTRACTED`; several (or
   out-of-scope workspace-unique Rust receivers) yield `AMBIGUOUS`; none stays
   unresolved.
6. **PageRank & Insert** (`src/extract/resolve/pagerank.rs`, `src/db/inserts.rs`) —
   computes 15-iteration damped PageRank (`d = 0.85`) over resolved edges into
   `symbols.pagerank`, writes fixed-width batches inside one caller-owned
   transaction, then runs one FTS pass over the inserted symbols.
7. **Co-change mining** (`src/build/cochange.rs`, schema v13+) — when `HEAD`
   changed since `meta.co_change_head` (or on `--force`/fresh builds), mines the
   last 500 commits (`<= 20` files per commit) for indexed file pairs with
   `co_count >= 3` and `P(dst | src) >= 0.35`, and records per-file `files.churn`;
   carries forward existing `co_changes` rows when `HEAD` is unchanged.
8. **Publish** (`src/db.rs`) — create secondary indexes, write the meta
   manifest, fsync the new file, then rename it onto `index.db`. A concurrent
   reader sees the old database or the new one, never a partial file.

### Web stack (HTML, SVG, CSS)

Markup and stylesheets keep their file extension in the module identity, so
`index.html`, `index.css`, and `index.js` are three distinct modules.

- **Elements**: every `id` becomes an `element` symbol named `#id`; every class
  token in `class` becomes one named `.class`. Duplicate declarations in one
  file emit one symbol at the first line and a reference from every usage.
- **Selectors and style variables**: CSS `#id` / `.class` rules emit
  `selector` symbols; `--token` declarations and `@keyframes` names emit
  `style_var` symbols.
- **Imports**: `<script src>`, `<link rel="stylesheet|modulepreload">`, SVG
  `<img>/<object>/<use>` targets, CSS `@import`, and JS `import './x.css'` /
  `import './icon.svg'` become `imports` edges. External URLs (`https://`,
  `data:`, `#fragment`) and `.json` assets never do; a JSON import is a data
  asset, not an unresolved gap.
- **Inline blocks**: `<script>` and `<style>` bodies are parsed with the JS and
  CSS grammars at their real source line offset, so inline functions and calls
  carry the line numbers of the host HTML file.
- **Cross-language references**: JS `getElementById`, `querySelector`,
  `classList.*`, and `getPropertyValue`/`setProperty` resolve to HTML/SVG
  elements (falling back to CSS selectors), HTML `id`/`class` anchors resolve to
  CSS selectors, and CSS `var(--token)` / `animation` resolve to the custom
  property and `@keyframes` symbol. One target yields `EXTRACTED`; several stay
  `AMBIGUOUS`; none emits nothing, because JS can create elements dynamically.
  These are `calls` edges, so `eg callers '#game-canvas'` and `eg impact
  styles.css` answer rename-blast-radius questions.

The whole build holds one advisory `flock` on `.engram/build.lock`. A second
build exits `4` immediately and reports the holder's pid.

### No-op fast path & atomic rebuild

When an existing `.engram/index.db` matches the repository's current file paths,
sizes, mtimes, and FNV-1a hashes (with matching schema, grammar, signature, and
metrics versions), `eg build` exits via a no-op fast path without modifying the
database.

Otherwise, `eg build` runs a parallel extraction and resolution pass over the
repository, writes a fresh `.engram/index.db.new`, calls `fsync`, and atomically
swaps it into `.engram/index.db`. `--force` skips the no-op check and rebuilds
unconditionally.

### Opt-in lazy build and refresh

A query never creates or rewrites an index on its own unless the host opts in.
With `EG_AUTO_BUILD=1` (or `true`), a query that fails because `.engram/index.db`
is missing or schema-skewed (exit `5`) runs one synchronous build and retries the
query once. For schema skew, `rebuild_if_skewed` runs with `force = true` to
atomically replace the disposable `.engram/index.db`; `.engram/memory.db` schema
skew remains strict exit `5` and is never auto-rebuilt. The same gate also
repairs a stale index: when an answer reports result files changed since the
build, or names a source file or symbol the index has not seen, one incremental
build runs and the query is retried once. This removes the first-run and
upgrade blockers for MCP hosts, where a repository would otherwise answer exit
`1` or exit `5` until a human ran `eg build`.

| Aspect | Behaviour |
|---|---|
| Trigger | A command fails with missing-index (exit `1`) or `.engram/index.db` schema-skew (exit `5`); an answer carries the `changed since build` header; or a lookup misses with `path '<file>' not indexed` (supported source extension) or `symbol '<name>' not in index`. Nothing else starts a build. |
| Gate | `EG_AUTO_BUILD` accepts `1` or `true`; `0` (or any other explicit value) keeps exit `1` / `5`; unset defaults to enabled when an agent launcher marker is present and off in human shells. |
| Size cap | `EG_AUTO_BUILD_MAX_FILES` (default `50000`) bounds the indexed file count. Above the cap the build is skipped and the original exit `1` / `5` answer stands. |
| Parse gate | The build uses the CLI default `0.05` parse-error rate, so an auto-build publishes nothing a manual `eg build` would reject. |
| Refresh | An existing index is refreshed by the incremental build (no-op fast path when nothing changed); schema-skewed `.engram/index.db` is replaced with `force = true`. `eg build` and `eg doctor` never trigger it; corruption (exit `3`) and `.engram/memory.db` skew (exit `5`) stay errors. |
| Retry | One retry, inside the same invocation. Both the CLI and MCP share it, and the invocation is journaled once. |
| Failure policy | Every build failure is swallowed: the caller sees the original exit `1` or `5` answer, never a build diagnostic. |

Corruption (exit `3`) and `.engram/memory.db` schema skew (exit `5`) never
trigger a rebuild. A busy build lock (exit `4`) is swallowed like any other
build failure, so the query keeps its original error and the next call retries
the build.
`eg doctor` is excluded from the gate: a diagnostic reports, it never mutates the
repository. The cap bounds parsing, not enumeration: the file walk runs once to
count, then `crate::build` walks again. The build itself uses the normal `crate::build`
path, so writes stay inside `.engram/`, no daemon or watcher runs, and no
network access happens.

```mermaid
sequenceDiagram
    participant Caller as CLI / MCP
    participant Gate as autobuild::ensure_index
    participant Lock as .engram/build.lock
    participant Build as eg build
    participant Query as QueryCtx

    Caller->>Gate: invoke query
    Gate->>Gate: check .engram/index.db
    alt index missing, stale, or lookup misses & EG_AUTO_BUILD=on
        Gate->>Lock: acquire flock
        Gate->>Build: run bounded build (EG_AUTO_BUILD_MAX_FILES)
        Build-->>Gate: index.db ready
    end
    Gate->>Query: execute query
    Query-->>Caller: deterministic result
```

## Query engines

### Cross-Language Web Resolution (`HTML / SVG / CSS / JS`)

```mermaid
sequenceDiagram
    participant Walk as extract_one
    participant HTML as HTML/SVG Parser
    participant Sub as JS/CSS Sub-parsers
    participant Res as Cross-Lang Resolver

    Walk->>HTML: parse document
    HTML->>Sub: extract inline script/style with line_offset
    Sub-->>Walk: SymbolKind (Element, Selector, StyleVar, Function)
    Walk->>Res: wire DOM queries -> Element -> Selector -> StyleVar
```

| Surface | Module | Mechanism |
|---|---|---|
| `callers`, `callees`, `context` | `src/query/callgraph/` | Bounded traversal over resolved `calls` edges (`depth 1..10`); `context` supports `--body`, `--hops 1\|2` Adamic-Adar 2-hop hubs + heterogeneous `related types / traits`, inter-seed `bridges:`, and same-file qualified overloads; `callers` adds `did you mean:` + unresolved `.method` counts on empty results |
| `impact` | `src/query/impact/` | Reverse closure over `calls`, `imports`, and `inherits`, with `--diff [--staged]` test/caller separation and optional `--co-change` git history augmentation |
| `imports`, `symbols`, `unresolved` | `src/query/analysis/`, `src/query/ppr/`, `src/query/graph_csr.rs` | Direct table scans (`symbols` emits `[NL]` line counts) plus CSR-backed Hybrid PPR (`--ranked`, `--diff`, `--seed`, `--max-tokens`) with BM25 teleport, `Class/Struct <-> Method` containment, and convex `co_changes` (`beta = 0.25`) |
| `arch` | `src/query/arch/` | Production-scoped (`is_arch_code_file`, `AST_FLAG_PUBLIC_VIS`) network analysis: contracted Tarjan SCC + minimal Feedback Arc Set (auto `--level file` under `--path`), Robert Martin coupling, `crossing hotspots` (with static `churn + 1` fallback), `largest files` god-modules, and structural slimming (`pass-through`, `single-impl`, `feature-envy`, `test-only`) |
| `search` | `src/query/analysis/search.rs` | FTS5 `bm25` over split identifier tokens, `[NL]` line counts, caller-count + `symbols.pagerank` ranking |
| `reuse` | `src/query/reuse/` | Layer 1 deterministic detectors (D1–D4, D_AST, diff-scoped YAGNI) plus opt-in `--deep` arbitration and D5 semantic clone recall with `pagerank_q` canonical tie-breaking, co-branch/domain-role vetoes, and anchored `decisions` surfacing |
| `stats`, `doctor` | `src/insights.rs`, `src/doctor.rs` | Meta counters and integrity/staleness probes |

Every ordering ends with deterministic tie-breakers (`qualname`, `file_path`,
`line_start`) so two binaries over the same database agree byte for byte.

### In-Process Caching & Pure-Rust Git Fast-Paths

Long-lived `eg mcp` processes and repeated CLI invocations avoid redundant SQLite/git work while preserving deterministic parity with cold runs:

- **In-Process Read & Graph Caches**: `JudgeSession` keeps model weights across calls with idle reaping (`120s` TTL); `CsrGraph`, `ReuseCorpus`, `FileExtraction`, and dual local/global `memory.db` handles invalidate by `(db_stamp, built_at)`.
- **Pure-Rust Git Fast-Paths**: `src/db/git_index.rs` parses `.git/HEAD` and `.git/index` (DIRC) directly in Rust for `has_head_commit`, `git ls-files`, and diff/YAGNI scoping, eliminating subprocess overhead.
- **Parallel Build & Zero-SQL Queries**: `eg build` runs parallel `extract` and `resolve_call_sites`, batches symbol/edge inserts, and commits concurrent `co_changes`; `eg symbols --ranked` evaluates Personalized PageRank directly on the in-memory CSR graph.
- **Agent Self-Healing (`EG_AUTO_BUILD`)**: Automatically rebuilds missing/skewed/stale indexes with a 5-minute TTL backoff on parse failures so agents never loop on broken files.

### Reuse detectors

Grounded in [RepoReuse](https://arxiv.org/abs/2609.35357) (*Ma et al., 2026*) and [DECKARD](https://doi.org/10.1109/ICSE.2007.30) (*Jiang et al., ICSE 2007*) AST clone detection algorithms, `eg reuse` prevents duplicate logic accumulation across sessions:

| Id | Detector | Signal & Formulation |
|---|---|---|
| D1 | Callee footprint containment | $C_{dup} \ge 80\%$ symmetric callee containment |
| D2 | Interface & signature overlap | $\ge 60\%$ Jaccard overlap on parameter names, types, and return tokens |
| D3 | Raw client / abstraction bypass | Callers invoke uncurated driver/raw primitives instead of established wrappers |
| D4 | Guarded pass-through wrapper | Single-caller forwarder adding trivial checks over a canonical function |
| D5 | Semantic clone (`--deep`) | `f16` cosine prefilter + `score_precomputed` over `symbol_embeddings` (schema v21 with `128d` `f16` `search_vec`, carried forward on `eg build`, populated via `eg build --embed` or capped lazy-embed) verified in-process via `engram-judge` |

For corpora larger than 1,000 symbols, `analyze_corpus` builds an in-memory **Inverted Posting Index** (`by_callee`, `by_token_pair`, `by_raw_client`), reducing pairwise detection from $O(N \times M)$ to a sparse posting lookup while preserving 100% byte parity with the linear scan.

The diff-scoped orphan check skips functions used as callbacks. It checks
direct arguments, Python dictionary values, JavaScript and TypeScript object
values (including shorthand), and Rust tail expressions in functions that
declare a `fn` pointer return type. The resolver follows scope and imports.
Only a unique target receives `AST_FLAG_CALLBACK_REF`. Taking a reference
adds no call edge. Unresolved calls retain their separate name-based veto.

Detector hits are candidates, never proof. `eg reuse` reports the overlap
percentage, the shared items, and the canonical symbol with its caller count.

## Staleness

`file_changed` compares the stored mtime and size against disk, and re-hashes FNV-1a on mismatch. The first line of pointer output carries `eg: N of M result files changed since build — run eg build` when any file in the result set changed after the build, so a stale answer announces itself instead of looking current. `eg doctor` reports the repository-wide stale ratio.

## Exit codes

`0` ok · `1` empty result or missing index · `2` usage, ambiguous name, or a
security refusal · `3` corrupt database · `4` build lock held · `5` schema skew
· `6` internal or I/O error · `7` parse-error rate above the threshold.

## Related

- [Memory store architecture](memory-store.md)
- [Concepts](concepts.md) — symbols, edges, confidence, and pointer output
- [Evaluation](../benchmarks/evaluation.md) — measured recall, latency, and limits
