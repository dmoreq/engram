# Handoff: opt-in lazy index build (`EG_AUTO_BUILD`)

## Problem

`eg` is pull-based: it never creates `.engram/index.db` on its own. Every first query in a
new repository exits 1 with `no .engram/index.db under <root> — run eg build`, and an agent
that does not read the routing rule silently falls back to `rg`. The Antigravity hook only
refreshes an index that already exists (`scripts/eg-post-edit-build.sh`).

Result: a newly created project gets zero graph benefit until a human runs `eg build`.

## Goal

```mermaid
sequenceDiagram
    participant Caller as CLI / MCP
    participant Gate as autobuild::ensure_index
    participant Lock as .engram/build.lock
    participant Build as eg build
    participant Query as QueryCtx

    Caller->>Gate: invoke query
    Gate->>Gate: check .engram/index.db
    alt index missing & EG_AUTO_BUILD=on
        Gate->>Lock: acquire flock
        Gate->>Build: run bounded build (EG_AUTO_BUILD_MAX_FILES)
        Build-->>Gate: index.db ready
    end
    Gate->>Query: execute query
    Query-->>Caller: deterministic result
```

```mermaid
flowchart LR
    Q[Query / MCP call] --> Check{.engram/index.db exists?}
    Check -->|Yes| Run[Execute query]
    Check -->|No| Gate{EG_AUTO_BUILD=on?}
    Gate -->|No| Err[Exit 1: run eg build]
    Gate -->|Yes| Build[Lazy eg build] --> Run
```

A fresh repository answers graph queries on the first call, with no new daemon, no file
watcher, and no git hook. Opt-in through one environment variable so builds never surprise a
human shell.

## Contract

| Item | Value |
|---|---|
| Gate | `EG_AUTO_BUILD=1` (or `true`) enables the lazy build; any other value or unset keeps today's behaviour byte-for-byte |
| Trigger | A command fails with `EgError::NoIndex` (exit 1). Schema skew (5), corruption (3), lock (4), and every other error stay untouched |
| Scope | One attempt per invocation, inside `service::execute`, so CLI and MCP share it |
| Size guard | `EG_AUTO_BUILD_MAX_FILES` (default 50 000 indexed files). Larger trees skip the build and keep the exit-1 answer |
| Failure policy | A failed build (lock busy, parse-quality abort, I/O) is swallowed; the original exit-1 error is returned. Diagnostics never replace the query contract |
| Writes | Only `crate::build::run_build`, so `.engram/` confinement and the `db.rs`/`build.rs` primitive rule are unchanged |
| Journal | One record per invocation. The build is not a separate journal entry |
| Non-goals | No rebuild on schema skew, no corruption repair, no background/indexing daemon, no auto-build inside `eg build` itself |

## Phases

### Phase 0 — Error identity (prereq)

- Add `EgError::NoIndex(String)`; `Display` and `code_class` keep the exact
  `eg: no-results: no .engram/index.db under <root> — run eg build` text and exit 1.
- Replace both construction sites in `src/db/open.rs` (`open_for_query`,
  `open_cached_for_mcp`).
- Acceptance: `cargo test --locked --test cli stats` and `tests/cli/robustness.rs` unchanged;
  no assertion edits.

### Phase 1 — `src/autobuild.rs`

- `enabled()`, `file_cap()`, `build_if_missing(root_arg) -> bool`.
- Order: gate -> `discover_root` -> `db_path` pre-check -> `walk` for the cap -> `run_build`
  -> `evict_mcp_cache`.
- Acceptance: `cargo check`; unit test for `enabled()` parsing (`1`, `true`, `0`, unset).

### Phase 2 — Wire `service::execute`

- On `Err(NoIndex)` and a successful `build_if_missing`, re-run the arm exactly once and use
  that outcome (stdout, stderr, exit code, shown count). Journaling stays single-shot.
- Acceptance: CLI `eg stats` in an empty repo with the gate set exits 0 and prints the build
  line; without the gate it still exits 1 with the original message.

### Phase 3 — Tests

- `tests/cli/autobuild.rs`: gate on -> index created and the query answers; gate unset -> exit 1
  and no `.engram`; cap exceeded -> exit 1; schema-skew index -> exit 5 and `user_version`
  unchanged; busy build lock -> exit 1 (not 4).
- `tests/mcp/`: one call with the gate set inside the spawned server, asserting a graph answer
  plus `.engram/index.db` on disk.
- Acceptance: new tests fail on the pre-change tree, pass after.

### Phase 4 — Document and install

- `docs/architecture/code-index.md` (lifecycle), `docs/agent-integration.md` (host env),
  `docs/cli-reference.md` (env table), `skills/engram-first/SKILL.md` (bootstrap line),
  `CHANGELOG.md`.
- `scripts/install.sh`: inject `EG_AUTO_BUILD=1` into every MCP registration (Claude, Codex,
  OpenCode, Zed, Gemini, Antigravity) and keep `--no-journal` hook behaviour.
- Acceptance: reinstall, then a brand-new repo answers `eg mcp` `symbols` with no manual build.

### Phase 5 — Gates

`cargo fmt --check`, `clippy -D warnings`, full `cargo test --locked` with an isolated
`ENGRAM_GLOBAL_DIR`, `allowlist_check.sh`, `write_path_check.sh`, `hygiene_check.sh`,
`bench/run.py`, release build, install, fresh-repo verification.

## Risks

- First call in a large repo now costs one build (measured 0.6 s for this repo, 1.3 s for a
  1 284-file tree); the cap bounds pathological trees.
- Two agents racing on a missing index: one wins the lock, the loser gets the original exit 1
  and succeeds on its next call.
- Prompt-level routing remains necessary for hosts with no MCP; this change only removes the
  bootstrap blocker.

## Outcome (implemented)

| Phase | Result |
|---|---|
| 0 | `EgError::NoIndex` renders identically to the old text, exit `1`, `is_no_index()` helper; both `src/db/open.rs` sites converted |
| 1 | `src/autobuild.rs` (107 lines): gate, cap, `build_if_missing`, MCP cache eviction |
| 2 | `src/service.rs` retries `NoIndex` once, excludes `eg doctor`, resets the journal counters the build wrote |
| 3 | `tests/cli/autobuild.rs` (10 tests) + `tests/mcp/autobuild.rs` (1 test); helpers strip inherited `EG_AUTO_BUILD` |
| 4 | Docs, `skills/engram-first/SKILL.md`, `CHANGELOG.md`, `README.md`; installer sets `EG_AUTO_BUILD=1` on all eight MCP surfaces with TOML escaping and idempotent rewrites |
| 5 | fmt, clippy `-D warnings`, 61 lib + 276 CLI + 86 fixtures + 39 MCP tests, allowlist/write-path/hygiene gates, bench 19/19, release build, reinstall, fresh-repo CLI and MCP proof |

Review disposition (all findings Low): doctor exclusion, journal counter reset, doc lock/skew wording, TOML escaping, host list, and the missing lock/gate-`true`/journal/parse-abort tests are fixed. Deferred: the cap still enumerates before counting (documented), and `spawn_with_env` keeps `&Path` for environment values (cosmetic).
