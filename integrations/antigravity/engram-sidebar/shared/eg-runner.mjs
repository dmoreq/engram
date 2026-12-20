// GENERATED from integrations/shared/runtime/eg-runner.mjs by scripts/sync-sidebar-view.sh. Do not edit.
import { execFile } from 'node:child_process'
import { closeSync, existsSync, fstatSync, openSync, readSync, realpathSync } from 'node:fs'
import { homedir } from 'node:os'
import { join, resolve as resolvePath } from 'node:path'
import { promisify } from 'node:util'
import { buildSessionArgs, describeEgFailure as describeFailure } from './controller.mjs'
import { parseSessionDoc } from './session-view.mjs'

/**
 * Validate and normalize a candidate repository root.
 * Rejects null bytes, `/`, `homedir()`, and paths whose `.engram` resolves to `globalDir`.
 */
export function normalizeRepoRoot(candidate, globalDir = process.env.ENGRAM_GLOBAL_DIR || join(homedir(), '.engram')) {
  if (typeof candidate !== 'string' || !candidate || candidate.includes('\0')) return ''
  if (!candidate.startsWith('/')) return ''
  const resolved = resolvePath(candidate)
  if (resolved === '/') return ''
  const home = resolvePath(homedir())
  if (resolved === home) return ''
  const realHome = (() => {
    try { return realpathSync(home) } catch { return home }
  })()
  const realCandidate = (() => {
    try { return realpathSync(resolved) } catch { return resolved }
  })()
  if (realCandidate === '/' || realCandidate === realHome) return ''
  if (globalDir) {
    const resolvedGlobal = resolvePath(globalDir)
    const realGlobal = (() => {
      try { return realpathSync(resolvedGlobal) } catch { return resolvedGlobal }
    })()
    const candEn = join(realCandidate, '.engram')
    const realCandEn = (() => {
      try { return realpathSync(candEn) } catch { return candEn }
    })()
    if (realCandEn === realGlobal) return ''
  }
  return resolved
}

const execFileAsync = promisify(execFile)

let cachedBin = ''

export function clearEgCache() {
  cachedBin = ''
}

function candidates() {
  const home = homedir()
  return [
    process.env.ENGRAM_BIN,
    'eg',
    join(home, '.cargo', 'bin', 'eg'),
    join(home, '.local', 'bin', 'eg'),
  ].filter((v) => typeof v === 'string' && v.length > 0)
}

export function describeEgFailure(err) {
  if (!err) return 'eg failed'
  const timedOut = Boolean(err.killed || err.signal === 'SIGTERM')
  const code = err.code === 'ENOENT' ? 'ENOENT' : typeof err.code === 'number' ? err.code : null
  const msg = String(err.stderr || err.message || '')
  return describeFailure(code, msg, timedOut)
}

export async function runEgSession({
  root,
  since,
  window: winId,
  engineOnly = false,
  compare = false,
  agent = 'antigravity',
}) {
  if (!root) {
    return { doc: null, engine: null, error: 'Waiting for workspace path from conversation.' }
  }
  if (!existsSync(root)) {
    return { doc: null, engine: null, error: 'Workspace directory no longer exists.' }
  }
  const args = buildSessionArgs({ root, since, window: winId, compare, agent, engineOnly })

  const list = cachedBin ? [cachedBin] : candidates()
  let lastErr = null
  for (const bin of list) {
    try {
      const { stdout } = await execFileAsync(bin, args, {
        cwd: root,
        timeout: engineOnly ? 3000 : 5000,
        maxBuffer: 4 * 1024 * 1024,
      })
      cachedBin = bin
      if (engineOnly) {
        const parsed = JSON.parse(stdout)
        return { doc: null, engine: parsed?.engine ?? null, error: '' }
      }
      const doc = parseSessionDoc(stdout)
      if (!doc) {
        return { doc: null, engine: null, error: 'eg session returned unexpected schema' }
      }
      return { doc, engine: doc.engine ?? null, error: '' }
    } catch (err) {
      lastErr = err
      if (err?.code === 'ENOENT') {
        if (bin === cachedBin) cachedBin = ''
        continue
      }
      return { doc: null, engine: null, error: describeEgFailure(err) }
    }
  }
  return { doc: null, engine: null, error: describeEgFailure(lastErr) }
}

export async function runEgEngineDeep(root) {
  if (!root) return { arch: null, reuse: null, error: 'Waiting for workspace path from conversation.' }
  if (!existsSync(root)) return { arch: null, reuse: null, error: 'Workspace directory no longer exists.' }
  const list = cachedBin ? [cachedBin] : candidates()
  let lastErr = null
  for (const bin of list) {
    try {
      const { stdout } = await execFileAsync(bin, ['session', '--json', '--engine-deep', '--root', root], {
        cwd: root,
        timeout: 5000,
        maxBuffer: 2 * 1024 * 1024,
      })
      cachedBin = bin
      const parsed = JSON.parse(stdout)
      return { arch: parsed?.arch ?? null, reuse: parsed?.reuse ?? null, error: '' }
    } catch (err) {
      lastErr = err
      if (err?.code === 'ENOENT') {
        if (bin === cachedBin) cachedBin = ''
        continue
      }
      return { arch: null, reuse: null, error: describeEgFailure(err) }
    }
  }
  return { arch: null, reuse: null, error: describeEgFailure(lastErr) }
}

export async function runEgBuild(root) {
  if (!root) return { ok: false, error: 'Waiting for workspace path from conversation.', durationMs: 0 }
  if (!existsSync(root)) return { ok: false, error: 'Workspace directory no longer exists.', durationMs: 0 }
  const t0 = Date.now()
  const list = cachedBin ? [cachedBin] : candidates()
  let lastErr = null
  for (const bin of list) {
    try {
      await execFileAsync(bin, ['build', '--root', root], {
        cwd: root,
        timeout: 60_000,
        maxBuffer: 2 * 1024 * 1024,
      })
      cachedBin = bin
      return { ok: true, error: '', durationMs: Date.now() - t0 }
    } catch (err) {
      lastErr = err
      if (err?.code === 'ENOENT') {
        if (bin === cachedBin) cachedBin = ''
        continue
      }
      return { ok: false, error: describeEgFailure(err), durationMs: Date.now() - t0 }
    }
  }
  return { ok: false, error: describeEgFailure(lastErr), durationMs: Date.now() - t0 }
}

/**
 * Fallback repo inference from the tail of `~/.engram/usage.log` when a new
 * conversation has not yet recorded a workspace path in `meta.json` or its
 * transcript. Read-only, capped at 32 KiB.
 */
export function inferLatestRepoFromGlobalLog(logPath = join(homedir(), '.engram', 'usage.log')) {
  let fd = -1
  try {
    fd = openSync(logPath, 'r')
    const st = fstatSync(fd)
    if (st.size <= 0) return ''
    const cap = 32 * 1024
    const len = Math.min(st.size, cap)
    const pos = Math.max(0, st.size - len)
    const buf = Buffer.allocUnsafe(len)
    const read = readSync(fd, buf, 0, len, pos)
    const text = buf.subarray(0, read).toString('utf8')
    const lines = text.split('\n')
    for (let i = lines.length - 1; i >= 0; i--) {
      const line = lines[i]?.trim()
      if (!line) continue
      try {
        const obj = JSON.parse(line)
        const normalized = normalizeRepoRoot(obj?.repo)
        if (normalized) {
          return normalized
        }
      } catch {
        // Ignore partial first line or malformed line.
      }
    }
    return ''
  } catch {
    return ''
  } finally {
    if (fd >= 0) {
      try {
        closeSync(fd)
      } catch {}
    }
  }
}
