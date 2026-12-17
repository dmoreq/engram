// Test harness for the OpenCode contract 2.0 script API (`opencode:plugin`).
//
// The host injects `opencode:plugin` when it loads a plugin. Outside OpenCode
// there is no such module, so the harness stages the plugin's `.js` modules in a
// temp folder, rewrites that bare specifier to a stub, and imports the entry
// unchanged. The stub records what `setup` registers, answers `client.file.read`
// from a test hook, and enforces the contract's import rule.

import { mkdtemp, readFile, writeFile } from "node:fs/promises"
import { tmpdir } from "node:os"
import { join } from "node:path"
import { pathToFileURL } from "node:url"

const STUB = `
export const KEEP = Object.freeze({ type: "keep" })
export const HIDE = Object.freeze({ type: "hide" })
export const show = (node) => ({ type: "show", node })
export const span = (text, style = {}) => ({ text, ...style })
export const text = (content, props = {}) => ({ type: "text", content, ...props })
export const column = (children, props = {}) => ({ type: "box", row: false, children, ...props })
export const row = (children, props = {}) => ({ type: "box", row: true, children, ...props })
export const click = (name, input) => ({ type: "command", name, input })
export const command = (name, input) => ({ type: "command", name, input })
export const sleep = () => Promise.resolve()
export const every = (ms, run) => {
  ;(globalThis.__opencodeEvery ??= []).push({ ms, run })
  return () => {}
}
export const spawn = (run, ...args) => {
  ;(globalThis.__opencodeSpawned ??= []).push({ run, args })
  return () => {}
}
export const client = {
  file: {
    read: async (input) => {
      const read = globalThis.__opencodeFileRead
      if (!read) throw new Error("ENOENT: " + (input?.path ?? "?"))
      return read(input?.path)
    },
  },
}

export const define = (setup) => {
  const registry = {
    storageKeys: [],
    commands: [],
    slots: [],
    routes: [],
    surfaces: [],
    events: [],
    codeBlocks: [],
    disposers: [],
    panels: [],
    toasts: [],
    storage: {},
  }
  const host = {
    storageGet: (key) => registry.storage[key],
    storageSet: (key, value) => {
      registry.storage[key] = value
    },
    storageMerge: (key, value) => {
      registry.storage[key] = { ...(registry.storage[key] ?? {}), ...value }
    },
    toast: (toast) => registry.toasts.push(toast),
    openPanel: (open) => registry.panels.push(open),
    closePanel: () => {},
    dialog: () => {},
    dispatch: () => {},
    info: () => ({ version: "test", size: [80, 24], location: { directory: "/repo" } }),
    route: () => ({ type: "session", sessionID: "ses_test" }),
    attention: () => {},
    navigate: () => {},
    openRoute: () => {},
    copy: () => {},
  }
  registry.host = host
  setup({
    id: "stub",
    options: {},
    host,
    storageKey: (key) => registry.storageKeys.push(key),
    command: (spec, run) => registry.commands.push({ spec, run }),
    slot: (at, render) => registry.slots.push({ at, render }),
    onMount: () => {},
    route: (name, render) => registry.routes.push({ name, render }),
    onRouteMount: () => {},
    codeBlock: (language, render) => registry.codeBlocks.push({ language, render }),
    onEvent: (types, run) => registry.events.push({ types, run }),
    onDispose: (run) => registry.disposers.push(run),
    layer: () => {},
    surface: (spec, view, handler) => registry.surfaces.push({ spec, view, handler }),
  })
  globalThis.__opencodePlugin = registry
  return { id: "stub" }
}
`

/** The contract allows `opencode:plugin` and the plugin's own `./file.js` modules only. */
export function assertOnlyHostSpecifiers(source) {
  const specifiers = [...source.matchAll(/(?:^|\n)\s*(?:import|export)[^'"]*from\s*["']([^"']+)["']/g)].map((m) => m[1])
  for (const specifier of specifiers) {
    const host = specifier === "opencode:plugin"
    const sibling = specifier.startsWith("./") && specifier.endsWith(".js")
    if (!host && !sibling) {
      throw new Error(`illegal module specifier in a plugin script: ${specifier}`)
    }
  }
}

/** Stage the entry and its `./` imports in a temp dir with the stub in place. */
async function stage(folder, entry) {
  const dir = await mkdtemp(join(tmpdir(), "opencode-plugin-harness-"))
  const stubUrl = pathToFileURL(join(dir, "opencode-plugin-stub.mjs")).href
  await writeFile(join(dir, "opencode-plugin-stub.mjs"), STUB, "utf8")
  const queue = [entry]
  const seen = new Set()
  while (queue.length > 0) {
    const name = queue.pop()
    if (seen.has(name)) continue
    seen.add(name)
    const source = await readFile(join(folder, name), "utf8")
    assertOnlyHostSpecifiers(source)
    await writeFile(join(dir, name), source.replaceAll('"opencode:plugin"', JSON.stringify(stubUrl)), "utf8")
    for (const match of source.matchAll(/from\s*["'](\.\/[^"']+\.js)["']/g)) queue.push(match[1].slice(2))
  }
  return dir
}

/** Stage and import a plugin entry; returns its exports. */
export async function loadModule(folder, name) {
  const dir = await stage(folder, name)
  return import(pathToFileURL(join(dir, name)).href)
}

/** Stage and load the entry; returns what `setup` registered. */
export async function loadPlugin(entryUrl) {
  const folder = entryUrl.slice(0, entryUrl.lastIndexOf("/"))
  const name = entryUrl.slice(entryUrl.lastIndexOf("/") + 1)
  globalThis.__opencodePlugin = undefined
  globalThis.__opencodeEvery = []
  globalThis.__opencodeSpawned = []
  globalThis.__opencodeFileRead = undefined
  const module = await loadModule(folder, name)
  if (typeof module.default === "undefined") {
    throw new Error(`${entryUrl} has no default export`)
  }
  const registry = globalThis.__opencodePlugin
  if (!registry) {
    throw new Error("setup did not run: define() was not called on load")
  }
  return registry
}

/** Node kinds a surface may return. */
const SURFACE_NODES = new Set([
  "box",
  "text",
  "slot",
  "markdown",
  "spinner",
  "scroll",
  "diff",
  "list",
  "code",
  "image",
  "canvas",
  "fence",
])

/** Assert one node tree is well-formed at the contract level. */
export function assertNodeTree(node, path = "$") {
  if (!node || typeof node !== "object") throw new Error(`${path}: node must be an object`)
  if (!SURFACE_NODES.has(node.type)) throw new Error(`${path}: unknown node type ${node.type}`)
  if (node.type === "box") {
    if (!Array.isArray(node.children)) throw new Error(`${path}: box needs children`)
    node.children.forEach((child, index) => assertNodeTree(child, `${path}.children[${index}]`))
  }
  if (node.type === "text") {
    const spans = typeof node.content === "string" ? [{ text: node.content }] : node.content
    if (!Array.isArray(spans) || spans.length === 0) throw new Error(`${path}: text needs content`)
    for (const span of spans) {
      if (typeof span.text !== "string") throw new Error(`${path}: span needs text`)
    }
  }
}

/** Assert a `Show` render wraps one well-formed node. */
export function assertShow(render, path = "$") {
  if (!render || render.type !== "show") throw new Error(`${path}: expected a Show render, got ${render?.type}`)
  assertNodeTree(render.node, `${path}.node`)
}

/** Every string a tree draws, in order. */
export function textsOf(node) {
  if (!node || typeof node !== "object") return []
  if (node.type === "text") {
    const spans = typeof node.content === "string" ? [{ text: node.content }] : node.content
    return [spans.map((span) => span.text).join("")]
  }
  return (node.children ?? []).flatMap(textsOf)
}
