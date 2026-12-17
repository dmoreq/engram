# OpenCode engram sidebar — build plan

- Date: 2026-12-17
- Host: OpenCode (Rune desktop) 2.2.5, package `@opencode/cli` (`anomalyco/opencode`)
- Port target: `integrations/antigravity/engram-sidebar` v2 behavior, maximum shared-code reuse
- Status: plan, no code yet

## 1. Goal and non-goals

Goal: an OpenCode panel that answers "is engram helping this session" with the same
four tabs (Overview, Evidence, Engine, Tools), the live strip, the capsule band and
the window switch as the Antigravity sidecar, installed by one command.

Non-goals:

- No second aggregation engine. All metrics stay in `eg session --json`
  (`engram.session/2`); the plugin is a change detector and a renderer.
- No HTTP listener, no SSE, no webview bridge. Rune exposes in-process panel
  slots and typed RPC; an extra localhost server would duplicate the surface and
  break the local-first invariant.
- No change to `src/` unless a gap is proven in Phase 0 (see §9).

## 2. Verified host contract

Evidence: `strings`/`grep` over the shipped bundle
`/opt/homebrew/lib/node_modules/@opencode/cli/bin/opencode.exe` (2.2.5) and the app
at `/Applications/OpenCode Dev.app`; config at `~/.config/opencode/opencode.json`.

| Surface | Contract | Where |
|---|---|---|
| Plugin discovery | local files under `.opencode/plugin/` or `.opencode/plugins/`; `plugin: []` in `opencode.json` (package name or path) | built-in diagnostic prompt text; `a$(directories)` |
| Server plugin | factory with `{ id, effect }`; context exposes `storage`, `rpc.register(schema, methods)`, `rpc.events`/`emit`, `session`, `location` | `opencode.goal` built-in: `ft({id:"opencode.goal",effect:l(function*(e){…e.storage…e.rpc.register…})})` |
| Plugin RPC | `POST /api/rpc/:rpcID/:method` with `{input}` | route table `rpc.call` |
| GUI part | packaged plugin: `exports["./gui-experimental"]` → prebuilt CommonJS, served as `{code,revision,options}`; local script folder: served as `{directory,manifest,revision,options}` and runs `plugin.toml` `entry` | `GET /api/plugin/gui?id=<pluginID>` |
| GUI context | `options, location, app{version,channel}, renderer, client, data, attention, theme, themeMode, markdown, keymap{layer,dispatch,shortcuts,commands}, storage{store,memory}, ui{dialog,toast,format,router,panel,tabs,model}, slot()` | plugin context builder (`ui.slot`, `ui.panel.open`, `ui.router.register`, `keymap.layer`) |
| Panel slot | `ui.slot({append:"session.panel", render:(panel)=>…})` + `ui.router.register({name, render})` + `ui.panel.open(name,{presentation:"panel"\|"fullscreen"})` | built-in `opencode.diffs` plugin uses this exact triple |
| Store/events | `data.on(event, handler)`: `session.tool.called\|success\|failed`, `session.step.ended` (tokens, cost), `session.execution.*`, `permission.asked\|replied`, `session.diff` | event bus schema in bundle |
| Theme | `theme` tokens + `themeMode` (`light`/`dark`) resolved by the host | `context.theme`, `context.themeMode` |
| Runtime specifiers | `solid-js`, `solid-js/store`, `@opentui/solid`, `@opencode/plugin/tui` are host-resolved | `nodeModulesRuntimeSpecifiers` |
| Already-shipped agent marker | `OPENCODE_CLIENT` is a recognized engram agent marker; `eg session --agent opencode` works today | `docs/agent-integration.md` §Agent Attribution |

Consequences (corrected by the Phase 0 spike):

- The UI part is a **script plugin**, not a Solid bundle: `plugin.toml` plus
  `init.js` (`define(setup)` from `opencode:plugin`), rendered by the host as node
  trees. Colours are theme token paths (`text.muted`), so light and dark follow
  the host with no palette of our own. No HTML, no CSS, no `patch_dom.js`.
- The panel is a `surface` placed as `{type:"panel", name}` and opened with
  `host.openPanel({surface})`. `session.panel` is published as a slot path but no
  TUI mounts it, so the panel surface is the portable mechanism, not the slot.
- A local script folder serves `{directory, manifest, revision, options}`; the
  `{code, ...}` bundle shape belongs to packaged plugins. `revision` hashes the
  manifest, so `touch plugin.toml` is the reload step after editing `init.js`.
- The GUI script cannot capture process output: `host.foreground` returns only
  `{code, signal}`. Spawning `eg` therefore belongs to a **server part**
  (`Plugin.define`), reached from the GUI over typed RPC — never over our own
  socket. `host.fetch` reaches the host's own API routes.
- `host.storageSet`, `host.toast`, `host.attention`, `setup.onEvent` and
  `setup.onDispose` replace the Antigravity sidecar's storage, hints and timers.

## 3. Architecture

```
OpenCode session
  tool call ──► engram MCP child (eg mcp --compact, configured in opencode.json)
                   └─ appends <repo>/.engram/usage.log, embed-status.json, memory.db
  tool call ──► engram server plugin (same package, in-process)
                   ├─ data.on(session.tool.*) ─► ledger.jsonl (kind/time/len/ms only)
                   ├─ RPC engram.session  ─► eg session --json --since <t0> --agent opencode --root <repo>
                   └─ RPC engram.build    ─► eg build --root <repo> (single-flight, token-free)
  desktop window ──► GUI bundle (default export)
                   ├─ data.on(session.tool.* | session.step.ended) ─► debounced refetch
                   ├─ poll RPC engram.session (400 / 1500 / 60000 ms by state)
                   ├─ toViewModel(doc, {ledger, pending, subagentCount})   [shared]
                   └─ Solid components ─► ui.slot({append:"session.panel"})
```

Layers mirror `docs/agent-integration.md` §Session Sidebar exactly: Core (Rust
`eg session`), View model (`integrations/shared/session-view.ts`), Host adapter
(`integrations/opencode/`).

## 4. Proposed layout

```
integrations/opencode/engram-sidebar/
  package.json            # name, exports: "." (server), "./gui-experimental" (bundle)
  src/server.ts           # server plugin: RPC + ledger + eg spawn
  src/eg.ts               # eg binary resolution + spawn + TailCache-style probes
  src/gui.tsx             # Solid panel (default export of the GUI bundle)
  src/panels/*.tsx        # Overview / Evidence / Engine / Tools / Capsule
  shared/*.ts             # GENERATED copies of integrations/shared/* (13 modules)
  gui-experimental.cjs    # build output (esbuild, external: solid-js, @opentui/solid)
  tests/*.test.ts         # node --test: RPC schema, ledger privacy, VM golden
  README.md               # install: plugin entry + restart
```

Gap to close in the repo: `scripts/sync-sidebar-view.sh` gains
`integrations/opencode/engram-sidebar/shared:all`; `scripts/install.sh` gains an
OpenCode block that adds the plugin entry and the routing instructions block, the
same way it already writes `mcp.engram` (install.sh:459-473).

## 5. Reuse inventory

| Module | Action | Adaptation |
|---|---|---|
| `integrations/shared/session-view.ts` | reuse as-is | none; `toViewModel(doc, ctx)` is pure |
| `ledger.ts`, `feed.ts`, `format.ts`, `evidence.ts`, `steer.ts`, `tokens.ts` | reuse as-is | `steer.ts` routing names stay generic; hints are delivered as toasts, not prompts |
| `panel-kit.ts`, `panel-chrome.ts`, `panel-overview.ts`, `panel-evidence.ts`, `panel-engine.ts`, `panel-tools.ts` | reuse as-is (string/Svg builders) | call from Solid with `innerHTML` on a single container, or step-by-step port; decide in Phase 1 (see §9 Q2) |
| `antigravity/.../hooks/node_io.mjs` | reuse pattern | plain fs/JSON helpers; re-implement in TS in `src/eg.ts` |
| `antigravity/.../sidecars/.../tail_cache.mjs` | reuse as-is (port to TS) | change detector for `usage.log`/`embed-status.json`; keep `ino`/`size<offset` reset |
| `antigravity/.../sidecars/.../session_scope.mjs` | reuse with adapter | pure math; parameterize `agent='opencode'`, keep the `usage.log` fallback scan |
| `eg_runner.mjs` | reuse with adapter | same binary resolution order, `agent:'opencode'`, timeouts 3s engine-only / 5s session / 60s build |
| `public/styles.css` tokens | reuse values | map to `context.theme` tokens instead of CSS variables |
| `public/patch_dom.js`, `public/index.html`, `public/app.js` host bridge, `hooks/hook.mjs`, `state_reader.mjs`, `main.mjs` (`sidecar_sdk`), `plugin.json`, `sidecar.json` | do not reuse | Antigravity-only manifests, brain-dir layout and webview bridge |

Expected reuse: 100% of the view model and metric math, ~60% of the renderer
(Svg builders), 0% of host I/O.

## 6. Data and security contract

| Concern | Rule |
|---|---|
| Source of truth | `eg session --json` only; the plugin never sums journal lines into KPIs |
| Invocation | `eg session --json --since <sessionStart> --agent opencode --root <repo> [--window W] [--engine-only]` |
| Session tag | `ENGRAM_SESSION` is static per MCP child, so the panel scopes by `--since` + ledger, exactly like Antigravity (documented limitation: concurrent sessions of one agent in one repo share counts) |
| Ledger | `kind`, `time`, `n`, `ms`, two flags; never command or result text |
| Files written | plugin storage namespace `plugin.<id>.*` for settings; ledger under the host plugin state dir; no `.engram/` writes from the plugin |
| Actions | `engram.build` is an RPC method (`ui.panel.open` cannot be forged by a page); single-flight, 409 on concurrent call, 60s timeout; no token in HTML because there is no HTML |
| Crash TTL | `pending` entries expire at 5 min for readers, prune at 1 h (same as v2 design) |
| Network | none; `eg` spawn only, no fetch to non-host URLs |
| Budget | `eg session` p50 ≈ 30 ms, payload ≈ 3 KB; poll 400 ms only while a build/embed is pending or the turn is running, 1500 ms active, 60 s hidden |

## 7. Phases

### Phase 0 — host spike (½ day, throwaway)

- Local plugin dir `.opencode/plugin/engram-sidebar/` with:
  server plugin exposing `engram.ping`; GUI bundle that opens a `panel` and
  renders the current `eg session` `net_saved_tokens`.
- Verify, in order: (a) `plugin.list` shows the plugin active; (b)
  `GET /api/plugin/gui?id=…` returns a non-empty `code`; (c) the panel opens from
  a keymap command; (d) the bundle can `require("solid-js")`; (e) `data.on` and
  `client.rpc.call` work from the bundle; (f) `theme`/`themeMode` resolve.
- Acceptance: a screenshot of the panel with a live number; every (a)–(f)
  recorded with the exact build string in `docs/designs/`.
- Stop condition: if (b) or (d) fails, fall back to Plan B (§9 Q2) before writing
  the real adapter.

**Phase 0 result (2026-12-17, host 0.0.0-dev-1467, API `127.0.0.1:49374`)**

The spike lives at `integrations/opencode/engram-sidebar/` and is symlinked to
`~/.config/opencode/plugins/engram-sidebar`.

| Check | Result | Evidence |
|---|---|---|
| (a) active | pass | `GET /api/plugin` → `id=engram-sidebar source=local features={"gui":true} state=active` |
| (b) GUI part served | pass, different shape | `GET /api/plugin/gui?id=engram-sidebar` → `{directory, manifest, revision, options}` (no `code`: local script folder) |
| (c) panel opens | script-level pass, window unverified | command, panel surface and slot are registered; the window must be clicked once by a human |
| (d) `require("solid-js")` | **obsolete** | the UI part is a script (`opencode:plugin`), not a JSX bundle |
| (e) event subscription | pass at contract level | `setup.onEvent(["session.execution.succeeded"])`; runtime toast fires when a session ends |
| (f) theme | pass at contract level | every colour is a token path; the harness rejects non-token colours |
| load errors | none | `opencode.log` shows `loading plugin … role=server` three times, no error; state stays active |
| reload | pass | `touch plugin.toml` reloads within ~3 s |

The harness (`tests/harness.mjs` + `tests/spike.test.mjs`, `node --test`) stubs
`opencode:plugin`, enforces the import rule, and validates the node tree. It
caught two real violations: a missing `row` import and spans passed where a box
requires nodes. 7/7 tests pass.

Two plan assumptions were wrong and are now corrected: there is no Solid bundle
path for local plugins, and `PluginGuiBundle.code` does not apply to script
folders.

### Phase 1 — panel MVP, read-only

- `eg.mjs` (resolution, session read, snapshot file) + `server.ts` (1.5 s tick,
  `toViewModel`) publishing `<repo>/.engram/opencode-sidebar.json`.
- `view.js` (view model → node tree, pure) + `init.js` (panel surface, storage
  wake-up, `client.file.read` refresh, one event group).
- Acceptance: panel shows the same numbers as `eg session --json`; unchanged
  snapshots write nothing; `node --test` covers render, resolution and the file.

**Phase 1a result (2026-12-17)**: shipped read-only.

| Check | Result | Evidence |
|---|---|---|
| server part spawns `eg` | pass | `.engram/opencode-sidebar.json` written 0600 with `version=1.5.0`, `kind=ready` |
| VM equals `eg session` | pass | snapshot `saved=850 tok`, `tiles=[Hit rate 50%, p95 624 ms, Errors 1, Reliability 75%]`, `pillars=[Graph 0, Reuse 0, Memory 100]`, `tools=[mem_query 3, mem_write 1]` |
| write only on change | pass | one write per distinct view model; `writtenAt` moves only with content |
| plugin state | pass | `features={"server":true,"gui":true} state=active` |
| tests | pass | 25/25 `node --test` (render, tokens, compact, resolution, args, atomic write) |
| panel draw | human click | command palette → `Engram sidebar`; no headless screenshot available |

Design changes from the plan, all forced by the host:

- No RPC in Phase 1: the window cannot capture stdout, and the snapshot file is a
  simpler, synchronous-read channel. RPC returns in Phase 3 **only** for actions.
- `view.js` must be JavaScript: the script carrier refuses `.ts` imports, so the
  shared TypeScript view model runs in the Bun server part instead of the window.
- The GUI keeps a compact projection in plugin storage, because storage writes
  are what wake the surface.

### Phase 2 — Evidence, Tools, live strip, ledger

- Ledger writer from `data.on(session.tool.*)` (kind/time/len/ms/flags only).
- Evidence and Tools tabs, activity histogram, per-tool detail rows, live strip
  (`[BUILD]/[EMBED]/[ACTIVE]`), `+N sub` subagent aggregation, capsule band.
- Acceptance: VM golden tests for the three tabs; a `data.on` flood (1k events)
  costs < 20 ms of JS and coalesces into one refetch.

### Phase 3 — actions and recovery

- `engram.build` RPC (single-flight, timeouts), refresh action, error/waiting/
  elsewhere states, stale-symbol and crash-TTL handling, `embed-status.json`
  progress.
- Acceptance: build from the panel returns the `eg build` line in the footer;
  concurrent clicks yield one build; killing `eg` mid-pass shows "waiting" then
  recovers; no orphan processes after panel close.

### Phase 4 — packaging, docs, gates

- `scripts/sync-sidebar-view.sh` target, `scripts/install.sh` block, README,
  `docs/agent-integration.md` §Session Sidebar row, CHANGELOG entry.
- Tests wired where CI can run them: `node --test` steps guarded by
  `command -v node`, plus extend `integrations/shared/static.test.ts` to the new
  adapter (no animation, no hover, no `setInterval` in shared).
- Acceptance: `bash scripts/sync-sidebar-view.sh --check`,
  `bash tests/scripts/hygiene_check.sh`, `bash tests/scripts/write_path_check.sh`
  pass; a fresh `scripts/install.sh` run enables the plugin and `eg session`
  numbers appear without manual steps.

## 8. Risks

| Risk | Mitigation |
|---|---|
| `./gui-experimental` API churn | pin minimum host version in `package.json` engines and the README; unknown context keys degrade to a static error panel |
| Solid component kit not published for third parties | Phase 0 proves `solid-js` resolution; otherwise ship plain DOM nodes through the `renderer` handle, or the Svg builders via `innerHTML` |
| Panel available only on session routes | `ui.panel.open` returns `false` off-session; the command falls back to a toast |
| Metric drift between hosts | one shared `session-view.ts`; the adapter recomputes nothing |
| Ledger privacy regression | the ledger test bans command/result text by construction (typed writer) |
| Bundle size and startup | one esbuild bundle, externals only for host-resolved specifiers; target < 120 KB |
| `usage.log` torn reads (goldfish F2) | reuse TailCache with inode/size reset; read whole lines only, keep the last 200 |

## 9. Decisions needed before Phase 1

| # | Question | Options |
|---|---|---|
| Q1 | Package identity and install path | **Resolved for v1:** local folder + symlink to `~/.config/opencode/plugins/engram-sidebar`, the Antigravity install pattern. npm package only if a second host needs it. |
| Q2 | Renderer | **Resolved:** the contract 2.0 node tree (`box`/`text`/`scroll`/`fence`), colours as theme tokens. The Svg builders and the Solid bundle path are out; keep one thin adapter from the view model to nodes. |
| Q3 | Hint injection | toasts only (host-native, no prompt mutation) vs a routing block written into `AGENTS.md` by the installer. Recommendation: both, toast for the 2-minute reminder, installer block for routing. |
| Q4 | Do we need any Rust change? | **Resolved: no.** `eg session --json --agent opencode` already scopes the read and `OPENCODE_CLIENT` already attributes the agent; the snapshot captures real numbers. |
| Q5 | Where does the snapshot live? | **Resolved:** `<repo>/.engram/opencode-sidebar.json` (0600, atomic rename), the only sanctioned runtime write area. The window reads it with `client.file.read`. |
