---
name: engram-first
description: >-
  Routing policy for code agents with the eg code index available. Query eg
  (CLI or MCP engram) first for callers, callees, impact, call paths,
  symbol surroundings, imports, helper search, duplicate detection, and memory.
  Not for pure semantic/non-repo questions or cross-module DTO/enum duplication
  or Fowler smell refactor plans.
---

# engram-first Routing Policy

Prefer `engram` MCP tools over shell CLI when configured. Run `eg --help` for full CLI flag reference (or see `docs/guides/usage.md` in the `engram` repo).

## Pillar 0: Contrastive Directives & Env Reminders (Durable Memory)
When the user corrects agent behavior, states a lasting preference, or reminds where workstation auth/env/config lives, persist it immediately via `mem_write` (`eg mem write <key> --kind directive|gotcha --tags ... --body ... [--global]`):
- **Tags**: `always` for universal rules, or domain tags (`report`, `design`, `ui`, `code`, `test`, `benchmark`, `schema`, `docs`, `git`) for scoped rules.
- **Body**: Write concise contrastive clauses using `DO: ...` and `AVOID: ...` lines for `directive`, or `source <file>` + var names only for `gotcha` (never write raw secret values).
- **Scope**: Pass `global: true` (`--global`) for cross-project habits and workstation env/auth locations; omit for repository-specific rules.

## Pillar 1: Graph Navigation First (Pre-Read)
Query `eg` before reading whole files or running repo-wide greps; read only pointed `path:line` ranges.
For `1–2` known short files (`<= 800` lines) with no caller/reuse lookup needed, read directly instead of calling `eg` (never skip Compliance Gate checks when `.engram/index.db` exists).

| Intent | Command / Tool | Notes |
|---|---|---|
| Index currency | `eg build` | Rebuild after source edits (carries forward existing `symbol_embeddings`). |
| Inbound callers | `eg callers <name> [--depth N]` | `path:line qualname`; `--depth N` for transitive callers. |
| Outbound calls | `eg callees <name> --depth N` | Outgoing resolved call closure (CLI fallback on `--compact` MCP). |
| Traceback / stack frame | `eg context <path:line...> --body --max-lines 60` | Batch every traceback frame in one call; returns def, signature, bounded body, callers/callees. |
| Symbol context | `eg context <name...> [--body] [--hops 1\|2] [--max-lines N] [--max-bytes N]` | Definition, signature, optional bounded body, callers/callees (`--hops 2` for heterogeneous 2-hop hubs and related types/traits), inter-seed `bridges:` (direct, 2-hop, shared caller/type), and 0/1-hop anchored `gotcha`/`decision` notes (batch up to 20 symbols). |
| Symbol blast radius | `eg impact [<file>] --symbol <name> --split-tests` | Callers of one symbol, split into `production:` and `tests:` rows. |
| File blast radius / diff | `eg impact <file> [--co-change]` / `eg impact --diff [--staged \| --base <ref>] [--co-change]` | Caller files; `--diff` classifies modified/added symbols and lists affected tests; `--co-change` (`co_change: true` in `mcp --compact`) appends git co-change pairs. |
| File imports | `eg imports <file>` | Outbound resolved imports (CLI fallback on `--compact` MCP). |
| File/dir inventory | `eg symbols <path> [--outline]` | Definition inventory and signatures (`--outline`). |
| Architectural map (Turn 1) | `eg symbols <dir> --ranked [--diff] [--seed "<terms>"] [--max-tokens 1200]` | Token-budgeted Personalized PageRank (PPR) outline of key symbols (with import + git co-change propagation) and anchored notes (`ranked: true` in MCP). |
| Architecture & slimming | `eg arch [--diff] [--focus cycles\|coupling\|drspaces\|slim]` | On-demand refactoring/slimming pack: contracted SCCs + minimal break edges (auto file-level under `--path`), coupling hubs, crossing hotspots, `largest files`, and pass-through/single-impl/feature-envy candidates. |

- **Bootstrap & Worktrees**: A missing-index answer (exit `1`, "run eg build") means run `eg build` once, then repeat the query. Agent shells (or `EG_AUTO_BUILD=1`) automatically build missing indexes and refresh stale ones once per query (`EG_AUTO_BUILD=0` to disable). In linked git worktrees, always pass `root=<worktree_path>` to `engram` MCP tools; `.engram/memory.db` is shared automatically with the main repository. Background embedding (`bg_embed`) runs in-process inside `eg mcp` ONLY for the main git repository (`is_main_git_repo`); linked git worktrees stay on pure-Rust Layer 1 (unless `--deep` is explicitly passed).

**Command Boundaries (do not cross):**
- `search` / `mem_query`: pass `terms` (never `query`). `search '<terms>' [--semantic]` combines FTS5 BM25 + dense `search_vec` RRF (auto-activating semantic fallback on 0 lexical hits when `symbol_embeddings` are populated via `eg build --embed`).
- `context` / `callers` / `callees <name>`: exact symbol/qualname (or `path:line` pointer) — never a file path or sentence.
- `symbols <path>`: file or directory path — never a symbol name.
- `impact [<file>]`: a file path or `--symbol <name>` (pass both to narrow ambiguous names).

## Stop-and-Answer Budget
- **Budget**: run `1–2` targeted graph queries per question, verify exact lines only when the answer depends on them, then answer.
- **No chains**: never chain `eg impact` + `eg callers` + `grep_search` for one question. Pick the narrowest query (`--symbol`, `path:line` batch) and stop.
- **Stop**: once the question is answered, stop querying. Do not re-run identical lookups or re-read already-verified ranges.

## Pillar 2: Anti-Reinvention
- **Pre-Write**: Run `eg search '<terms>' [--max-bytes 2048]` before authoring helpers; reuse high-`[callers=N]` canonicals.
- Verify the matching helper against the source and call it from the new code.
- **Post-Edit**: Run `eg reuse [edited_files] [--deep]` (`eg reuse` runs diff-scoped YAGNI + structural checks automatically whether `paths` are omitted or scoped to edited files; `--deep` lazily populates `symbol_embeddings`, runs Layer 2 `D5` + gray-zone arbitration with co-branch/domain-role vetoes, and surfaces anchored `decisions (N):`). Record intentional duplicates via `mem_write` key `reuse-allow/<target>-><canonical>` with `--refs` and `confirm: true` (`--confirm`).

## Pillar 3: Project Memory Lifecycle
- **Pre-Task**: Run `eg mem query "<terms>" --limit 5 --max-bytes 2048 [--compact]` (or `--ref <path_or_symbol>`, `--stale`, `--limit 10` for orientation), including before claiming missing auth, env vars, or tool setup; local queries automatically expand 1 hop across `index.db` call/import/inherit/co-change neighbors and fuse `memory_embeddings` semantic cosine (`--features judge`). Cite matching decisions/gotchas/directives. `mem_get`, `compact`, and `max_bytes` are all available in `eg mcp --compact`; for `mem_touch` on `--compact` MCP hosts, use CLI `eg mem touch <key>`.
- **`[stale-ref]` Refresh**: `--compact` queries and prompt recall preserve `[stale-ref]` (`[modified-ref]` / `[broken-ref]`) tags. Lifecycle hooks automatically surface stale notes anchored to edited files at the post-edit checkpoint and drain at most `1` orphaned `[broken-ref]` note per session on Turn 0. Verify against source: run `eg mem touch <key>` (`mem_touch`) if still accurate, `eg mem write <key> ...` (`mem_write`) if outdated, or `eg mem delete <key>` if obsolete — always copying the exact `key=` value.
- **Memory Key verbatim**: row headers print `key=<bare-key> r<rev> ...`. Copy the exact `key=` value into `mem_write`, `mem_touch`, or `mem_get`; never retype or rephrase it.
- **Post-Fix**: Capture non-obvious bugs/decisions/directives via `eg mem write <key> --kind decision|gotcha|fact|procedure|directive --body <prose> [--tags ...] [--refs ...] [--global]`. Bounded JIT self-heal: `<= 1` stale-note repair per turn.

## Trust Contract & Verify-Once-and-Stop
- **Candidates, Not Proof**: Resolved rows (`callers`, `callees`, `context`, `imports`, `impact`, `symbols`, `search`) and candidate outputs (`reuse`, `unresolved`, `mem query`, `mem get`) cover only the indexed, resolved subset.
- **Empty / Stale Fallback**: On `not indexed` or stale warnings (when `EG_AUTO_BUILD=1` is off or auto-build fails/hits the file cap), run `eg build` once and retry. If `eg` still returns empty (dynamic dispatch, untyped attributes, external libraries, non-code/generated files), fall back to `rg`/`fd` and bounded reads and state the reason concisely.
- **When to Verify Source**: Verify against source or grep when output is candidate-only, capped (`showing N of M`), ambiguous (exit 2: re-query with full qualname), conflicting with source, or requires behavioral/safety/edit evidence.
- **Staleness**: Rebuild immediately (`eg build`) after edits or when warned of changed files.
- **Verify-Once-and-Stop**: Do not repeat identical `eg` lookups or re-verify already-checked source lines. Once acceptance criteria and verification pass, stop immediately.
