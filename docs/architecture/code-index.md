# Architecture: Code Index

The code index answers structural questions — who calls this, what does this
call, which files depend on this file — without running the program, a language
server, or a network call. This page describes how the index is built, stored,
queried, and invalidated.

## Storage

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
   TypeScript/TSX, and Rust. A parse error is recorded per file, not fatal.
4. **Extract** (`src/extract/walk/`) — symbols (module, class, function, method,
   trait, interface), signatures capped at 160 characters, and call, import,
   and inheritance sites with their line numbers.
5. **Resolve** (`src/extract/resolve/`) — bind call sites and imports to
   extracted symbols using module/class scopes, aliases, re-exports, and
   receiver typing. One destination yields `EXTRACTED`; several yield
   `AMBIGUOUS`; none stays unresolved.
6. **Insert** (`src/db/inserts.rs`) — fixed-width batches inside one
   caller-owned transaction, then one FTS pass over the inserted symbols.
7. **Co-change mining** (`src/build/cochange.rs`, schema v13) — when `HEAD`
   changed since `meta.co_change_head` (or on `--force`/fresh builds), mines the
   last 200 commits (`<= 20` files per commit) for indexed file pairs with
   `co_count >= 3` and `P(dst | src) >= 0.35`; carries forward existing
   `co_changes` rows when `HEAD` is unchanged.
8. **Publish** (`src/db.rs`) — create secondary indexes, write the meta
   manifest, fsync the new file, then rename it onto `index.db`. A concurrent
   reader sees the old database or the new one, never a partial file.

The whole build holds one advisory `flock` on `.engram/build.lock`. A second
build exits `4` immediately and reports the holder's pid.

### Incremental fast path

Unchanged files (same FNV-1a hash, size, and mtime) carry their rows from the
previous database **with their ids**, so carried call edges stay valid without
re-extracting their sources.

A changed file is re-extracted and its resolved interface — symbols,
inheritance, class-field types, module exports, star re-exports — is compared
with the previous index:

- an identical interface (a body-only edit) touches no other file;
- a different interface propagates to structural dependents (subclasses, field
  holders, barrel importers) and one hop of inbound callers, bounded to eight
  rounds before the build falls back to a full rebuild.

A carried file is also re-extracted when a newly added or renamed symbol matches
one of its unresolved call sites, or when the grammar, signature, or metrics
version changed.

The build prints `carried=N` and a per-phase wall-time breakdown. `--force`
skips the fast path and re-extracts everything.

## Query engines

| Surface | Module | Mechanism |
|---|---|---|
| `callers`, `callees`, `path`, `context` | `src/query/callgraph/` | Bounded traversal over resolved `calls` edges, depth `1..10`; `context --body [--max-lines N]` slices bounded AST bodies |
| `impact` | `src/query/impact/` | Reverse closure over `calls`, `imports`, and `inherits`, with `--diff [--staged]` test/caller separation and optional `--co-change` git history augmentation |
| `imports`, `symbols`, `unresolved` | `src/query/analysis/` | Direct table scans with deterministic ordering (`symbols` emits `[NL]` line counts) |
| `search` | `src/query/analysis/search.rs` | FTS5 `bm25` over split identifier tokens, `[NL]` line counts, and caller-count ranking |
| `reuse` | `src/query/reuse/` | Seven static duplicate detectors over the symbol corpus (D1–D4, D5, D1L, DT) plus opt-in `--judge` gray-band arbitration |
| `stats`, `doctor` | `src/insights.rs`, `src/doctor.rs` | Meta counters and integrity/staleness probes |

Every ordering ends with deterministic tie-breakers (`qualname`, `file_path`,
`line_start`) so two binaries over the same database agree byte for byte.

### Reuse detectors

Grounded in [RepoReuse](https://arxiv.org/abs/2609.35357) (*Ma et al., 2026*) and AST clone detection algorithms (Deckard), `eg reuse` prevents duplicate logic accumulation across sessions:

| Id | Detector | Signal & Formulation |
|---|---|---|
| D1 | Callee footprint containment | $C_{dup} \ge 80\%$ symmetric callee containment; with `--deep-callee`, extends to 2-hop transitive callees ($w_{1hop}=1.0, w_{2hop}=0.5$, threshold 0.85) |
| D2 | Interface & signature overlap | $\ge 60\%$ Jaccard overlap on parameter names, types, and return tokens |
| D3 | Raw client / abstraction bypass | Callers invoke uncurated driver/raw primitives instead of established wrappers |
| D4 | Guarded pass-through wrapper | Single-caller forwarder adding trivial checks over a canonical function |
| D5 | Class-shape coverage | Opt-in same-name class and method overlap across files |
| D1L | Unresolved-call coverage | Opt-in unresolved bare-name call matching an indexed production symbol |
| DT | Test-helper coverage | Opt-in test/production name-token overlap |

For corpora larger than 1,000 symbols, `analyze_corpus` builds an in-memory **Inverted Posting Index** (`by_callee`, `by_token_pair`, `by_raw_client`), reducing pairwise detection from $O(N \times M)$ to a sparse posting lookup while preserving 100% byte parity with the linear scan.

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
- [Concepts](../concepts.md) — symbols, edges, confidence, and pointer output
- [Evaluation](../evaluation.md) — measured recall, latency, and limits
