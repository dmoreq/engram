# CLI Reference

Comprehensive reference for the `engram` (`eg`) command-line interface.

All commands operate as consultative inspection tools: zero runtime network calls, zero background daemons, zero file watchers, and zero modifications outside `.engram/` (or `~/.engram/` for global memory).

```mermaid
flowchart LR
    Idx[Index: build, stats, doctor] --> Nav[Navigate: search, context, callers, callees, imports, impact, symbols]
    Nav --> Reuse[Anti-Reinvention: reuse --judge]
    Reuse --> Mem[Memory: mem write/query/get/touch/gc]
    Nav --> Agent[Agent: mcp, dashboard, usage]
```

---

## Global Options

Global options can be specified before or after any subcommand:

```bash
eg [GLOBAL_OPTIONS] <SUBCOMMAND> [OPTIONS]
```

| Option | Description |
|---|---|
| `--root <PATH>` | Select repository root (defaults to nearest `.git` ancestor of current directory). |
| `--no-journal` | Disable invocation logging in `.engram/usage.log` for this execution. |
| `-h`, `--help` | Print help information and exit. |
| `-V`, `--version` | Print binary version and exit. |

---

## Environment Variables

Optional variables adjust runtime behaviour without flags. They apply to the CLI and to `eg mcp` alike.

| Variable | Default | Description |
|---|---|---|
| `EG_AUTO_BUILD` | unset (`agent` auto) | `1` or `true` allows one synchronous `eg build` when a query finds no `.engram/index.db` (exit `1`), a schema-skewed `.engram/index.db` (exit `5`, atomic replace; `memory.db` skew stays exit `5`), or a stale/missed file or symbol, then retries the query once. When unset, agent environments (detected via launcher markers such as `ANTIGRAVITY_AGENT`, `CLAUDECODE`, `CODEX_TOOL_CALL_ID`, `ZCODE_*`, `OPENCODE_CLIENT`, `ZED_ENVIRONMENT=worktree-shell`) default to enabled; human shells remain opt-in. Set `0` to disable explicitly. |
| `EG_JUDGE_BIN` | `~/.cargo/bin/eg-judge` | Path to the local `eg-judge` binary for `--judge` and `eg build --embed`. |
| `EG_ENGRAM_MODELS` | `~/.engram/judge/models` | Directory containing the `eg-judge` registry `index.json`. |
| `EG_AUTO_BUILD_MAX_FILES` | `50000` | Maximum indexed files for a lazy build. A larger tree skips the build and keeps the exit `1` answer. |

A lazy-build failure never replaces the query answer: the original exit `1` stands. Schema skew (`5`) and corruption (`3`) never rebuild, and a held build lock is swallowed, so the query still exits `1`. `eg doctor` never builds; it reports.

---

## The 10 Core Commands

### 1. `eg build`
Compile or incrementally update the local SQLite AST index (`.engram/index.db`). Uses content-addressed hashing to skip unchanged files and atomically swaps the database file upon completion.

```bash
eg build [--force] [--embed] [--max-parse-error-rate <FRACTION>]
```

| Option | Default | Description |
|---|---|---|
| `--force` | `false` | Re-extract all files from scratch (bypasses fast-path cache and parse abort). |
| `--embed` | `false` | Compute and store `symbol_embeddings` (`f16`) via `eg-judge` for D5 semantic clone recall and hybrid search. Default `eg build` carries forward matching embeddings and warns if a judge `model_stamp` update drops cached vectors. |
| `--max-parse-error-rate` | `0.05` | Maximum allowable fraction of files with parse errors (0.0 to 1.0) before aborting. |

- **Exit Codes**: `0` on success; `4` if build lock is held; `7` if parse error threshold is exceeded.

---

### 2. `eg callers`
Identify inbound call sites that invoke the specified function, method, or class.

```bash
eg callers <NAME> [--depth <N>] [--limit <N>]
```

| Option / Argument | Default | Description |
|---|---|---|
| `<NAME>` | Required | Symbol name or qualified name (`Class.method` or `module.func`). |
| `--depth <N>` | `1` | Transitive closure depth (1 to 10). Transitive hops are tagged `[depth=N]`. |
| `--limit <N>` | `50` | Maximum results displayed (1 to 10000). |

- **Output Format**: `{path}:{line} {qualname} [depth=N]`

---

### 3. `eg callees`
List outgoing function and method calls made by the specified symbol.

```bash
eg callees <NAME> [--depth <N>] [--limit <N>]
```

| Option / Argument | Default | Description |
|---|---|---|
| `<NAME>` | Required | Symbol name or qualified name. |
| `--depth <N>` | `1` | Transitive depth for outgoing call closure (1 to 10). |
| `--limit <N>` | `50` | Maximum results displayed (1 to 10000). |

- **Output Format**: Points to destination definition ranges over resolved edges.

---

### 4. `eg context`
Single-call consolidated symbol surroundings for one or more symbols (up to 20): definition range, signature, direct callers, and direct callees (use `--body` to include source lines).

```bash
eg context <NAME>... [--limit <N>] [--body [--max-lines <N>]] [--max-bytes <N>]
```

| Option / Argument | Default | Description |
|---|---|---|
| `<NAME>...` | Required | One or more symbol names or qualified names (max 20; fails fast if any is missing or ambiguous). |
| `--limit <N>` | `10` | Maximum callers and callees shown per section (1 to 50). |
| `--body` | `false` | Include the definition body lines in output. |
| `--max-lines <N>` | `80` | Maximum body lines returned when `--body` is set (1 to 200). |
| `--max-bytes <N>` | None | Soft byte budget for rendered output (clamped 128 to 32768). |

- **Output Format**: Structured sections with definition header, direct callers, and direct callees.

---

### 5. `eg impact`
Reverse dependency analysis: identify files that depend on or call into a specified target file, or analyze a git diff for modified symbols, signature changes, and affected tests.

```bash
eg impact <FILE> [--symbol <NAME>] [--split-tests] [--sites] [--depth <N>] [--edges <KINDS>] [--co-change] [--limit <N>]
eg impact --diff [--staged | --base <REF>] [--depth <N>] [--edges <KINDS>] [--co-change] [--limit <N>]
```

| Option / Argument | Default | Description |
|---|---|---|
| `<FILE>` | Required unless `--diff` | Repository-relative path of the indexed file. |
| `--diff` | `false` | Analyze git diff instead of a single file; classifies `[body-only]`, `[signature-changed]`, and `[added]` symbols and separates affected tests (`is_test = 1`), production callers, memory guards, and scoped reuse hints. |
| `--staged` | `false` | Analyze staged git diff (requires `--diff`, conflicts with `--base`). |
| `--base <REF>` | None | Compare `<REF>...HEAD` for branch/PR impact (requires `--diff`, conflicts with `--staged`). |
| `--symbol <NAME>` | None | Restrict impact to one symbol resolved inside `<FILE>` (conflicts with `--diff`); sibling-symbol callers in the same file are excluded. Unknown symbol exits `1`; an ambiguous name inside the file exits `2`. |
| `--split-tests` | `false` | Partition rows into `production:` and `tests:` sections using `symbols.is_test` (a file with both kinds appears in both sections). |
| `--sites` | `false` | Display individual call-site pointers instead of grouping by file. |
| `--depth <N>` | `1` (`3` for `--diff`) | Reverse traversal depth (1 to 10; capped at 3 for `--diff`). |
| `--edges <KINDS>` | `calls,imports,inherits` | Comma-separated edge kinds: `calls`, `imports`, `inherits`, or `all`. |
| `--co-change` | `false` | Append a `co-changed (git history):` section from mined commit history (`P(dst \| src) >= 0.35`, `n >= 3`), excluding files already in AST results (up to 10 rows). |
| `--limit <N>` | `50` | Maximum results displayed (1 to 10000). |

---

### 7. `eg imports`
List outbound resolved imports declared by a specific file.

```bash
eg imports <FILE> [--limit <N>]
```

| Option / Argument | Default | Description |
|---|---|---|
| `<FILE>` | Required | Repository-relative path of the indexed file. |
| `--limit <N>` | `50` | Maximum results displayed (1 to 10000). |

---

### 8. `eg search`
Symbol-level discovery using SQLite FTS5 BM25 search across symbol names, qualified names, file paths, signatures, and indexed doc summaries (Python docstrings, Rust doc lines, TS/JS JSDoc), weighted by inbound caller popularity. When `eg build --embed` vectors and `eg-judge` are available, hybrid search blends BM25 with embedding similarity so conceptual queries such as `eg search "return as is"` reach prose-named symbols (`identity`) while exact identifiers still rank first.

```bash
eg search <TERMS> [--limit <N>] [--max-bytes <N>]
```

| Option / Argument | Default | Description |
|---|---|---|
| `<TERMS>` | Required | Space-separated search query. camelCase and snake_case are automatically split. |
| `--limit <N>` | `50` | Maximum results displayed (1 to 10000). |
| `--max-bytes <N>` | None | Soft byte budget for rendered results (clamped 128 to 32768). |

- **Output Format (Concise Interface Cards)**:
  `{path}:{line} {kind} {qualname} {signature} [NL] [callers=N]`
- Surfaces canonical functions first to prevent duplicate logic.

---

### 9. `eg symbols`
List indexed definitions in a file or directory ordered by line number, with `[NL]` line count per symbol. Web files contribute `element` (`#id`, `.class`), `selector`, and `style_var` (`--token`, `@keyframes`) kinds; `.html`, `.svg`, and `.css` are accepted as file arguments.

```bash
eg symbols <FILE_OR_DIR> [--outline] [--limit <N>]
```

| Option / Argument | Default | Description |
|---|---|---|
| `<FILE_OR_DIR>` | Required | Repository-relative file or directory path. |
| `--outline` | `false` | Append one-line signature column (truncated at 160 characters). |
| `--limit <N>` | `50` | Maximum results displayed (1 to 10000). |

---

### 10. `eg reuse`
Real-time anti-reinvention engine. Detects cross-file and intra-file duplicate functions, callee footprint overlap, client bypasses, and wrapper inflation.

```bash
eg reuse [PATHS]... [--limit <N>] [--min-confidence <low|provisional|medium|high>] [--explain] [--show-suppressed] [--judge]
```

| Option / Argument | Default | Description |
|---|---|---|
| `[PATHS]...` | Empty (repo) | File, directory, `file:line`, or unique symbol name to inspect. Multiple paths form a union. |
| `--limit <N>` | `10` | Maximum candidate pairs displayed (0 to 100; 0 = count-only). |
| `--min-confidence <tier>` | `low` | Minimum confidence shown: `low`, `provisional`, `medium`, or `high`. |
| `--show-suppressed` | `false` | Include allowlisted candidates and report the suppressed count. |
| `--judge` | `false` | Ask a local `eg-judge` binary to arbitrate gray-zone candidates. |
| `--explain` | `false` | Append `detector=...; reasons=[...]` to each candidate line. |

Path targets are validated before the scan: absolute paths, `..`, backslashes, and symlinks exit `2`; missing or unindexed targets exit `1`. A `file:line` target selects the innermost production function or method containing that line. Directory targets match at a path-component boundary. When a target or canonical file changed since the build, the candidate is downgraded and the output carries a reuse-specific freshness header.

Allowlist notes use the key `reuse-allow/<target>-><canonical>` in the local memory store; `--global` is rejected and imported notes cannot create allowlist keys. High-confidence pairs are never suppressed. A note with `--refs` is ignored after any referenced file changes or disappears from the index. `--show-suppressed` keeps the candidate visible and adds `N suppressed` to the summary.

Judge mode is best-effort. It arbitrates `low`, `provisional`, and `medium` candidates AFTER judging but BEFORE the display filter: a `distinct` verdict or a deterministic multi-site behavioral veto (`1..=3` operator/literal/negation edits on matching normalized token frames) removes the candidate, a `duplicate` verdict caps promotion at `medium` confidence (preserving `reuse-allow/` suppression) and appends `judge_sim=<score>` under `--explain`. When `eg build --embed` has populated `symbol_embeddings` (schema v16), `--judge` also runs **D5** semantic clone recall over Python and Rust functions (`f16` cosine prefilter verified via `eg-judge serve`). Both CLI and MCP communicate with `eg-judge serve` over NDJSON (up to 100 pairs, 256 KiB per-line cap, 20 s cold / 5 s warm deadline); `eg mcp` keeps the pipe warm across calls until EOF. A missing binary, registry, timeout, or malformed verdict leaves static results unchanged and prints `eg: judge unavailable:`. Set `EG_JUDGE_BIN` and `EG_ENGRAM_MODELS` to pin the executable and registry directory (`~/.engram/judge/models/index.json`). Languages without an installed model entry in `index.json` (e.g. CSS/HTML/JS) are skipped explicitly instead of being mis-scored. Verdicts are cached in `.engram/judge-cache.jsonl` keyed by `model_stamp` plus both source texts.

#### Detectors
- **D1: Callee Footprint Overlap ($C_{dup} \ge 80\%$)**: Identifies functions sharing $\ge 80\%$ of their called functions (symmetric containment with size guard).
- **D2: Interface Token Overlap ($\ge 60\%$)**: Flags functions with heavily overlapping signatures and parameter types.
- **D3: Raw Client Bypass**: Warns when callers invoke raw primitives rather than existing canonical wrappers.
- **D4: 1-Caller Wrappers**: Surfaces redundant single-use forwarding functions.
- **D5: Semantic Clone (`--judge` + `eg build --embed`)**: Prefilters `f16` `symbol_embeddings` for Python/Rust functions and verifies top candidates via `eg-judge serve`.

---

## Project & Global Memory (`eg mem`)

Zero-token persistent memory store for architectural decisions, gotchas, session handoffs, and developer preferences.

### `eg mem write`
Persist an agent-authored note under a stable key identity.

```bash
eg mem write <KEY> --body <TEXT> --kind <KIND> [OPTIONS]
```

| Option / Argument | Default | Description |
|---|---|---|
| `<KEY>` | Required | Stable note identifier ($\le 200$ chars, alphanumeric/dashes). |
| `--body <TEXT>` | Required | Note body prose ($\le 8192$ bytes, never verbatim source dumps). |
| `--kind <KIND>` | Required | Note category: `decision`, `gotcha`, `fact`, `task`, or `procedure`. |
| `--tags <TOKENS>` | None | Whitespace-separated tags ($\le 16$ tags, $\le 32$ chars each). |
| `--refs <NAMES>` | None | Whitespace-separated AST qualnames or paths ($\le 16$ refs, $\le 256$ chars each). |
| `--scope <SCOPE>` | `durable` | `durable` (never expires) or `session` (expires after TTL). |
| `--ttl <SECS>` | `604800` (7 days)| Expiration lifetime in seconds (only valid with `--scope session`). |
| `--supersedes <KEY>`| None | Mark the specified key as superseded by this note in one atomic transaction. |
| `--touch` | `false` | Refresh `created_at` (last asserted) and re-assert the invocation's TTL (`expires_at`) on the active revision when the content hash matches; no new revision. |
| `--confirm` | `false` | Required for `reuse-allow/...` writes over MCP and to override durable ref hygiene checks. |
| `--global` | `false` | Persist to global store (`~/.engram/memory.db`) instead of repository (`.engram/memory.db`). |

---

### `eg mem query`
Retrieve and rank memory notes using SQLite FTS5 BM25, reference token overlap, and recency decay. Every row header starts with `key=<bare-key> r<rev> <kind> <scope> <created_at>` so the exact key can be copied verbatim into `mem get`/`mem write`/`mem touch`.

```bash
eg mem query [TERMS] [--all] [--kind <KIND>] [--scope <SCOPE>] [--limit <N>] [--max-bytes <N>] [--include-superseded] [--global|--local] [--ref <REFERENCE>] [--since <TIME>] [--until <TIME>] [--explain] [--stale]
```

| Option | Default | Description |
|---|---|---|
| `[TERMS]` | Optional | Search query terms (mutually exclusive with `--all`; empty/whitespace defaults to `--all`). |
| `--all` | `false` | List all active notes ordered by recency. |
| `--kind <KIND>` | None | Filter by note kind (`decision`, `gotcha`, `fact`, `task`, `procedure`). |
| `--scope <SCOPE>` | None | Filter by scope (`durable` or `session`). |
| `--limit <N>` | `10` | Maximum results displayed (1 to 100). |
| `--max-bytes <N>` | None | Soft byte budget for rendered results (128 to 32768). |
| `--include-superseded`| `false` | When combined with `--all`, includes superseded note revisions. |
| `--global` | `false` | Restrict search exclusively to global store (`~/.engram/memory.db`). |
| `--local` | `false` | Restrict search exclusively to the project store; mutually exclusive with `--global`. |
| `--ref <REFERENCE>` | None | Filter notes referencing target path or symbol. |
| `--since <TIME>` | None | Inclusive lower bound on `created_at` (last assertion). |
| `--until <TIME>` | None | Exclusive upper bound on `created_at`. |
| `--explain` | `false` | Add one causal `why:` line per shown ranked note; requires terms. |
| `--stale` | `false` | Only list notes whose code refs are modified or broken (`[stale-ref]`). |

Time bounds accept `YYYY-MM-DD`, `YYYY-MM-DDTHH:MM:SSZ`, or `@<unix-seconds>`. Bounds are UTC and half-open: `[since, until)`. Invalid dates, timezone offsets, fractional seconds, bare integers, and `since > until` are usage errors (exit 2).

- **Layered Precedence**: Default queries seamlessly search **both** local repository notes and global preferences. Local notes shadow colliding global keys. Global notes are marked with `[global]`. `--local` restricts to the project store and never falls back to global.
- **Unicode Retrieval**: Notes are indexed in `memories_fts` using `remove_diacritics 2`, so `bo nho` finds `Bộ nhớ` while bare consonant queries such as `nh` do not.
- **Explain**: `--explain` emits labels such as `lexical match`, `ref src/memory/rank.rs`, and `age 3d`; it never prints bm25 values, normalized scores, weights, or note bodies.
- **Citation-Lock Verification**: Automatically verifies `--refs` anchors against `.engram/index.db`. Broken targets missing from the index are badged with `[stale-ref] [broken-ref]`, while targets modified after note creation are badged with `[stale-ref] [modified-ref]`. Candidates are also retrieved directly by matching code-anchored reference tokens.

---

### Additional Memory Operations

| Subcommand | Syntax | Description |
|---|---|---|
| `touch` | `eg mem touch <KEY> [--global]` | Refresh `anchored_at` (last verified) on the active revision without creating a new revision. |
| `get` | `eg mem get <KEY> [--global] [--include-superseded]` | Fetch current revision (or latest superseded/retired revision with `--include-superseded`) and total revision count for an exact key. |
| `delete` | `eg mem delete <KEY> [--global]` | Hard-delete all revisions and FTS rows for a key. |
| `export` | `eg mem export [--limit <N>] [--global] [--since <TIME>] [--until <TIME>] [--scan]` | Export active notes as JSONL to stdout. `--scan` reports suspected secrets on stderr without changing stdout or the exit code. |
| `import` | `eg mem import <PATH> [--force] [--global]` | Restore a JSONL export (use `-` for stdin). Conflicting keys are skipped unless `--force` overwrites; imported rows carry `[imported]`. MCP import targets the project store unless `global: true`. |
| `gc` | `eg mem gc [--global]` | Purge expired session notes and superseded revisions older than 30 days. |

---

## Diagnostics and Maintenance

### `eg doctor`
Verify index integrity, versions, parse errors, and changed file ratios.

```bash
eg doctor [--invalidate]
```
Checks `.engram/index.db` integrity, stale file ratio, `symbol_embeddings` coverage (`embedded=N/M`), `eg-judge` version (`>= 1.1.3`), and `reuse-allow/` note status.
```

- `--invalidate`: Resets derived `.engram/` data (removes `.engram/index.db`, journals, and orphan locks). Primary memory data (`.engram/memory.db`) is safely preserved.

### `eg stats`
Display build-time counts for files, symbols, edges, parse errors, and database bytes.

```bash
eg stats [--path <PATH>]
```

### `eg unresolved`
Analyze where static resolution could not resolve call targets.

```bash
eg unresolved [--names] [--internal] [--path <PATH>] [--limit <N>]
```

- `--names`: Lists individual unresolved call sites with file:line pointers instead of aggregated per-file counts. Each row carries `[internal]` when the name exists in the index.
- `--internal`: Keeps only unresolved names that exist in the index, i.e. resolver gaps rather than genuinely external callees.

### `eg usage`
Display local performance telemetry, query distribution, latency percentiles, and token savings.

```bash
eg usage [--global] [--quality]
```

- `--global`: Aggregates telemetry across all repositories and worktrees on the machine (`~/.engram/usage.log`), listing live repositories and recent errors for triage. Entries without a live repository identity — deleted repositories, legacy lines, calls that resolved no repository — are skipped by the read and purged from the log on the next `eg dashboard` or `eg doctor` run.
- `--quality`: Appends breakdown of empty results (`empty_ok` vs `empty_error`), capped queries, `Cache-Weighted Equivalent (0.05x-0.10x)` savings, and p50/p95 latency percentiles.

### `eg session`
Export session-scoped telemetry from the repository journal for host sidebars and status lines. Numbers come from the same aggregation as `eg usage` and `eg dashboard`, so the three never disagree.

```bash
eg session [--json] [--since <UNIX_SECONDS>] [--compare] [--agent <NAME>] [--session <ID>]
```

- `--json`: Emits the `engram.session/1` document: `calls`, `errors`, `misses`, `stale`, `reliability_pct`, `miss_rate_pct`, `stale_rate_pct`, `p50_ms`, `p95_ms`, `saved_tokens`, `saved_dollars{low,high}`, per-tool `tools[]` (with `p50_ms`, `p95_ms`, `miss_rate_pct`, and `items`, the sum of items returned by successful calls), per-pillar `pillars[]`, a 24-bucket `timeline[]`, `recent[]` (the newest 12 calls in scope, newest first, each with `t`, `tool`, `outcome`, `latency_ms`, `items`, `saved_tokens`, and `stale`), the outcome `funnel`, `anomalies[]` with an action each, and the applied `scope`. Without `--json`, prints one summary line.
- `--since`: Keeps journal lines at or after the timestamp. A host passes its session start time.
- `--compare`: Adds `previous`, the same metrics for the window of equal length that ends at `--since`. Requires `--since`.
- `--agent`: Keeps one canonical agent slug, for example `claude-code`.
- `--session`: Keeps lines tagged with the id (set through `ENGRAM_SESSION` or the MCP session).
- An empty or missing journal exits `0` with a zero-valued document, so a sidebar renders before the first call. The command is read-only and is never journaled. Token savings are estimates.

### Dashboard Launcher (`eg-dashboard`)
Convenience launcher for the native dashboard: it resolves the installed `eg`
binary (falling back to `cargo run` in a source checkout) and executes
`eg dashboard "$@"`.

```bash
eg-dashboard [dashboard flags]
```

- All flags pass through to `eg dashboard`: `--local`, `--refresh-ms <MS>`, `--no-color`.
- The launcher adds no binary: `eg dashboard` remains the single native implementation.

### Native Dashboard (`eg dashboard`)
Launch the interactive 3-tab terminal dashboard (Overview, Reuse, Memories) built with Ratatui and Crossterm inside the native Rust binary, with zero network sockets and zero Python dependencies. By default, telemetry is aggregated globally across all repositories (`~/.engram/`).

```bash
eg dashboard [--local] [--refresh-ms 5000] [--no-color]
```

- `--local`: Scope telemetry exclusively to the current repository (`.engram/usage.log`) instead of global.
- `--refresh-ms <MS>`: Auto-refresh interval in milliseconds (default: `5000`; `0` disables auto-refresh).
- `--no-color`: Disable ANSI colors in the terminal UI.

Entries without a live repository identity — deleted repositories, legacy lines, calls that resolved no repository — disappear from the repository tables, the active-repo count, and the Recent Queries feed, and are purged from the log at startup, matching `eg usage --global`.

Calls recorded in a linked git worktree fold into the main repository's row instead of adding a second row: the main root is resolved from the worktree's `.git` pointer file, the repository table shows a per-worktree breakdown behind an expandable row, and Recent Queries feed rows keep the worktree name with a `from <main-repo>` note. In global mode the dashboard also treats repository roots under the OS temp directory (`/tmp`, `/private/tmp`, `/var/tmp`, `$TMPDIR`) as scratch identities — probe fixtures and throwaway checkouts never reach the tables, and dashboard start drops their lines from the global journal.

---

## Model Context Protocol (`eg mcp`)

Serve `eg` as an MCP stdio server over newline-delimited JSON-RPC 2.0.

```bash
eg mcp [--compact]
```

- **Default (Core Surface)**: Exposes the 14 core tools (`build`, `callers`, `callees`, `context`, `imports`, `impact`, `unresolved`, `symbols`, `reuse`, `search`, `mem_write`, `mem_query`, `mem_touch`, and `mem_get`).
- `--compact`: Exposes the 10 essential tools (`build`, `callers`, `context`, `impact`, `symbols`, `reuse`, `search`, `mem_write`, `mem_query`, and `mem_touch`) with a ~35% smaller schema payload. Compact schemas advertise the core call knobs only (including `co_change` on `impact`); niche optional parameters (for example `base`, `staged`, `since`, `until`, `ttl`, `touch`) remain accepted but are not advertised. Use CLI `eg callees`, `eg imports`, and `eg mem get` as fallbacks when needed.

---

## Exit Codes

| Code | Status | Meaning | Recovery Action |
|---|---|---|---|
| `0` | Success | Command completed successfully. | Inspect results or continue workflow. |
| `1` | Empty / Missing | No results found, target missing, or index absent. | Verify name/spelling, run `eg build`, or write note. |
| `2` | Usage / Ambiguous | Invalid arguments or bare name matched multiple symbols. | Correct arguments or copy qualified name from candidate list. |
| `3` | Corrupt Database | SQLite database corruption detected. | Run `eg build` (for index) or restore memory from JSONL backup. |
| `4` | Lock Contention | Build lock held by another process or busy timeout. | Wait for concurrent operation to finish and retry. |
| `5` | Schema Skew | Index or memory database version mismatch. | Run `eg build` to recreate index; memory provides export path. |
| `6` | Internal Error | Unexpected I/O error or internal failure. | Inspect stderr diagnostic. |
| `7` | Parse Abort | File parse failure rate exceeded threshold. | Audit syntax or increase `--max-parse-error-rate`. |
