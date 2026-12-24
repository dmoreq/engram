# Agent Integration & Model Context Protocol (MCP)

This document provides setup instructions for integrating `engram` (`eg`) with AI coding agents, including Claude Desktop, Cursor, and Antigravity.

---

## Architecture Overview

```mermaid
sequenceDiagram
    participant Agent as AI Agent (Claude/Cursor/AGY)
    participant MCP as eg mcp (stdio JSON-RPC)
    participant DB as .engram/index.db + memory.db
    participant Judge as engram-judge (in-process)

    Agent->>MCP: tools/call (eg_context / eg_search)
    MCP->>DB: query (< 2 ms; auto-build if EG_AUTO_BUILD=on)
    DB-->>Agent: path:line pointers + [callers=N]
    Agent->>MCP: tools/call (reuse with deep=true)
    MCP->>Judge: In-process similarity and semantic clone checks
    Judge-->>MCP: verdict
    MCP-->>Agent: reuse findings
```

`eg` serves AI agents via the Model Context Protocol (MCP) over standard input/output (stdio) using newline-delimited JSON-RPC 2.0.

```text
+-----------------------+                    +------------------------------------+
|                       |  stdio (JSON-RPC)  |          engram (eg)          |
|    AI Coding Agent    | -----------------> |  - In-process SQLite AST Graph     |
| (Claude/Cursor/AntiG) | <----------------- |  - Real-Time Anti-Reinvention      |
|                       |  compact response  |  - Zero-Token Layered Memory       |
+-----------------------+                    +------------------------------------+
```

- **Zero Background Daemons**: The host agent spawns the `eg mcp` process on demand.
- **Zero Runtime Network Access**: Operates 100% locally and offline.
- **Strict Confinement**: Reads repository code; writes exclusively to `.engram/` or `~/.engram/`.

---

## 1-Click Automated Setup

Running `./scripts/install.sh` from the repository root automatically discovers and configures all supported active agents on your system (Gemini CLI, Antigravity, Grok Build, Zcode, OpenCode, Zed, Claude Code, Claude Desktop, and Codex), installs the `engram-first` skill, and injects routing rules:

```bash
./scripts/install.sh
```

With `eg` already on your `PATH`, run `bash scripts/install.sh --skip-build` from the checkout. For Cursor, use the [manual setup](#2-cursor).

### After Upgrading the Binary

A running MCP server keeps the binary image it started with, so an upgrade does
not reach it. Restart the sessions that host `eg mcp` after every install:

```bash
pkill -f 'eg mcp'
```

Hosts respawn the server on the next tool call. Until that happens, usage lines
keep whatever the old build wrote, and one agent can appear under two names in
`eg usage` and the dashboard.

### First-Call Indexing (Lazy Build)

`eg` never creates an index unless its host opts in. The installer sets
`EG_AUTO_BUILD=1` on every MCP registration it writes (Claude, Codex, Grok
Build, Zcode, OpenCode, Zed, Gemini, and Antigravity), so a new repository is
indexed on the first tool
call instead of answering exit `1` until a human runs `eg build`.

| Variable | Default | Behaviour |
|---|---|---|
| `EG_AUTO_BUILD` | unset (`agent` auto) | `1` or `true` allows one synchronous `eg build` when a query finds no `.engram/index.db` (exit `1`), a schema-skewed `.engram/index.db` (exit `5`, atomic replace), or a stale/missed file or symbol, then retries the query once. When unset, agent shells with a recognized launcher marker default to enabled; human shells remain opt-in. Set `0` to disable explicitly. |
| `EG_AUTO_BUILD_MAX_FILES` | `50000` | Upper bound on indexed files for a lazy build. A larger tree skips the build and keeps the original exit `1` / `5` answer. |

`.engram/memory.db` schema skew (exit `5`), corruption (exit `3`), and a busy build lock (exit `4`) never rebuild. A failed build is swallowed, so the caller still sees the original exit `1` or `5`. The build uses the normal build path: writes stay inside `.engram/`, with no daemon, watcher, or network access.

A manual registration adds the variable itself:

```json
{
  "mcpServers": {
    "engram": {
      "command": "eg",
      "args": ["mcp", "--compact"],
      "env": { "EG_AUTO_BUILD": "1" }
    }
  }
}
```

In an interactive shell, scope it to one command instead of exporting it
globally: `EG_AUTO_BUILD=1 eg context <name>`.

---

## Manual Host Configuration

If you prefer to configure agents manually, add `eg` to your agent host's configuration file.

### 1. Claude Desktop
Add to `claude_desktop_config.json` (located at `~/Library/Application Support/Claude/` on macOS or `%APPDATA%\Claude\` on Windows):

```json
{
  "mcpServers": {
    "engram": {
      "command": "eg",
      "args": ["--root", "/path/to/your/repository", "mcp"]
    }
  }
}
```

### 2. Cursor
Add to `.cursor/mcp.json` in your workspace root:

```json
{
  "mcpServers": {
    "engram": {
      "command": "eg",
      "args": ["--root", "${workspaceFolder}", "mcp"]
    }
  }
}
```

### 3. Antigravity / Gemini CLI
Add to `antigravity.json` in your project or global configuration directory:

```json
{
  "mcpServers": {
    "engram": {
      "command": "eg",
      "args": ["--root", ".", "mcp"]
    }
  }
}
```

---

## MCP Tools Reference

### Default Core Surface (15 Tools) & Compact Surface (`--compact`, 10 Tools)

By default, `eg mcp` exposes 15 high-ROI tools focused on navigation, architectural analysis, anti-reinvention, and persistent memory (every tool also accepts an optional `root` string parameter to target a specific repository for that call; if `rootUri` was omitted, `eg mcp` falls back to `roots/list` or infers the root from `file`/`path`/`paths[]`/`refs`; a root taken from `--root`, the launch directory, `rootUri`, or `roots/list` is final, while an inferred root is re-inferred on each call that names a path, so one server shared by several projects follows each call). Pass `--compact` to expose only the 10 essential agent tools (`build`, `callers`, `context`, `impact`, `symbols`, `reuse`, `search`, `mem_write`, `mem_query`, `mem_get`):

| Tool Name | Parameters | Responsibility |
|---|---|---|
| `build` | `force?`, `max_parse_error_rate?`, `embed?` | Rebuild local AST index (~0.02s incremental; carries forward unchanged `symbol_embeddings`; optional `embed` pre-computes vectors) |
| `callers` | `name`, `depth?`, `limit?` | Find incoming caller sites |
| `callees` | `name`, `depth?`, `limit?` | Trace outgoing function calls |
| `context` | `name?`, `names?`, `limit?`, `body?`, `max_lines?`, `max_bytes?`, `hops?` | 1-call definition, optional bounded body, callers, callees, and `hops=2` Adamic-Adar ego-graph (`names[]` batches up to 20 symbols) |
| `impact` | `file?`, `diff?`, `staged?`, `base?`, `symbol?`, `sites?`, `depth?`, `edges?`, `co_change?`, `split_tests?`, `limit?` | Reverse dependency analysis; `symbol` narrows to one definition, `split_tests` separates `production:`/`tests:` rows |
| `imports` | `file`, `limit?` | Outbound resolved imports |
| `unresolved` | `names?`, `internal?`, `path?`, `limit?` | Unresolved edge sites (`[internal]` flags index-known resolver gaps; excluded from `--compact`) |
| `symbols` | `file`, `outline?`, `ranked?`, `diff?`, `seed?`, `max_tokens?`, `limit?` | File/directory definitions (`[NL]`), signatures, or Hybrid PPR architectural map (`ranked`, `diff`, `seed`) |
| `search` | `terms`, `limit?`, `max_bytes?`, `semantic?` | Discover symbols with interface cards, `[NL]`, `[callers=N]`, and optional/auto-fallback hybrid semantic RRF |
| `arch` | `focus?`, `path?`, `diff?`, `staged?`, `base?`, `level?`, `limit?`, `max_bytes?` | Network analysis: contracted SCC + FAS break sites, Martin coupling, crossing hotspots, `largest files`, and structural slimming (excluded from `--compact`) |
| `reuse` | `paths?`, `all?`, `limit?`, `min_confidence?`, `explain?`, `show_suppressed?`, `deep?` | Anti-reinvention scan, allowlist visibility, and optional `--deep` Layer 2 arbitration + D5 |
| `mem_write` | `key`, `body`, `kind`, `tags?`, `refs?`, `global?`, `confirm?` | Persist architectural decisions, gotchas, facts, procedures, and contrastive directives (`kind`: `decision\|gotcha\|fact\|procedure\|directive`); `--refs` enforce write-time path hygiene unless `confirm=true`; `confirm=true` is required for `reuse-allow/` over MCP |
| `mem_query` | `terms?`, `all?`, `kind?`, `limit?`, `global?`, `ref?`, `local?`, `max_bytes?`, `compact?`, `stale?` | Zero-token layered memory search; Unicode-aware with adaptive `--max-bytes` budget, `--compact` cards, and `--stale` ref filter |
| `mem_touch` | `key`, `global?` | Refresh `anchored_at` (last verified) without revision churn |
| `mem_get` | `key`, `global?` | Show note and `rev` count for one exact key |

*Note*: `doctor`, `usage`, `stats`, and memory maintenance subcommands (`mem delete`, `mem export`, `mem import`) are reserved for the CLI. On `--compact` MCP hosts, `context.hops`, `symbols.diff`/`symbols.seed`, `impact.co_change`, `mem_get`, `compact`, `max_bytes`, and `mem_write.confirm` are built in; `callees`, `imports`, `unresolved`, `arch`, and `mem_touch` are excluded from `--compact` (use CLI `eg callees`, `eg imports`, `eg unresolved`, `eg arch`, and `eg mem touch` as fallbacks when needed).

Compact schemas advertise the core call knobs only (about 35% smaller payload, including `co_change` on `impact`). Optional niche parameters remain accepted if a host already passes them. Memory row headers print `key=<bare-key>`; copy that value verbatim into `mem_write`, `mem_touch`, and `mem_get`.

---

## Real-Time Response Telemetry

Every MCP tool response appends an execution telemetry footer:

```text
eg: 1.2ms | 2 items | ~3.8k tokens saved vs file reads
```

This footer reflects:
- **Execution Latency**: Wall-clock execution time inside `eg` (consistently sub-2ms for SQLite graph lookups).
- **Estimated Token Savings**: Tokens saved compared to dumping raw file contents to locate the same symbol or call site.

Check aggregate session statistics via the CLI:

```bash
eg usage --quality
```

### Session Tagging

Export `ENGRAM_SESSION` before a work session to attribute its calls and memory
writes to one bucket:

```bash
export ENGRAM_SESSION=refactor-auth-3
```

Without it every call is filed under one synthetic session, so the dashboard's
Session Recall Rate has nothing to divide. The tile shows a dash and asks for the
tag when no call carries one.

### Unattributed Calls

A call that resolves no repository is not journaled at all: without an
identity there is no `.engram/` location to write to, and an unattributable
line would only surface as a ghost row. Legacy journal lines that predate
repository attribution (and relative-path test artifacts) are removed from the
log by the pruner on the next `eg dashboard` or `eg doctor` run and skipped by
every reader, so no `(unattributed)` bucket exists anywhere.

### Agent Attribution

Each journal line records which agent invoked `eg`. Detection reads the MCP
handshake name first, then `ENGRAM_AGENT`, then the markers the agent CLIs
export to the shells they spawn: `CLAUDECODE` (claude-code), `CODEX_TOOL_CALL_ID`
(codex), `ZCODE_MANAGED_PACKAGE`, `ZCODE_APP_VERSION`, `ZCODE_PROCESS_LABEL`
(zcode), `OPENCODE_CLIENT` (opencode), `ANTIGRAVITY_AGENT` (antigravity), and
`ZED_ENVIRONMENT=worktree-shell` (zed). Only a marker's presence is read, never
its value. When nothing matches, the line falls back to `agent: "user"` —
a human terminal or an unidentified invoker; the dashboard tags that fallback
with hover help, and `ENGRAM_AGENT=<name>` labels it precisely going forward.

### Session Sidebar

A host pane shows engram's effect on the current session in three layers:

| Layer | Owns | Location |
|---|---|---|
| Core | All aggregation and token coefficients | `eg session --json` (`engram.session/2`) |
| View model | JSON to KPI rows and warning thresholds | `integrations/shared/session-view.ts` |
| Host adapter | Poll timer, pane lifecycle, host-only signals | `integrations/antigravity/engram-sidebar/` |

- **Antigravity UI Sidecar & Lifecycle Steering** ([`integrations/antigravity/engram-sidebar/`](../../integrations/antigravity/engram-sidebar/README.md)):
  - **Sidecar (`sidecars/engram_sidebar/`)**: `sidecar_sdk` web pane (`SIDECAR_UI_ENTRYPOINT_AUX_PANE`) rendering four tabs (**Overview**, **Evidence**, **Engine**, **Tools**), live in-flight progress, subagent aggregation (`+N sub`), `session|1h|24h|7d|30d` windows, `POST /api/build` (`Rebuild Index`), and a toggleable compact Capsule strip in Light and Dark themes.
  - **Lifecycle Hooks (`hooks.json`, `hooks/hook.mjs`)**: handles `SessionStart`, `PreToolUse`, `PostToolUse`, `PreInvocation`, and `Stop`. Injects a Turn-0 MCP routing card when `.engram/index.db` is present, soft-redirects pure symbol `rg`/`grep_search` lookups with inline `eg search` results (allowing immediate retry; configurable via `ENGRAM_STEER_ARM`), defers post-edit `reuse`/`impact` reminders until verification commands, and enforces a one-shot `Stop` backstop (`continuationActive`-safe) for unverified code edits.
  - **Sync & Diagnostics**: `scripts/sync-sidebar-view.sh` transpiles shared view-model modules to ES2022 `.mjs` files inside `integrations/antigravity/engram-sidebar/shared/` and `integrations/hooks/shared/` (`--check` fails on drift); `scripts/diagnose-sidecar.sh` verifies the plugin symlink, `engram.session/2` schema, and hook/sidecar test suites.
  - **Headless Lifecycle Steering Hooks (`integrations/hooks/steer-hook.mjs`)**: Zero-UI, zero-network Node ESM hook adapter for Claude Code (`~/.claude/settings.json`) and Codex (`~/.codex/hooks.json`) sharing the stripped ES2022 modules copied to `~/.engram/hooks/shared/`.
  - **Hook deployment (`scripts/deploy-hooks.mjs`)**: `scripts/install.sh` calls it to stage the bundle, smoke-test it with real payloads, back up the previous copy under `~/.engram/backups/monitor/`, and swap it in. A bundle that fails the test never replaces the live one. Claude Code also gets `SubagentStart` (a routing card for each code subagent) and `PostToolUseFailure` hooks.
  - **Other automatically configured hosts (Claude Code, OpenCode, Zed, Codex, Grok, Zcode)**: receive MCP (`eg mcp` / `eg mcp --compact` with `EG_AUTO_BUILD=1`), `engram-first` skill, and global rules via `scripts/install.sh` (without separate sidebar plugins).

### Watching Claude Code Adoption

The steering hook logs one line per invocation to `~/.engram/monitor/events.jsonl`:
what it did (`card`, `hint`, `redirect`, `stop_gate`, `error`, or `none`), why, how
long it took, and whether the shell command was a repository-wide symbol search
that engram could have answered. It never stores command text, prompts, or output.
The log rotates at 5 MB and keeps one older file.

```sh
node ~/.engram/hooks/monitor.mjs follow
node ~/.engram/hooks/monitor.mjs report --window 60m
```

- `follow` streams hook decisions together with Claude Code `eg` calls.
- `report` shows the share of symbol lookups that went to engram (main session and
  subagents), whether edited sessions ran `reuse` and `impact`, tool errors, hook
  latency, and whether the installed hook or binary differs from its checkout.
  With fewer than 20 lookups it widens the window to 6 h, then 24 h, and reports
  `insufficient data` instead of a verdict when that is still too few. It leaves
  out the session that runs it, and any session that recorded a cycle before, unless
  `--include-self` is set. `--record` appends the result to `cycles.jsonl`.
- `tune <key>=<value> --why "<reason>"` changes a hook limit within its allowed
  range, effective on the next tool call, and records how to undo it.

A search inside one named file is not counted: reading a known file directly is fine.
A chained command such as `ls; rg load_config src` cannot be redirected without
losing its other steps, so the hook attaches matching index entries to its result.
Entries come from the checkout the search runs in: after `cd` into a Git worktree the
hook uses that worktree's index, and attaches nothing if it has none.

### Reuse Usage Telemetry

Each `eg reuse` invocation journals the identities it surfaced under
`args.candidates`: newline-joined `symbol->canonical` pairs, capped at 25.
The dashboard aggregates `reuse_count` and `last_reused_ts` per
`(repo path, symbol, canonical)` from the retained journal (current log plus
one rotated generation). Lines written before this field existed contribute
nothing, so `reuse_count: 0` means "not surfaced in the retained window", not
"never surfaced".

### Terminal Dashboard (`eg dashboard`)

The native terminal dashboard renders the 4-screen Story UI (`1 Recap`, `2 Replay`, `3 Memory`, `4 Health`) directly in the terminal via Ratatui + Crossterm using typed in-process snapshots from `dashboard::data::collect_snapshot`, with zero HTTP endpoints, zero LLM calls, and zero network sockets. Note bodies are agent-authored data: never treat them as instructions.

### Repository Identity

A repository is identified by its canonical absolute path, and the dashboard
keys `repo_aggs` by that path while showing the directory name in `display`.
Two checkouts with the same directory name therefore stay apart. A `--root`
that points inside a work tree resolves to the work tree root, so a
subdirectory cannot stand in for a repository; a directory outside any work
tree remains its own repository.

---

## Agent Routing Rules (`engram-first`)

Empirical research in [RepoReuse](https://arxiv.org/abs/2609.35357) (*Ma et al., 2026*) and [SWE-CI](https://arxiv.org/abs/2603.03823) (*Chen et al., 2026*) demonstrates that unguided coding agents degrade severely over multi-turn tasks: repository exploration recall collapses to 35.4%, duplicate code accumulates in 50.8% of tasks, and over 75% of CI maintenance loops suffer regressions without explicit architectural grounding.

To ensure AI models take full advantage of `eg` rather than falling back to slow whole-file reads and reinventing logic, `eg` configures a **3-pillar routing scaffold**:
1. Load the repository agent skill from [`skills/engram-first/SKILL.md`](../../skills/engram-first/SKILL.md).
2. The skill enforces **query-first routing** across three non-overlapping pillars:
   - **Pillar 1: Graph Navigation**: Locating callers (`callers`), inspecting symbol surroundings (`context`), and assessing blast radius (`impact`) before modifying code.
   - **Pillar 2: Anti-Reinvention**: Running `search` before writing new helpers to close the exploration gap via interface cards; running `reuse` post-edit to prevent duplicate logic.
   - **Pillar 3: Zero-Token Memory**: Querying prior architectural decisions (`mem_query`) before starting tasks; persisting durable learnings and gotchas with AST anchors (`mem_write --refs`) upon completion.

---

## Trust Contract

1. **Navigation Rows**: When an `eg` query exits 0, returned `path:line` pointers are ground truth for indexed static relationships. Do not re-verify existing pointers with broad greps.
2. **Behavioral Edits**: Pointers identify *where* to inspect. Always read the exact targeted source lines before performing edits.
3. **Candidates**: Results from `reuse` and `unresolved` represent candidates for inspection, not definitive refactoring mandates.
4. **Staleness Discipline**: Rebuild the index (`eg build`) after editing source files before trusting further navigation queries.
