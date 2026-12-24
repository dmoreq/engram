# CLI Reference

Comprehensive reference for the `engram` (`eg`) command-line interface.

All commands operate as consultative inspection tools: zero runtime network calls, zero background daemons, zero file watchers, and zero modifications outside `.engram/` (or `~/.engram/` for global memory).

```mermaid
flowchart LR
    Idx[Index: build, stats, doctor] --> Nav[Navigate: search, context, callers, callees, imports, impact, symbols, arch]
    Nav --> Reuse[Anti-Reinvention: reuse --deep]
    Reuse --> Mem[Memory: mem write/query/get/touch]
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
| `EG_AUTO_BUILD` | unset (`agent` auto) | `1` or `true` allows one synchronous `eg build` when a query finds no `.engram/index.db` (exit `1`), a schema-skewed `.engram/index.db` (exit `5`, atomic replace; `memory.db` skew stays exit `5`), or a stale/missed file or symbol, then retries the query once (with a 5-minute TTL backoff on parse failures). When unset, agent environments (detected via launcher markers such as `ANTIGRAVITY_AGENT`, `CLAUDECODE`, `CODEX_TOOL_CALL_ID`, `ZCODE_*`, `OPENCODE_CLIENT`, `ZED_ENVIRONMENT=worktree-shell`) default to enabled; human shells remain opt-in. Set `0` to disable explicitly. |
| `EG_ENGRAM_MODELS` | `~/.engram/judge/models` | Directory containing the `engram-judge` registry `index.json` (used by `--features judge` for `eg build --embed`, `eg reuse --deep`, `eg search --semantic`, and `eg mem query`). |
| `EG_AUTO_BUILD_MAX_FILES` | `50000` | Maximum indexed files for a lazy build. A larger tree skips the build and keeps the exit `1` answer. |
| `ENGRAM_GLOBAL_DIR` | `~/.engram` | Override directory for global memory (`memory.db`) and global telemetry logs. |
| `ENGRAM_SESSION` | unset | Explicit session identifier for attributing concurrent agent sessions in `usage.log` and `eg session --json`. When unset, MCP calls use the server's own session tag and CLI calls use the `CLAUDE_CODE_SESSION_ID` that Claude Code exports to its shells. |
| `ENGRAM_BIN` | auto-detected | Override path to the `eg` binary used by the Antigravity sidebar and hook adapters. |
| `ENGRAM_STEER_ARM` | `A4` | Antigravity lifecycle steering mode (`A0`..`A4`; default `A4` enables Turn-0 routing, verification-phase post-edit reminders, `Stop` backstop, and `PreToolUse` inline-answer soft-redirect). |

A lazy-build failure never replaces the query answer: the original exit `1` (or `5` on `index.db` skew failure) stands. `EG_AUTO_BUILD=1` atomically replaces a schema-skewed `.engram/index.db` (`exit 5`; `memory.db` skew stays `exit 5`), does NOT rebuild a corrupt database (`exit 3`), and swallows a held build lock so the original exit stands. `eg doctor` never builds; it reports.

---

## The 10 Core Commands

### 1. `eg build`
Compile or incrementally update the local SQLite AST index (`.engram/index.db`). Uses content-addressed hashing to skip unchanged files and atomically swaps the database file upon completion.

```bash
eg build [--force] [--max-parse-error-rate <FRACTION>] [--embed]
```

| Option | Default | Description |
|---|---|---|
| `--force` | `false` | Re-extract all files from scratch (bypasses fast-path cache and parse abort). |
| `--max-parse-error-rate` | `0.05` | Maximum allowable fraction of files with parse errors (0.0 to 1.0) before aborting. |
| `--embed` | `false` | Populate all missing `symbol_embeddings` (full-body + `128d` `search_vec`) after building (`--features judge`). |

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
eg context <NAME>... [--limit <N>] [--body [--max-lines <N>]] [--hops <1|2>] [--max-bytes <N>]
```

| Option / Argument | Default | Description |
|---|---|---|
| `<NAME>...` | Required | One or more symbol names or qualified names (max 20; fails fast if any is missing; qualified same-file overloads expand together). |
| `--limit <N>` | `10` | Maximum callers and callees shown per section (1 to 50). |
| `--body` | `false` | Include the definition body lines in output. |
| `--max-lines <N>` | `80` | Maximum body lines returned when `--body` is set (1 to 200). |
| `--hops <1\|2>` | `1` | Ego-graph neighborhood hops (`2` appends `2-hop hubs:` ordered by Adamic-Adar degree-damped score plus heterogeneous `related types / traits:`). |
| `--max-bytes <N>` | None | Soft byte budget for rendered output (clamped 128 to 32768). |

- **Output Format**: Structured sections with definition header, direct callers, direct callees, inter-seed `bridges:` (for multi-seed queries), optional `2-hop hubs:`, and anchored 0/1-hop `memory (N):` notes.

---

### 5. `eg impact`
Reverse dependency analysis: identify files that depend on or call into a specified target file, or analyze a git diff for modified symbols, signature changes, and affected tests.

```bash
eg impact [<FILE>] [--symbol <NAME>] [--split-tests] [--sites] [--depth <N>] [--edges <KINDS>] [--co-change] [--limit <N>]
eg impact --diff [--staged | --base <REF>] [--depth <N>] [--edges <KINDS>] [--co-change] [--limit <N>]
```

| Option / Argument | Default | Description |
|---|---|---|
| `<FILE>` | Required unless `--diff` or `--symbol` | Repository-relative path of the indexed file. |
| `--diff` | `false` | Analyze git diff instead of a single file; classifies `[body-only]`, `[signature-changed]`, and `[added]` symbols and separates affected tests (`is_test = 1`), production callers, memory guards, and scoped reuse hints. |
| `--staged` | `false` | Analyze staged git diff (requires `--diff`, conflicts with `--base`). |
| `--base <REF>` | None | Compare `<REF>...HEAD` for branch/PR impact (requires `--diff`, conflicts with `--staged`). |
| `--symbol <NAME>` | None | Restrict impact to one resolved symbol (optional `<FILE>` narrows lookup; conflicts with `--diff`); sibling-symbol callers in the same file are excluded. Unknown symbol exits `1`; an ambiguous name exits `2`. |
| `--split-tests` | `false` | Partition rows into `production:` and `tests:` sections using `symbols.is_test` (a file with both kinds appears in both sections). |
| `--sites` | `false` | Display individual call-site pointers instead of grouping by file. |
| `--depth <N>` | `1` (`3` for `--diff`) | Reverse traversal depth (1 to 10; capped at 3 for `--diff`). |
| `--edges <KINDS>` | `calls,imports,inherits` | Comma-separated edge kinds: `calls`, `imports`, `inherits`, or `all`. |
| `--co-change` | `false` | Append a `co-changed (git history):` section from mined commit history (`P(dst \| src) >= 0.35`, `n >= 3`), excluding files already in AST results (up to 10 rows). |
| `--limit <N>` | `50` | Maximum results displayed (1 to 10000). |

---

### 6. `eg imports`
List outbound resolved imports declared by a specific file.

```bash
eg imports <FILE> [--limit <N>]
```

| Option / Argument | Default | Description |
|---|---|---|
| `<FILE>` | Required | Repository-relative path of the indexed file. |
| `--limit <N>` | `50` | Maximum results displayed (1 to 10000). |

---

### 7. `eg search`
Symbol-level discovery using SQLite FTS5 BM25 search across symbol names, qualified names, file paths, signatures, and indexed doc summaries (Python docstrings, Rust doc lines, TS/JS JSDoc), weighted by inbound caller popularity. Exact identifier matches always rank first, followed by FTS5 `AND -> OR` fallback, and optional/auto-fallback hybrid RRF with `search_vec` (`128d` `f16`).

```bash
eg search <TERMS> [--limit <N>] [--max-bytes <N>] [--semantic]
```

| Option / Argument | Default | Description |
|---|---|---|
| `<TERMS>` | Required | Space-separated search query. camelCase and snake_case are automatically split. |
| `--limit <N>` | `50` | Maximum results displayed (1 to 10000). |
| `--max-bytes <N>` | None | Soft byte budget for rendered results (clamped 128 to 32768). |
| `--semantic` | `false` | Force hybrid semantic + FTS5 RRF ranking (auto-activates when lexical hits = 0 and `search_vec` is populated). |

- **Output Format (Concise Interface Cards)**:
  `{path}:{line} {kind} {qualname} {signature} [NL] [callers=N]`
- Surfaces canonical functions first to prevent duplicate logic.

---

### 8. `eg symbols`
List indexed definitions in a file or directory ordered by line number, with `[NL]` line count per symbol. Web files contribute `element` (`#id`, `.class`), `selector`, and `style_var` (`--token`, `@keyframes`) kinds; `.html`, `.svg`, and `.css` are accepted as file arguments.

```bash
eg symbols <FILE_OR_DIR> [--outline] [--ranked] [--diff] [--seed <TERMS>] [--max-tokens <N>] [--limit <N>]
```

| Option / Argument | Default | Description |
|---|---|---|
| `<FILE_OR_DIR>` | Required | Repository-relative file or directory path. |
| `--outline` | `false` | Append one-line signature column (truncated at 160 characters). |
| `--ranked` | `false` | Emit a token-budgeted Personalized PageRank (PPR) architectural map grouped by file. |
| `--diff` | `false` | Seed PPR ranking from modified files/hunks in `git diff` (implies `--ranked`). |
| `--seed <TERMS>` | None | Seed PPR ranking from space-separated terms or paths (implies `--ranked`). |
| `--max-tokens <N>` | `1200` | Token budget for `--ranked` map (clamped 128 to 8192). |
| `--limit <N>` | `50` | Maximum results displayed (1 to 10000). |

---

### 9. `eg reuse`
Real-time anti-reinvention engine. Detects cross-file and intra-file duplicate functions, callee footprint overlap, client bypasses, and wrapper inflation.

```bash
eg reuse [PATHS]... [--all] [--limit <N>] [--min-confidence <low|provisional|medium|high>] [--explain] [--show-suppressed] [--deep]
```

| Option / Argument | Default | Description |
|---|---|---|
| `[PATHS]...` | Empty (git diff) | File, directory, `file:line`, or unique symbol name to inspect. When omitted, scopes to git-diff source files unless `--all` is passed. |
| `--all` | `false` | Scan the entire repository instead of scoping to git diff. |
| `--limit <N>` | `10` | Maximum candidate pairs displayed (0 to 100; 0 = count-only). |
| `--min-confidence <tier>` | `medium` | Minimum confidence shown: `low`, `provisional`, `medium`, or `high`. |
| `--show-suppressed` | `false` | Include allowlisted candidates and report the suppressed count. |
| `--deep` | `false` | Lazily embed missing symbols and run Layer 2 `D5` semantic clone detection + gray-zone arbitration via the in-process judge (`--features judge`). |
| `--explain` | `false` | Append `detector=...; reasons=[...]` to each candidate line. |

Path targets are validated before the scan: absolute paths, `..`, backslashes, and symlinks exit `2`; missing or unindexed targets exit `1`. A `file:line` target selects the innermost production function or method containing that line. Directory targets match at a path-component boundary. When a target or canonical file changed since the build, the candidate is downgraded and the output carries a reuse-specific freshness header.

Allowlist notes use the key `reuse-allow/<target>-><canonical>` in the local memory store; `--global` is rejected and imported notes cannot create allowlist keys. High-confidence pairs are never suppressed. A note with `--refs` is ignored after any referenced file changes or disappears from the index. `--show-suppressed` keeps the candidate visible and adds `N suppressed` to the summary.

Deep mode (`--deep`) is best-effort and runs in-process when built with `--features judge`. Layer 1 authoritative detectors (`D4`, `D_AST`, `YAGNI-ORPHAN`, `YAGNI-SINGLE-IMPL`, and `High` `D1`) bypass judge rejection; `--deep` arbitrates ambiguous `D2`, `D3`, and `Medium`/`Low`/`Provisional` `D1` candidates and lazily populates up to `64` missing `symbol_embeddings` (schema v21) per CLI call (`eg build --embed` populates the full repository) for **D5** semantic clone recall over supported registry languages such as Python, Rust, and TypeScript with the [published v3 checkpoints](../guides/getting-started.md#judge-models) (`python-6l-v3`, `rust-6l-v3`, and `typescript-6l-v3`). When the judge feature or registry is unavailable, `eg` returns static results. Set `EG_ENGRAM_MODELS` to the directory that contains `index.json` (default `~/.engram/judge/models`). Verdicts are cached in `.engram/judge-cache.jsonl` keyed by `model_stamp` plus both source texts.

#### Detectors
- **D1: Callee Footprint Overlap ($C_{dup} \ge 80\%$)**: Identifies functions sharing $\ge 80\%$ of their called functions (symmetric containment with size guard).
- **D2: Interface Token Overlap ($\ge 60\%$)**: Flags functions with heavily overlapping signatures and parameter types.
- **D3: Raw Client Bypass**: Warns when callers invoke raw primitives rather than existing canonical wrappers.
- **D4: 1-Caller Wrappers**: Surfaces redundant single-use forwarding functions.
- **D_AST: Structural AST Clones**: Detects structural and zero-callee clones using MinHash Jaccard and winnowed k-gram matching over normalized AST tokens.
- **D5: Semantic Clone (`--deep`)**: Lazily populates `f16` `symbol_embeddings` on demand and verifies top candidates in-process via `engram-judge` (`score_precomputed`).
- **YAGNI-ORPHAN**: Flags newly added production helpers in the git diff with zero callers.
- **YAGNI-SINGLE-IMPL**: Flags newly added traits or interfaces in the git diff with $\le 1$ implementation.

---

## Project & Global Memory (`eg mem`)

Zero-token persistent memory store for architectural decisions, gotchas, facts, procedures, and contrastive directives.

### `eg mem write`
Persist an agent-authored note under a stable key identity. Identical content under the same key is a no-op; changed content updates the note in place (`rev + 1`).

```bash
eg mem write <KEY> --body <TEXT> --kind <KIND> [OPTIONS]
```

| Option / Argument | Default | Description |
|---|---|---|
| `<KEY>` | Required | Stable note identifier ($\le 200$ chars, no control characters). |
| `--body <TEXT>` | Required | Note body prose ($\le 8192$ bytes, never verbatim source dumps). |
| `--kind <KIND>` | Required | Note category: `decision`, `gotcha`, `fact`, `procedure`, or `directive`. |
| `--tags <TOKENS>` | None | Whitespace-separated lowercase tags ($\le 16$ tags, $\le 32$ chars each; e.g. `always` or domain tags for directives). |
| `--refs <NAMES>` | None | Space- or comma-separated AST qualnames or paths ($\le 16$ refs, $\le 256$ chars each). `.tmp/` paths are stored with a warning because they may be deleted. |
| `--global` | `false` | Persist to global store (`~/.engram/memory.db`) instead of repository (`.engram/memory.db`). |
| `--confirm` | `false` | Required for `reuse-allow/...` writes over MCP and to accept `.engram/` refs and absolute paths outside the repository. |

---

### `eg mem query`
Retrieve and rank memory notes using saturating SQLite FTS5 BM25, reference token overlap, 14-day recency decay, and store/health adjustments. Every row header starts with `key=<bare-key> r<rev> <kind> <updated_at>` so the exact key can be copied verbatim into `mem get`/`mem write`/`mem touch`.

```bash
eg mem query [TERMS] [--all] [--kind <KIND>] [--limit <N>] [--max-bytes <N>] [--compact] [--global|--local] [--ref <REFERENCE>] [--stale]
```

| Option | Default | Description |
|---|---|---|
| `[TERMS]` | Optional | Search query terms (mutually exclusive with `--all`; empty/whitespace defaults to `--all`). |
| `--all` | `false` | List notes ordered by `updated_at DESC, key ASC`. |
| `--kind <KIND>` | None | Filter by note kind (`decision`, `gotcha`, `fact`, `procedure`, `directive`). |
| `--limit <N>` | `5` | Maximum results displayed (1 to 100). |
| `--max-bytes <N>` | None | Adaptive byte budget for rendered results (128 to 32768); falls back to `+ ` compact overflow cards before truncating. |
| `--compact` | `false` | Render all notes as compact single-line cards. |
| `--global` | `false` | Restrict search exclusively to global store (`~/.engram/memory.db`). |
| `--local` | `false` | Restrict search exclusively to the project store; mutually exclusive with `--global`. |
| `--ref <REFERENCE>` | None | Filter notes referencing target path or symbol. |
| `--stale` | `false` | Only list notes whose code refs are modified or broken (`[stale-ref]`). |

- **Layered Precedence**: Default queries seamlessly search **both** local repository notes and global preferences (`+0.12` local prior). Local notes shadow colliding global keys. Global notes are marked with `[global]`. `--local` restricts to the project store and never falls back to global.
- **Unicode Retrieval**: Notes are indexed in `memories_fts` using `remove_diacritics 2`, so `bo nho` finds `Bộ nhớ` while bare consonant queries such as `nh` do not.
- **Citation-Lock Verification**: Automatically verifies `memory_refs` anchors (`file#Symbol`, `file:start-end`, `file`) against `.engram/index.db` using FNV-1a 64 hashes. Missing targets are badged with `[stale-ref] [broken-ref]` (`-0.15` ranking penalty), while modified targets are badged with `[stale-ref] [modified-ref]`.
- **Contrastive Directives**: Queries append matching `directive` notes (`always` or domain-matched from query terms) within a `768`-byte budget, preserving `exit 0` on domain-only hits.

---

### Additional Memory Operations

| Subcommand | Syntax | Description |
|---|---|---|
| `touch` | `eg mem touch <KEY> [--global]` | Refresh `anchored_at` (last verified) without incrementing `rev`. |
| `get` | `eg mem get <KEY> [--global]` | Fetch the note and its `rev` count for an exact key. |
| `delete` | `eg mem delete <KEY> [--global]` | Hard-delete a key, cascading to `memory_refs` and `memories_fts`. |
| `export` | `eg mem export [--global]` | Export notes as JSONL to stdout (untrusted-data caveat on stderr). |
| `import` | `eg mem import <PATH> [--force] [--global]` | Restore a JSONL export (use `-` for stdin). Conflicting keys are skipped unless `--force` updates `rev + 1`; imported rows carry `[imported]`. |

---

## Diagnostics and Maintenance

### `eg doctor`
Verify index integrity, versions, parse errors, and changed file ratios.

```bash
eg doctor [--invalidate]
```
Checks `.engram/index.db` integrity, stale file ratio, `symbol_embeddings` coverage (`embedded=N/M`), in-process `engram-judge` registry status, `memory.db` schema (`v7`), and `reuse-allow/` note status.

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
eg session [--json] [--since <UNIX_SECONDS>] [--window <session|1h|24h|7d|30d>] [--engine-only] [--engine-deep] [--compare] [--agent <NAME>] [--session <ID>]
```

- `--json`: Emits the `engram.session/2` document: `calls`, `errors`, `misses`, `stale`, `reliability_pct`, `miss_rate_pct`, `stale_rate_pct`, `p50_ms`, `p95_ms`, `saved_tokens`, `net_saved_tokens`, `src_bytes`, `saved_dollars{low,high}`, `engine{index,judge,memory}`, per-tool `tools[]` (with `p50_ms`, `p95_ms`, `miss_rate_pct`, and `items`, the sum of items returned by successful calls), per-pillar `pillars[]`, a 24-bucket `timeline[]`, `recent[]` (the newest 12 calls in scope, newest first, each with `t`, `tool`, `outcome`, `latency_ms`, `items`, `saved_tokens`, `net_saved_tokens`, `src_bytes`, `dup`, `autobuild_ms`, `mem_keys`, and `stale`), the outcome `funnel`, and the applied `scope`. Without `--json`, prints one summary line.
- `--since`: Keeps journal lines at or after the timestamp. A host passes its session start time.
- `--window`: Selects a preset window (`session`, `1h`, `24h`, `7d`, `30d`) and merges 1-hour / 1-day rollups (`usage.rollup.jsonl`) for `7d` and `30d` windows.
- `--engine-only`: Emits `{ schema, generated_at, engine }` without scanning the usage journal.
- `--engine-deep`: Emits `{ schema, engram_version, generated_at, arch, reuse }` for lazy architecture and reuse cards.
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

- All flags pass through to `eg dashboard`: `--local`, `--refresh-ms <MS>`, `--no-color`, `--recap`, `--lang <en|vi>`, `--theme <dark|light>`.
- The launcher adds no binary: `eg dashboard` remains the single native implementation.

### Native Dashboard (`eg dashboard`)
Launch the interactive 4-screen Story terminal dashboard (`1 Recap`, `2 Replay`, `3 Memory`, `4 Health`) built with Ratatui and Crossterm inside the native Rust binary, with zero network sockets, zero LLM calls, and zero Python dependencies. By default, telemetry is aggregated globally across all repositories (`~/.engram/`).

```bash
eg dashboard [--local] [--refresh-ms 5000] [--no-color] [--recap] [--lang en|vi] [--theme dark|light]
```

- `--local`: Scope telemetry exclusively to the current repository (`.engram/usage.log`) instead of global.
- `--refresh-ms <MS>`: Auto-refresh interval in milliseconds (default: `5000`; `0` disables auto-refresh).
- `--no-color`: Disable ANSI colors in the terminal UI (keeps glyph cues).
- `--recap`: Print the session Recap once to stdout and exit without entering the alternate screen.
- `--lang <en|vi>`: Override UI language (`$ENGRAM_LANG`, `LC_ALL`/`LANG` `vi*`, default `en`).
- `--theme <dark|light>`: Override Soft One color theme (auto-detected from `COLORFGBG` when omitted).

Responsive widths: `< 100` cols (compact), `100..=159` cols (vertical report), `>= 160` cols (report + live feed & activity lanes). Keys: `1-4` screen, `←/→` session, `w` window (`session`/`1h`/`24h`/`7d`), `j/k` row, `n/p` chapter (Replay), `Enter` detail drawer/action, `/` search and `g` global (Memory), `b` run `eg build` into `.engram/` (Recap/Health), `r` refresh, `?` help, `Esc` back/close, `q` quit.

Entries without a live repository identity — deleted repositories, legacy lines, calls that resolved no repository — disappear from the dashboard and are purged from the log at startup, matching `eg usage --global`.

Calls recorded in a linked git worktree fold into the main repository's row instead of adding a second row: the main root is resolved from the worktree's `.git` pointer file, the repository table shows a per-worktree breakdown behind an expandable row, and Recent Queries feed rows keep the worktree name with a `from <main-repo>` note. In global mode the dashboard also treats repository roots under the OS temp directory (`/tmp`, `/private/tmp`, `/var/tmp`, `$TMPDIR`) as scratch identities — probe fixtures and throwaway checkouts never reach the tables, and dashboard start drops their lines from the global journal.

---

## Architectural & Slimming Analysis (`eg arch`)

Run deterministic network analysis over the structural and git co-change graphs to surface dependency cycles (with minimal feedback-arc break sites and automatic file-level fallback under `--path`), coupling hubs, crossing hotspots, `largest files`, and structural slimming candidates.

```bash
eg arch [--focus all|cycles|coupling|drspaces|slim] [--path <dir>] [--diff [--staged | --base <ref>]] [--level package|file] [--limit <N>] [--max-bytes <N>]
```

- `--focus`: Restrict output to one section (`all` by default).
- `--path <dir>`: Scope findings to a repo-relative file or directory prefix.
- `--diff [--staged | --base <ref>]`: Evaluate modified files against cycles, unstable dependencies, missing co-change partners, and newly introduced slimming candidates.
- `--level`: Cycle detection granularity (`package` contracts parent facades by default; `file` inspects raw file cycles).
- `--limit`: Maximum items per section (default `10`).
- `--max-bytes`: Byte budget for output (default `4096`, clamped `256..=32768`).

---

## Model Context Protocol (`eg mcp`)

Serve `eg` as an MCP stdio server over newline-delimited JSON-RPC 2.0.

```bash
eg mcp [--compact]
```

- **Default (Core Surface)**: Exposes the 15 core tools (`build`, `callers`, `callees`, `context`, `imports`, `impact`, `unresolved`, `symbols`, `reuse`, `search`, `arch`, `mem_write`, `mem_query`, `mem_touch`, and `mem_get`).
- `--compact`: Exposes the 10 essential tools (`build`, `callers`, `context`, `impact`, `symbols`, `reuse`, `search`, `mem_write`, `mem_query`, and `mem_get`) with a ~35% smaller schema payload. Compact schemas advertise the core call knobs only (including `hops` on `context`, `diff`/`seed` on `symbols`, `co_change` on `impact`, `confirm` on `mem_write`, and `compact`/`max_bytes` on `mem_query`); niche optional parameters (for example `base`, `staged`, `ref`, `kind`, `local`, `stale`) remain accepted but are not advertised. Use CLI `eg callees`, `eg imports`, `eg arch`, and `eg mem touch` as fallbacks when needed.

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
