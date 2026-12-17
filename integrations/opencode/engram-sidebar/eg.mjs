// `eg` resolution and the panel snapshot file.
//
// The GUI script runs in the desktop window and cannot capture process output
// (`host.foreground` returns only a status), so the server part runs `eg session`
// and writes the view model here. The window reads it back through
// `client.file.read`. The file lives under the repository's `.engram/` directory,
// the only place runtime writers in this project may touch.

import { execFileSync } from "node:child_process"
import { existsSync, mkdirSync, renameSync, writeFileSync } from "node:fs"
import { homedir } from "node:os"
import { join } from "node:path"

export const SNAPSHOT_DIR = ".engram"
export const SNAPSHOT_FILE = "opencode-sidebar.json"
export const SNAPSHOT_SCHEMA = "engram.opencode-sidebar/1"
export const SESSION_TIMEOUT_MS = 5000
export const MAX_BUFFER = 4 * 1024 * 1024

/** The snapshot path the server writes and the window reads. */
export function snapshotPath(root) {
  return join(root, SNAPSHOT_DIR, SNAPSHOT_FILE)
}

/** `eg` on `PATH`, by absolute candidate, or bare `eg` as the last resort. */
export function resolveEg({ env = process.env, home = homedir(), exists = existsSync } = {}) {
  if (env.ENGRAM_BIN) return env.ENGRAM_BIN
  for (const dir of (env.PATH ?? "").split(":")) {
    if (!dir) continue
    const candidate = join(dir, "eg")
    if (exists(candidate)) return candidate
  }
  for (const candidate of [join(home, ".cargo", "bin", "eg"), join(home, ".local", "bin", "eg")]) {
    if (exists(candidate)) return candidate
  }
  return "eg"
}

/** Arguments for one session read; `window` is `session`, `1h`, `24h`, `7d` or `30d`. */
export function sessionArgs({ root, agent = "opencode", window } = {}) {
  const args = ["session", "--json", "--agent", agent, "--root", root]
  if (window) args.push("--window", window)
  return args
}

/** Run `eg session --json` and parse it. Throws on a non-zero exit or bad JSON. */
export function runSessionJson({
  bin,
  root,
  agent = "opencode",
  window,
  timeout = SESSION_TIMEOUT_MS,
  run = execFileSync,
} = {}) {
  const stdout = run(bin, sessionArgs({ root, agent, window }), {
    encoding: "utf8",
    timeout,
    maxBuffer: MAX_BUFFER,
    stdio: ["ignore", "pipe", "ignore"],
  })
  return JSON.parse(stdout)
}

/** Shape the window renders. `vm` is null with an `error` when the last read failed. */
export function snapshotPayload({ root, vm, error = null, now = Math.floor(Date.now() / 1000), version = null }) {
  return { schema: SNAPSHOT_SCHEMA, writtenAt: now, directory: root, version, error, vm }
}

/** Write the snapshot atomically with owner-only permissions. Returns its path. */
export function writeSnapshot(root, payload) {
  const target = snapshotPath(root)
  const dir = join(root, SNAPSHOT_DIR)
  mkdirSync(dir, { recursive: true })
  const temporary = `${target}.tmp`
  writeFileSync(temporary, JSON.stringify(payload), { mode: 0o600 })
  renameSync(temporary, target)
  return target
}
