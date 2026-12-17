# engram sidebar for OpenCode

Live engram session telemetry as an OpenCode panel.

Status: **Phase 1a**. The panel draws a real `eg session --json` view model:
header and status pill, saved tokens and delta, four tiles, pillars, index and
judge lines, top tools, footer. Tabs, evidence and actions come next.

## How it works

```
eg mcp (already configured) ──► <repo>/.engram/usage.log
server.ts  every 1.5 s ───────► eg session --json --agent opencode --root <repo>
                               └─► toViewModel()  (integrations/shared/session-view.ts)
                               └─► <repo>/.engram/opencode-sidebar.json   (0600, atomic)
init.js  client.file.read ─────► compactSnapshot() ─► plugin storage ─► panel surface
```

- The GUI script runs in the desktop window and cannot capture process output
  (`host.foreground` returns only `{code, signal}`), so the **server part** owns
  the `eg` spawn. An RPC contract is not needed until actions arrive (Phase 3).
- The snapshot is the only channel. It lives in `.engram/`, the sanctioned write
  area, is rewritten only when the view model changes, and is read back with both
  a relative and an absolute `client.file.read` attempt.
- Colours are palette token paths (`text.muted`, `accent`), resolved against the
  surface's palette so light and dark follow the host.
- `eg` resolution: `ENGRAM_BIN`, then `PATH`, then `~/.cargo/bin/eg`, then
  `~/.local/bin/eg`.

## Host contract (verified on 0.0.0-dev-1467)

- Local script plugin: `plugin.toml` (`id`, `contract = "2.0"`, `entry`) plus
  `init.js` (`define(setup)` from `opencode:plugin`) and an optional `server.ts`
  (`Plugin.define` from `@opencode/plugin`). The folder is symlinked to
  `~/.config/opencode/plugins/engram-sidebar/`.
- The panel is a `surface` placed as `{type: "panel", name}` and opened with
  `host.openPanel({surface})`. `session.panel` is a published slot, but no TUI
  mounts it, so the panel surface is the portable mechanism.
- A script imports `opencode:plugin` and its own `./file.js` modules only; `.ts`
  is refused, which is why `view.js` is plain JS and only `server.ts` imports the
  shared TypeScript view model.
- Storage writes wake the surface, so `storageSet("snapshot", …)` redraws the
  panel without a render loop.
- The host watches `plugin.toml` and every part file. After an edit, run
  `touch plugin.toml` to reload.

## Commands

| Command | Effect |
|---|---|
| `engram.sidebar` (`/engram`) | Opens the Engram panel |
| `engram.refresh` | Reads the snapshot now and warns when none exists |

The plugin also opens the panel beside the session when it activates, the way an
IDE restores its side panel. Set `autoOpen: false` in the plugin options to keep
it closed.

## Develop

```sh
ln -sfn "$PWD/integrations/opencode/engram-sidebar" ~/.config/opencode/plugins/engram-sidebar
bash scripts/sync-sidebar-view.sh            # refresh shared/ copies
node --test integrations/opencode/engram-sidebar/tests/
touch integrations/opencode/engram-sidebar/plugin.toml   # reload
```

The tests stub `opencode:plugin`, stage only the entry and its `./` imports, and
enforce the import rule. They caught real contract violations during Phase 0: a
missing `row` import, and spans passed where a box requires nodes.

## Next

- Tabs (Evidence, Engine, Tools) from the same view model.
- Ledger from tool events, `+N sub` subagent aggregation and the capsule band.
- Actions (`eg build`, refresh) through a typed RPC once the Effect server API is
  documented; until then the panel is read-only.
