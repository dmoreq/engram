// `eg` resolution, session read and the snapshot file.

import assert from "node:assert/strict"
import { mkdtemp, readFile, stat } from "node:fs/promises"
import { tmpdir } from "node:os"
import { join } from "node:path"
import test from "node:test"

import {
  SNAPSHOT_SCHEMA,
  resolveEg,
  runSessionJson,
  sessionArgs,
  snapshotPath,
  snapshotPayload,
  writeSnapshot,
} from "../eg.mjs"

const isFile = (paths) => (candidate) => paths.includes(candidate)

test("ENGRAM_BIN wins over PATH and the home candidates", () => {
  const bin = resolveEg({
    env: { ENGRAM_BIN: "/opt/eg", PATH: "/bin" },
    home: "/srv/agent",
    exists: isFile(["/bin/eg", "/srv/agent/.cargo/bin/eg"]),
  })
  assert.equal(bin, "/opt/eg")
})

test("eg on PATH wins over the home candidates", () => {
  const bin = resolveEg({ env: { PATH: "/none:/bin" }, home: "/srv/agent", exists: isFile(["/bin/eg", "/srv/agent/.local/bin/eg"]) })
  assert.equal(bin, "/bin/eg")
})

test("the home candidates cover cargo and local installs", () => {
  assert.equal(
    resolveEg({ env: { PATH: "" }, home: "/srv/agent", exists: isFile(["/srv/agent/.local/bin/eg"]) }),
    "/srv/agent/.local/bin/eg",
  )
  assert.equal(resolveEg({ env: { PATH: "" }, home: "/srv/agent", exists: isFile([]) }), "eg")
})

test("session args scope the read to the agent and the repository", () => {
  assert.deepEqual(sessionArgs({ root: "/repo" }), ["session", "--json", "--agent", "opencode", "--root", "/repo"])
  assert.deepEqual(sessionArgs({ root: "/repo", window: "24h", agent: "test" }), [
    "session",
    "--json",
    "--agent",
    "test",
    "--root",
    "/repo",
    "--window",
    "24h",
  ])
})

test("runSessionJson parses stdout and bounds the call", () => {
  const calls = []
  const run = (bin, args, options) => {
    calls.push({ bin, args, options })
    return JSON.stringify({ schema: "engram.session/2", calls: 3 })
  }
  const doc = runSessionJson({ bin: "/opt/eg", root: "/repo", run })
  assert.equal(doc.calls, 3)
  assert.equal(calls.length, 1)
  assert.equal(calls[0].bin, "/opt/eg")
  assert.equal(calls[0].options.timeout, 5000)
  assert.deepEqual(calls[0].options.stdio, ["ignore", "pipe", "ignore"])
})

test("runSessionJson surfaces a failed read and bad JSON", () => {
  assert.throws(() => runSessionJson({ bin: "eg", root: "/repo", run: () => { throw new Error("exit 1") } }))
  assert.throws(() => runSessionJson({ bin: "eg", root: "/repo", run: () => "not json" }))
})

test("the snapshot sits in the repository's .engram directory", () => {
  assert.equal(snapshotPath("/repo"), "/repo/.engram/opencode-sidebar.json")
})

test("snapshotPayload carries the schema, the directory and the error", () => {
  const payload = snapshotPayload({ root: "/repo", vm: { kind: "ready" }, now: 42, version: "1.5.0" })
  assert.equal(payload.schema, SNAPSHOT_SCHEMA)
  assert.equal(payload.writtenAt, 42)
  assert.equal(payload.directory, "/repo")
  assert.equal(payload.version, "1.5.0")
  assert.equal(payload.error, null)
  assert.equal(payload.vm.kind, "ready")
})

test("writeSnapshot replaces atomically with owner-only permissions", async () => {
  const root = await mkdtemp(join(tmpdir(), "engram-opencode-"))
  const payload = snapshotPayload({ root, vm: null, error: "boom", now: 7 })
  const target = writeSnapshot(root, payload)

  assert.equal(target, snapshotPath(root))
  assert.deepEqual(JSON.parse(await readFile(target, "utf8")), payload)
  assert.equal((await stat(target)).mode & 0o777, 0o600)
  await assert.rejects(stat(`${target}.tmp`), { code: "ENOENT" })

  const next = snapshotPayload({ root, vm: { kind: "waiting" }, now: 8 })
  writeSnapshot(root, next)
  assert.deepEqual(JSON.parse(await readFile(target, "utf8")), next)
})
