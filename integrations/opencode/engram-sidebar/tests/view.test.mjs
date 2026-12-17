// The panel renderer: snapshot -> node tree, and the storage projection.

import assert from "node:assert/strict"
import { readFile } from "node:fs/promises"
import { fileURLToPath } from "node:url"
import test from "node:test"

import { assertNodeTree, assertOnlyHostSpecifiers, loadModule, textsOf } from "./harness.mjs"

const folder = fileURLToPath(new URL("..", import.meta.url))
const view = await loadModule(folder, "view.js")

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
    saved: { label: "Saved", value: "13.7k", unit: "tokens", caption: "estimate", delta: { text: "+12.4", level: "ok" } },
    adoption: { label: "Adoption", value: "75.0%", pct: 75 },
    pillars: [
      { key: "memory", label: "Memory", sharePct: 21.9, saved: "3.0k" },
      { key: "search", label: "Search", sharePct: 21.2, saved: "2.9k" },
    ],
    tiles: [
      { label: "Hit rate", value: "100", unit: "%", caption: "all calls", level: "ok" },
      { label: "p95", value: "53", unit: "ms", caption: "latency", level: "ok" },
      { label: "Errors", value: "0", unit: "", caption: "none", level: "ok" },
    ],
    engine: {
      index: { symbols: 4109, staleFiles: 10 },
      judge: { available: true, embedded: 1856, eligible: 1856 },
    },
    tools: [
      { name: "mem_query", calls: 6, saved: "3.0k" },
      { name: "search", calls: 2, saved: "2.9k" },
    ],
    footer: "eg 1.5.0-rc",
  },
}

const palette = { mode: "dark", colors: { "text.base": "#000", "text.muted": "#666", accent: "#08f", "text.delta": "#f80" } }

test("the panel renders the view model as a contract node tree", () => {
  const tree = view.renderPanel(snapshot, palette)
  assertNodeTree(tree)
  const text = textsOf(tree).join("\n")
  assert.match(text, /engram/)
  assert.match(text, /Live · OK/)
  assert.match(text, /13\.7k tokens/)
  assert.match(text, /↑ 12\.4 vs prev/)
  assert.match(text, /Hit rate 100%/)
  assert.match(text, /Memory 21\.9%/)
  assert.match(text, /index 4109 symbols · 10 stale/)
  assert.match(text, /judge ready · 1856\/1856 embedded/)
  assert.match(text, /mem_query 6 calls · 3\.0k saved/)
})

test("the panel waits before the first snapshot", () => {
  const tree = view.renderPanel(null, palette)
  assertNodeTree(tree)
  assert.match(textsOf(tree).join("\n"), /waiting[\s\S]*reading eg session/)
})

test("a failed read shows the error instead of stale numbers", () => {
  const tree = view.renderPanel({ ...snapshot, vm: null, error: "eg: no such file" }, palette)
  assertNodeTree(tree)
  const text = textsOf(tree).join("\n")
  assert.match(text, /eg unavailable/)
  assert.match(text, /no such file/)
  assert.doesNotMatch(text, /13\.7k/)
})

test("colours are palette tokens, never raw colours", () => {
  const tree = view.renderPanel(snapshot, palette)
  const colours = []
  const collect = (node) => {
    if (node.type === "text") {
      const spans = typeof node.content === "string" ? [] : node.content
      for (const span of spans) if (span.fg) colours.push(span.fg)
    }
    for (const child of node.children ?? []) collect(child)
  }
  collect(tree)
  assert.ok(colours.length > 0)
  for (const colour of colours) {
    assert.ok(colour in palette.colors, `unknown palette token ${colour}`)
  }
})

test("token falls back to the documented muted path", () => {
  assert.equal(view.token({ colors: { "text.base": "#000" } }, "text.base", "text.strong"), "text.base")
  assert.equal(view.token({ colors: {} }, "text.base"), "text.muted")
  assert.equal(view.token(undefined, "text.base"), "text.muted")
})

test("the compact snapshot keeps what the panel draws and shrinks the payload", () => {
  const compact = view.compactSnapshot(snapshot)
  assert.equal(compact.writtenAt, snapshot.writtenAt)
  assert.equal(compact.vm.saved.value, "13.7k")
  assert.equal(compact.vm.tools.length, 2)
  assert.equal(compact.vm.engine.judge.embedded, 1856)
  assert.ok(JSON.stringify(compact).length < JSON.stringify(snapshot).length * 2)
  assertNodeTree(view.renderPanel(compact, palette))
})

test("the compact snapshot keeps an error and a missing view model", () => {
  const compact = view.compactSnapshot({ writtenAt: 1, error: "boom", vm: null })
  assert.equal(compact.error, "boom")
  assert.equal(compact.vm, null)
  assert.match(textsOf(view.renderPanel(compact, palette)).join("\n"), /boom/)
})

test("the modules import the host module only", async () => {
  for (const name of ["view.js", "init.js"]) {
    assertOnlyHostSpecifiers(await readFile(new URL(`../${name}`, import.meta.url), "utf8"))
  }
})
