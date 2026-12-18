// GENERATED from integrations/shared/runtime/tail-cache.mjs by scripts/sync-sidebar-view.sh. Do not edit.
import { existsSync, readdirSync, statSync } from 'node:fs'
import { join } from 'node:path'

function fileStamp(path) {
  try {
    const st = statSync(path)
    return { exists: true, ino: st.ino, size: st.size, mtimeMs: st.mtimeMs }
  } catch {
    return { exists: false, ino: 0, size: 0, mtimeMs: 0 }
  }
}

function dirStamp(dir) {
  try {
    const entries = readdirSync(dir).sort()
    const parts = []
    for (const name of entries) {
      const st = statSync(join(dir, name))
      parts.push(`${name}:${st.ino}:${st.size}:${st.mtimeMs}`)
    }
    return parts.join('|')
  } catch {
    return ''
  }
}

/**
 * Tracks file stamps (ino, size, mtimeMs) and byte offsets for `.engram/` + `pending/`
 * so sidecars can short-circuit `eg session` invocations when no watched artifact changed.
 * Resets tracked offset when `ino` changes or `size < offset` (rotation/compaction).
 */
export class TailCache {
  constructor() {
    this.stamps = new Map()
    this.offsets = new Map()
  }

  clear() {
    this.stamps.clear()
    this.offsets.clear()
  }

  /**
   * Returns `{ changed: boolean, rotated: string[] }` for the given paths.
   */
  probeFiles(paths) {
    let changed = false
    const rotated = []
    for (const p of paths) {
      if (!p) continue
      const cur = fileStamp(p)
      const prev = this.stamps.get(p)
      const prevOffset = this.offsets.get(p) ?? 0
      if (
        !prev ||
        prev.exists !== cur.exists ||
        prev.ino !== cur.ino ||
        prev.size !== cur.size ||
        prev.mtimeMs !== cur.mtimeMs
      ) {
        changed = true
        if (prev && (prev.ino !== cur.ino || cur.size < prevOffset)) {
          rotated.push(p)
          this.offsets.set(p, 0)
        } else {
          this.offsets.set(p, cur.size)
        }
        this.stamps.set(p, cur)
      }
    }
    return { changed, rotated }
  }

  /**
   * Returns `{ changed, usageChanged, engineChanged, pendingChanged, rotated }`
   * for a repo `.engram/`, global `.engram/`, and optional conversation scratch dir.
   */
  probeWorkspace({ repo, globalDir, convDir = '' }) {
    const usagePaths = []
    const enginePaths = []

    if (repo) {
      const en = join(repo, '.engram')
      usagePaths.push(join(en, 'usage.log'), join(en, 'usage.rollup.jsonl'))
      enginePaths.push(
        join(en, 'index.db'),
        join(en, 'index.db-wal'),
        join(en, 'memory.db'),
        join(en, 'memory.db-wal'),
        join(en, 'embed-status.json'),
        join(en, 'build.lock'),
      )
    }
    if (globalDir) {
      usagePaths.push(join(globalDir, 'usage.log'), join(globalDir, 'usage.rollup.jsonl'))
      enginePaths.push(join(globalDir, 'memory.db'), join(globalDir, 'memory.db-wal'))
    }

    const uProbe = this.probeFiles(usagePaths)
    const eProbe = this.probeFiles(enginePaths)

    let pendingChanged = false
    if (convDir) {
      const pendingDir = join(convDir, 'scratch', '.engram_sidebar', 'pending')
      const curDir = existsSync(pendingDir) ? dirStamp(pendingDir) : ''
      const prevDir = this.stamps.get(`dir:${pendingDir}`)
      if (prevDir !== curDir) {
        pendingChanged = true
        this.stamps.set(`dir:${pendingDir}`, curDir)
      }
    }

    return {
      changed: uProbe.changed || eProbe.changed || pendingChanged,
      usageChanged: uProbe.changed,
      engineChanged: eProbe.changed,
      pendingChanged,
      rotated: [...uProbe.rotated, ...eProbe.rotated],
    }
  }
}
