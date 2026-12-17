// Contract test for the engram sidebar script plugin.
//
// Proves without a running OpenCode: the entry loads, `setup` registers the
// commands, the panel surface, the sidebar slot and one event group; the panel
// waits, then draws the snapshot; the refresh path reads the snapshot through
// `client.file.read` and stores a compact copy only when a new one arrived.

import assert from "node:assert/strict"
import { readFile } from "node:fs/promises"
import { fileURLToPath } from "node:url"
import test from "node:test"

import { assertNodeTree, assertOnlyHostSpecifiers, assertShow, loadPlugin, textsOf } from "./harness.mjs"

const entry = fileURLToPath(new URL("../init.js", import.meta.url))
const palette = { mode: "dark", colors: { "text.base": "#000", "text.muted": "#666", accent: "#08f" } }

const snapshot = {
  schema: "engram.opencode-sidebar/1",
  writtenAt: 1700000000,
  directory: "/repo",
  version: "1.5.0-rc",
  error: null,
  vm: {
    kind: "ready",
    status: { level: "ok", count: 0, label: "OK", pill: "Live · OK" },
    updated: "updated 3s ago · 4 calls",
    baseline: "vs prev",
    saved: { label: "Saved", value: "13.7k", unit: "tokens", caption: "estimate", delta: null },
    adoption: { label: "Adoption", value: "75.0%", pct: 75 },
    pillars: [{ label: "Memory", sharePct: 21.9, saved: "3.0k" }],
    tiles: [{ label: "Hit rate", value: "100", unit: "%", caption: "all calls", level: "ok" }],
    engine: { index: { symbols: 4109, staleFiles: 0 }, judge: { available: true, embedded: 1856, eligible: 1856 } },
    tools: [{ name: "mem_query", calls: 6, saved: "3.0k" }],
    footer: "eg 1.5.0-rc",
  },
}

function surfaceView(registry) {
  return registry.surfaces[0].view
}

test("manifest declares a contract 2.0 script plugin", async () => {
  const toml = await readFile(new URL("../plugin.toml", import.meta.url), "utf8")
  assert.match(toml, /^id = "engram-sidebar"$/m)
  assert.match(toml, /^contract = "2\.0"$/m)
  assert.match(toml, /^entry = "init\.js"$/m)
})

test("entry imports the host module and its own .js modules only", async () => {
  assertOnlyHostSpecifiers(await readFile(entry, "utf8"))
})

test("setup registers two commands, the panel, the slot and one event group", async () => {
  const registry = await loadPlugin(entry)

  assert.deepEqual(registry.storageKeys, ["snapshot"])
  assert.deepEqual(
    registry.commands.map((command) => command.spec.name),
    ["engram.sidebar", "engram.refresh"],
  )
  for (const { spec } of registry.commands) {
    assert.equal(spec.palette, true)
    assert.equal(typeof spec.title, "string")
  }

  assert.equal(registry.surfaces.length, 1)
  assert.equal(registry.surfaces[0].spec.name, "engram")
  assert.deepEqual(registry.surfaces[0].spec.place, { type: "panel", name: "engram" })

  assert.equal(registry.slots.length, 1)
  assert.deepEqual(registry.slots[0].at, { path: "sidebar.content", kind: "append" })

  assert.deepEqual(registry.events.map((event) => event.types), [
    ["session.tool.success", "session.tool.failed", "session.execution.succeeded"],
  ])
})

test("the plugin opens beside the session when it activates", async () => {
  const registry = await loadPlugin(entry)
  assert.deepEqual(registry.panels, [{ surface: "engram", session: "ses_test" }])
})

test("the sidebar command opens the engram panel and carries a slash", async () => {
  const registry = await loadPlugin(entry)
  const command = registry.commands.find((candidate) => candidate.spec.name === "engram.sidebar")
  assert.equal(command.spec.slash, "engram")
  await command.run(registry.host)
  assert.deepEqual(registry.panels.at(-1), { surface: "engram" })
})

test("the panel waits for the first snapshot, then draws it", async () => {
  const registry = await loadPlugin(entry)
  const view = surfaceView(registry)

  const waiting = view({ read: registry.host, input: { width: 40, height: 20, palette } })
  assertNodeTree(waiting)
  assert.match(textsOf(waiting).join("\n"), /reading eg session/)

  registry.storage.snapshot = snapshot
  const ready = view({ read: registry.host, input: { width: 40, height: 20, palette } })
  assertNodeTree(ready)
  const text = textsOf(ready).join("\n")
  assert.match(text, /Live · OK/)
  assert.match(text, /13\.7k tokens/)
  assert.match(text, /mem_query 6 calls/)
})

test("the sidebar slot renders a Show node that opens the panel", async () => {
  const registry = await loadPlugin(entry)
  const render = registry.slots[0].render({}, {}, { all: true })
  assertShow(render)
  assert.equal(render.node.on_click.type, "command")
  assert.equal(render.node.on_click.name, "engram.sidebar")
})

test("refresh reads the snapshot through client.file.read and stores it once", async () => {
  const registry = await loadPlugin(entry)
  let reads = 0
  globalThis.__opencodeFileRead = () => {
    reads += 1
    return JSON.stringify(snapshot)
  }

  const refresh = globalThis.__opencodeSpawned[0].run
  await refresh(registry.host)
  assert.equal(reads, 1)
  assert.equal(registry.storage.snapshot.writtenAt, snapshot.writtenAt)
  assert.equal(registry.storage.snapshot.vm.saved.value, "13.7k")

  await refresh(registry.host)
  assert.equal(reads, 2, "a second read still happens")
  assert.equal(globalThis.__opencodeEvery[0].ms, 1500)
})

test("the refresh command forces a read and warns when no snapshot exists", async () => {
  const registry = await loadPlugin(entry)
  const command = registry.commands.find((candidate) => candidate.spec.name === "engram.refresh")

  await command.run(registry.host)
  assert.equal(registry.toasts.length, 1)
  assert.equal(registry.toasts[0].variant, "warning")
})
