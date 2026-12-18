// GENERATED from integrations/shared/controller.ts by scripts/sync-sidebar-view.sh. Do not edit.
// Host-agnostic sidecar controller: versioned multi-window cache, in-flight
// deduplication, single-flight build guard, and eg CLI argument/error helpers.
// Zero Node/host APIs so it runs identically in Node, Bun, and Claude Mods.

import type { SessionDoc, WindowId } from './session-view.ts'

export const ENGINE_COOLDOWN_MS = 5000
export const SESSION_CACHE_MAX = 32

export const WINDOW_TTL_MS: Record<WindowId, number> = {
  session: Infinity,
  '1h': 15_000,
  '24h': 60_000,
  '7d': 120_000,
  '30d': 120_000,
}

export type SessionArgsInput = {
  root: string
  since?: number
  window?: WindowId | string
  compare?: boolean
  agent?: string
  engineOnly?: boolean
}

/** Build `eg session --json` argv consistently across all host adapters. */
export function buildSessionArgs(opts: SessionArgsInput): string[] {
  const args = ['session', '--json']
  if (opts.engineOnly) {
    args.push('--engine-only', '--root', opts.root)
    return args
  }
  if (typeof opts.since === 'number') {
    args.push('--since', String(Math.max(0, Math.floor(opts.since))))
  }
  if (opts.agent) args.push('--agent', opts.agent)
  args.push('--root', opts.root)
  if (opts.window) args.push('--window', opts.window)
  if (opts.compare) args.push('--compare')
  return args
}

/** Human-readable error line for `eg` spawn or exit failures. */
export function describeEgFailure(
  code: number | string | null | undefined,
  stderrOrMsg = '',
  timedOut = false,
): string {
  if (code === 'ENOENT' || code === null || code === undefined) {
    if (code === 'ENOENT') return 'eg not found on PATH: install it or put it in ~/.local/bin'
    if (timedOut) return 'eg session timed out'
    return 'eg not found on PATH: install it or put it in ~/.local/bin'
  }
  if (timedOut) return 'eg session timed out'
  if (typeof code === 'number') {
    if (code === 2) return 'eg is too old for `eg session`: upgrade engram'
    if (code === 5) return 'eg index schema skew: run eg build'
    const line = stderrOrMsg.trim().split('\n')[0] || ''
    return `eg exit ${code}: ${line}`.trim()
  }
  const line = stderrOrMsg.trim().split('\n')[0] || ''
  return line || 'eg failed'
}

export type RunSessionResult = {
  doc: SessionDoc | null
  engine: SessionDoc['engine'] | null
  error: string
}

export type RunBuildResult = {
  ok: boolean
  error: string
  durationMs: number
}

export type ProbeDelta = {
  usageChanged?: boolean
  engineChanged?: boolean
}

type CacheEntry = {
  repo: string
  rawDoc: SessionDoc
  error: string
  usageVersion: number
  engineVersion: number
  fetchedAt: number
  scopedKey: string
  scopedDoc: SessionDoc | null
}

export type ControllerDeps = {
  runSession: (opts: {
    root: string
    since: number
    window: WindowId
    compare: boolean
    agent: string
    engineOnly?: boolean
  }) => Promise<RunSessionResult>
  runBuild?: (root: string) => Promise<RunBuildResult>
  scopeSession?: (rawDoc: SessionDoc) => SessionDoc
}

export type GetSessionRequest = {
  cacheKey: string
  repo: string
  winId: WindowId
  since: number
  agent: string
  force?: boolean
  nowMs?: number
  scopedKey?: string
  scopeDoc?: (rawDoc: SessionDoc) => SessionDoc
}

export class SessionController {
  private readonly deps: ControllerDeps
  private readonly repoVersions = new Map<string, { usage: number; engine: number }>()
  private readonly sessionCache = new Map<string, CacheEntry>()
  private readonly inFlightEg = new Map<string, Promise<RunSessionResult>>()
  private lastEngineOnlyAt = 0
  private buildInFlight = false

  constructor(deps: ControllerDeps) {
    this.deps = deps
  }

  get isBuilding(): boolean {
    return this.buildInFlight
  }

  clear(): void {
    this.repoVersions.clear()
    this.sessionCache.clear()
    this.inFlightEg.clear()
    this.lastEngineOnlyAt = 0
  }

  clearRepo(repo: string): void {
    this.repoVersions.delete(repo)
    for (const [key, entry] of this.sessionCache) {
      if (entry.repo === repo) this.sessionCache.delete(key)
    }
    for (const key of this.inFlightEg.keys()) {
      if (key.startsWith(`${repo}\0`)) this.inFlightEg.delete(key)
    }
  }

  recordProbe(repo: string, delta: ProbeDelta): { usage: number; engine: number } {
    const ver = this.repoVersions.get(repo) ?? { usage: 0, engine: 0 }
    if (delta.usageChanged) ver.usage++
    if (delta.engineChanged) ver.engine++
    this.repoVersions.set(repo, ver)
    return ver
  }

  async getSession(req: GetSessionRequest): Promise<{ doc: SessionDoc | null; rawDoc: SessionDoc | null; error: string }> {
    const nowMs = req.nowMs ?? Date.now()
    const force = Boolean(req.force)
    if (force) {
      this.clearRepo(req.repo)
    }

    const ver = this.repoVersions.get(req.repo) ?? { usage: 0, engine: 0 }
    const cached = this.sessionCache.get(req.cacheKey)
    const ttl = WINDOW_TTL_MS[req.winId] ?? 30_000
    const needsRefresh =
      force ||
      !cached?.rawDoc ||
      cached.usageVersion !== ver.usage ||
      (req.winId !== 'session' && nowMs - cached.fetchedAt >= ttl)

    let rawDoc: SessionDoc | null = cached?.rawDoc ?? null
    let error = cached?.error ?? ''

    if (needsRefresh) {
      const flightKey = `${req.repo}\0${req.winId}\0${req.winId === 'session' ? req.since : ''}\0${req.agent}`
      let pending = this.inFlightEg.get(flightKey)
      if (!pending) {
        pending = this.deps
          .runSession({
            root: req.repo,
            since: req.since,
            window: req.winId,
            compare: req.winId !== 'session',
            agent: req.agent,
          })
          .finally(() => {
            if (this.inFlightEg.get(flightKey) === pending) {
              this.inFlightEg.delete(flightKey)
            }
          })
        this.inFlightEg.set(flightKey, pending)
      }
      const res = await pending
      rawDoc = res.doc
      error = res.error
      if (rawDoc) {
        this.sessionCache.delete(req.cacheKey)
        if (this.sessionCache.size >= SESSION_CACHE_MAX) {
          const oldest = this.sessionCache.keys().next().value
          if (oldest !== undefined) this.sessionCache.delete(oldest)
        }
        this.sessionCache.set(req.cacheKey, {
          repo: req.repo,
          rawDoc,
          error,
          usageVersion: ver.usage,
          engineVersion: ver.engine,
          fetchedAt: nowMs,
          scopedKey: '',
          scopedDoc: null,
        })
      }
    } else if (cached) {
      // Promote hit to most-recently-used in Map iteration order.
      this.sessionCache.delete(req.cacheKey)
      this.sessionCache.set(req.cacheKey, cached)
      if (cached.engineVersion !== ver.engine && nowMs - this.lastEngineOnlyAt >= ENGINE_COOLDOWN_MS) {
        this.lastEngineOnlyAt = nowMs
        const res = await this.deps.runSession({
          root: req.repo,
          since: req.since,
          window: req.winId,
          compare: false,
          agent: req.agent,
          engineOnly: true,
        })
        if (res.engine && rawDoc) {
          rawDoc = { ...rawDoc, engine: res.engine }
          for (const entry of this.sessionCache.values()) {
            if (entry.repo === req.repo) {
              entry.rawDoc = { ...entry.rawDoc, engine: res.engine }
              entry.engineVersion = ver.engine
              entry.scopedDoc = null
            }
          }
        }
      }
    }

    let doc = rawDoc
    const scopeFn = req.scopeDoc ?? this.deps.scopeSession
    if (req.winId === 'session' && rawDoc && scopeFn) {
      const entry = this.sessionCache.get(req.cacheKey)
      const sKey = `${ver.usage}:${req.scopedKey ?? ''}`
      if (!force && entry && entry.rawDoc === rawDoc && entry.scopedDoc && entry.scopedKey === sKey) {
        doc = entry.scopedDoc
      } else {
        doc = scopeFn(rawDoc)
        if (entry) {
          entry.scopedKey = sKey
          entry.scopedDoc = doc
        }
      }
    }

    return { doc, rawDoc, error }
  }

  async runSingleFlightBuild(root: string): Promise<RunBuildResult & { conflict?: boolean }> {
    if (!this.deps.runBuild) {
      return { ok: false, error: 'build runner unavailable', durationMs: 0 }
    }
    if (this.buildInFlight) {
      return { ok: false, error: 'build already in progress', durationMs: 0, conflict: true }
    }
    this.buildInFlight = true
    try {
      const res = await this.deps.runBuild(root)
      this.clearRepo(root)
      return res
    } finally {
      this.buildInFlight = false
    }
  }
}
