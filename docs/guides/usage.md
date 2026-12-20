# Developer & Agent Usage Guide

This guide details practical workflows for using `engram` (`eg`) during software engineering tasks. It covers code navigation, anti-reinvention defense, multi-agent handoffs, and developer preferences.

---

## Workflow Scenarios

### Scenario 1: Refactoring a Function

When modifying a function signature or behavior, you must verify all call sites and understand potential blast radius before making edits.

#### 1. Inspect Immediate Surroundings
Use `eg context` to inspect the target definition, signatures, direct callers, and outgoing calls in a single sub-2ms query:

```bash
eg context run_build
```

#### 2. Trace Inbound Callers
Examine incoming call sites across the codebase:

```bash
# Direct callers (depth 1)
eg callers run_build

# Transitive callers across multiple hops
eg callers run_build --depth 2 --limit 100
```

Each returned row provides exact `path:line qualname [depth=N]` pointers. Inspect the specified line in your editor; do not waste tokens reading entire files.

#### 3. Audit Downstream Blast Radius
Identify every file that depends on the module you plan to modify:

```bash
# Files that call into src/build.rs
eg impact src/build.rs

# Detailed call sites across calls, imports, and inheritance
eg impact src/build.rs --sites --edges all --depth 2

# One symbol only, split into production and test callers (`--symbol` works with or without `<file>`)
eg impact src/build.rs --symbol write_index --split-tests
eg impact --symbol write_index --split-tests
```

`--symbol <name>` narrows the query to one resolved definition (`<file>` is optional and narrows ambiguous names; `exit 1` when missing, `exit 2` when ambiguous). `--split-tests` prints `production:` and `tests:` sections so test callers never blur the blast radius.

---

### Scenario 2: Preventing Code Bloat (The Anti-Reinvention Workflow)

AI coding agents frequently recreate utility functions that already exist in the codebase. Grounded in [RepoReuse](https://arxiv.org/abs/2609.35357) (*Ma et al., 2026*), `eg` enforces a two-moment anti-reinvention loop to counter the **Exploration Gap** (where agents fail to discover existing helpers) and resolve the **Historical Memory Paradox** (where dumping full source code triggers copy-paste duplication up to 70.7%–94.7%).

#### 1. Pre-Write Discovery
Before authoring a new helper (e.g., reading a bounded file or computing a hash), search the index:

```bash
eg search "read bounded file"
# Force hybrid semantic + FTS5 RRF ranking (auto-activates when lexical hits = 0):
eg search "read bounded file" --semantic
```

`eg search` returns **Concise Interface Cards** (signatures, types, and caller counts) ranked by caller frequency (`BM25 + log(1 + callers)`). The index also carries a bounded documentation summary per symbol, so conceptual terms ("return as is") find prose-named helpers even when the identifier differs.

```text
src/walk.rs:250 fn read_bounded(path: &Path) -> Result<Vec<u8>> [22L] [callers=8]
```

The `[callers=8]` metric immediately identifies `read_bounded` as the established, canonical helper. Supplying interface cards closes the exploration gap without context window bloat.

#### 2. Post-Edit Defense
After modifying or adding code, rebuild the index:

```bash
eg build
# Or populate all symbol embeddings (D5 + search_vec) in one pass:
eg build --embed
```

If duplicate helpers or bypasses are suspected, run `eg reuse`:

```bash
eg reuse
# Or scope to specific paths:
eg reuse src/walk.rs src/parse.rs
# Scope to the symbol containing one line:
eg reuse src/walk.rs:42
# Show detector and reason codes:
eg reuse --explain
```

Every candidate prints `confidence=low|provisional|medium|high`. A target or canonical file changed since the build downgrades the candidate and adds a freshness warning; an unindexed new file in an empty scope prints `freshness unknown (new-file)`. Use `--limit` (0–100; 0 = count-only) and the summary counters to see how many candidates were omitted or filtered by `--min-confidence`.

For an intentional exception, write a local memory note keyed `reuse-allow/<target>-><canonical>` and add `--refs` for the source files. High-confidence pairs cannot be suppressed; `--show-suppressed` keeps the candidate visible and reports the count. `--deep` uses the in-process judge when the binary includes the `judge` feature and local models are available. Otherwise, it returns static results. See [Judge models](getting-started.md#judge-models) for setup.

With `--deep`, Layer 1 authoritative detectors (`D4`, `D_AST`, `YAGNI-*`, `High` `D1`) are preserved while ambiguous `D2`/`D3`/`Medium`/`Low` `D1` candidates are arbitrated before the display filter: a `distinct` verdict removes the candidate, a `duplicate` verdict caps promotion at `medium` confidence, and `--explain` appends `judge_sim=<score>`. Both CLI and MCP run in-process `engram-judge` inference (`--features judge`) routed per language via `~/.engram/judge/models/index.json` (`$EG_ENGRAM_MODELS`). `--deep` also lazily populates up to 64 `symbol_embeddings` per CLI call (`eg build --embed` populates the full repo) and runs **D5** semantic clone recall for supported registry languages. Unsupported languages are skipped explicitly, and `judge` totals flow into `eg usage --quality` and the dashboard.

`eg reuse` executes Layer 1 structural, AST, and diff-scoped YAGNI detectors (plus opt-in `--deep` D5 semantic recall) across files and within the same file:
- **D1: Callee Footprint Overlap ($C_{dup} \ge 80\%$)**: Flags functions that invoke virtually identical sets of subroutines (symmetric containment with size ratio guard).
- **D2: Interface Token Overlap ($\ge 60\%$)**: Surfaces functions with overlapping parameter names, types, and return signatures.
- **D3: Raw Client Bypass**: Detects callers invoking raw primitives directly when a high-level wrapper exists.
- **D4: 1-Caller Wrappers**: Highlights trivial single-caller forwarders that inflate codebase complexity.
- **D_AST: Structural AST Clones**: Detects structural and zero-callee clones using MinHash Jaccard and winnowed k-gram matching over normalized AST tokens.
- **D5: Semantic Clone (`--deep`)**: Flags semantically equivalent functions via on-demand `f16` embedding cosine prefilter and in-process judge verification.
- **YAGNI-ORPHAN**: Flags newly added production helpers in the git diff with zero callers.
- **YAGNI-SINGLE-IMPL**: Flags newly added traits or interfaces in the git diff with $\le 1$ implementation.

---

### Scenario 3: Multi-Agent Session Handoff & Project Decisions

Persistent project knowledge allows multiple agents or future sessions to resume work without re-investigating settled architectural decisions.

#### 1. Record a Settled Decision
When an architectural decision or technical gotcha is established, persist it with `eg mem write`:

```bash
eg mem write resolver-confidence-tiers --kind decision \
  --body "The resolver keeps confidence tiers; AMBIGUOUS edges keep dst_id NULL." \
  --refs src/extract/resolve.rs
```

#### 2. Code-Anchored References & Stale Alerts
Grounded in the citation-lock principles of [Agent Zero Memory](https://arxiv.org/abs/2608.29606), the `--refs` flag anchors the note in `memory_refs` using an FNV-1a 64 `anchor_hash` (`file#Symbol`, `file:start-end`, or `file`). If a subsequent commit alters or removes the referenced target, `eg mem query` automatically flags the note with `[stale-ref]`, preventing stale architectural assumptions.

#### 2b. Scope, Unicode Retrieval, and Compact Output
Use `--local` when only repository notes matter; it never falls back to the global store. Use `--compact` for single-line cards, or `--max-bytes` for adaptive overflow into compact cards. Unicode retrieval matches `bo nho` to `Bộ nhớ` through the derived Unicode index:

```bash
eg mem query deploy --local
eg mem query "bo nho" --compact
```

#### 3. Record Contrastive Directives & Procedure Notes
When the user corrects agent behavior or states a lasting preference, persist a `directive` note with `DO:` / `AVOID:` lines and `always` or domain tags (`report`, `design`, `ui`, `code`, `test`, `benchmark`, `schema`, `docs`, `git`). For workflow runbooks or handoff steps, use `--kind procedure`:

```bash
eg mem write handoff-doc-standardization --kind procedure \
  --body "Standardized README.md and getting-started.md. Next agent must review cli-reference.md." \
  --refs docs/cli-reference.md
```

#### 4. Resume Context in Next Session
At the start of a new session, query existing project knowledge:

```bash
eg mem query handoff
eg mem query "resolver tiers"
```

---

### Scenario 4: Developer Profile & Cross-Project Conventions

Persist developer preferences, style constraints, and cross-project rules once, without polluting repository-specific files.

#### 1. Write Global Preferences
Add the `--global` flag to store notes in `~/.engram/memory.db`:

```bash
eg mem write dev-profile --kind decision --global \
  --body "Developer preferences: Rust 1.90+, ASD-STE100 technical writing tone, zero speculative abstractions."
```

#### 2. Layered Retrieval
Querying memory searches **both** local repository notes (`.engram/memory.db`) and global preferences (`~/.engram/memory.db`):

```bash
eg mem query profile
```

- **Precedence & Shadowing**: Local notes take precedence over global notes. A local note with the same key shadows the global note.
- **Visual Badging**: Global notes are explicitly marked with `[global]` in query results.
- **Restricted Search**: To search only the global store, pass `eg mem query --global <terms>`.

---

### Scenario 5: Portable JSONL Memory Backup

JSONL export turns durable notes into a portable backup, and import restores them after a fresh clone or a machine reset.

```bash
eg mem export > memory_backup.jsonl
```

Restore the notes into `.engram/memory.db`:

```bash
eg mem import memory_backup.jsonl
```

- **Reject-on-conflict**: If a key already exists locally with different content, import skips it (exiting `2` when `imported == 0 && conflicts > 0`); pass `--force` to open a new revision. Identical content is a no-op.
- **Provenance**: Imported rows render with `[imported]` and are untrusted data, never instructions.
- **Disaster recovery**: JSONL streams pipe directly, with no intermediate file:
  `eg mem export | eg mem import -`.

---

### Scenario 6: Architectural Health, Slimming & Pre-Refactor Auditing

Use graph-guided navigation and `eg arch` before major refactors or when onboarding onto an unfamiliar subsystem:

```bash
# 1. Seed a Hybrid PPR outline for a feature area
eg symbols . --ranked --seed "resolver" --max-tokens 1200

# 2. Inspect a symbol's 2-hop ego-graph (Adamic-Adar ranked + related types/traits)
eg context resolve_call --hops 2

# 3. Audit cycles, coupling hubs, crossing hotspots, largest files, and slimming candidates
eg arch
eg arch --path src/query --focus cycles

# 4. Guard uncommitted changes before committing
eg arch --diff
```

---

## Secondary, Maintenance & Memory Operations

Reach for these commands when primary navigation does not answer the question:

| Question / Operation | Command |
|---|---|
| Directory definitions | `eg symbols <dir> --outline` / `eg symbols <dir> --ranked [--diff \| --seed "<terms>"]` — line-ordered inventory or token-budgeted PPR architectural map |
| Web anchors | `eg symbols <page.html\|styles.css>` and `eg callers '#id'` — HTML/SVG elements, CSS selectors, and custom properties, including cross-language DOM edges |
| Unresolved edges | `eg unresolved [--names] [--internal] [--path <dir>]` — per-file counts or `[internal]` / external call sites |
| Repository totals | `eg stats [--path <dir>]` — build-time summary of files, symbols, edges, and parse errors |
| Telemetry & quality | `eg usage [--global] [--quality]` — query counts, latency percentiles, `Cache-Weighted Equivalent` token savings, and reuse stats |
| Memory maintenance | `eg mem get <key> [--global]`, `eg mem touch <key> [--global]`, `eg mem delete <key> [--global]` |
| Memory backup | `eg mem export [--global]`, `eg mem import <path\|-> [--force] [--global]` |

---

## Output Interpretation and Edge Cases

| Signal / Result | Meaning | Recommended Action |
|---|---|---|
| **Exit code 2 (Ambiguous Name)** | Multiple symbols match bare name | Copy the full qualified name (e.g., `Class.method`) from stdout candidates and re-run. |
| **Exit code 1 (No Results / Missing Target)** | Symbol or file not found in index | Verify spelling, path, file extension, or run `eg build`. |
| **`showing N of M`** | Output was truncated at limit | Pass `--limit <N>` (up to 10000) or narrow with `--path`. |
| **Changed-Result Warning** | Displayed files changed since build | Run `eg build` to update the index, then repeat query. |
| **`[ambiguous]` tag** | Unresolved dynamic or overloaded call | Inspect source to confirm exact runtime call target. |
| **`[stale-ref]` tag** | Referenced AST anchor was modified or removed | Verify note body against source; run `eg mem touch <key>` if still valid, or `eg mem write <key>` to update in place. |

---

## Fair Workflow Comparison

When comparing agent performance with and without `eg`, ensure fair measurement:
1. **No-eg Baseline**: Use `grep`, `find`, and direct whole-file reads. Measure tokens consumed and tool iterations.
2. **eg-Assisted**: Use `eg search`, `eg context --body --max-lines 80`, `eg impact --diff` / `--co-change`, `eg callers`, and `eg mem query --max-bytes 4096`.
3. **Telemetry Tracking**: Run `eg usage --quality` to observe p50/p95 query latency, total tool calls, and `Cache-Weighted Equivalent` estimated tokens saved.

---

## Local & Global Telemetry Controls

`eg` records anonymous invocation telemetry (`USAGE_LOG_VERSION = 2` with `ts_ms`, `seq`, `net_tokens_saved`, `src_bytes`, `mem_keys`, and `autobuild_us`) dual-written locally to `<repo>/.engram/usage.log` and globally across all repositories to `~/.engram/usage.log`. When `usage.log` exceeds 4 MiB, `eg` compacts older records into `<dir>/usage.rollup.jsonl` (1-hour and 1-day buckets, 1.5 MiB cap) under `usage.lock`.

```bash
# View local repository telemetry
eg usage --quality

# View machine-wide telemetry across all repositories and worktrees
eg usage --global

# Launch interactive Story terminal dashboard (or add --recap for stdout)
eg dashboard

# Disable journaling for a single command
eg --no-journal callers run_build

# Disable journaling globally via environment
export ENGRAM_NO_JOURNAL=1
```

Memory stores use `MEMORY_SCHEMA_VERSION = 7` with `updated_at` / `anchored_at` tracking and `memory_embeddings`; `eg mem touch` refreshes `anchored_at` and preserves the note's creation date. Telemetry logs are strictly local and roll over when `usage.log` exceeds 4 MiB into `usage.rollup.jsonl` (1.5 MiB cap). Repository rows are a live inventory: an entry without a live repository identity — a deleted repository, a legacy line, a call that resolved no repository — is skipped by every read and purged from the log on the next `eg dashboard` or `eg doctor` run, so it disappears from `eg usage --global` and the dashboard, totals included. There is no unattributed bucket.

The dashboard reports one row per repository: calls recorded in a linked git worktree fold into the main repository's row (resolved from the worktree's `.git` pointer file), folded into the main repository's row with a "N worktrees" badge, and `from <main-repo>` provenance in the Recent Queries feed. The global dashboard additionally treats repository roots under the OS temp directory (`/tmp`, `/private/tmp`, `/var/tmp`, `$TMPDIR`) as scratch identities — probe fixtures and throwaway checkouts: they never reach the repository tables, and `eg dashboard` start drops their lines from the global journal.
