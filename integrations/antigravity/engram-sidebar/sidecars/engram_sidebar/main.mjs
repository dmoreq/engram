import { createHash, randomBytes, timingSafeEqual } from 'node:crypto'
import { readFileSync, statSync } from 'node:fs'
import { homedir } from 'node:os'
import { basename, dirname, join } from 'node:path'
import { fileURLToPath } from 'node:url'
import { SidecarApp, Response } from 'sidecar_sdk'
import { SessionController } from '../../shared/controller.mjs'
import { clearEgCache, inferLatestRepoFromGlobalLog, runEgBuild, runEgEngineDeep, runEgSession } from '../../shared/eg-runner.mjs'
import { scopeSessionDocToConversation } from '../../shared/session-scope.mjs'
import { toViewModel, WINDOWS, windowSince } from '../../shared/session-view.mjs'
import { TailCache } from '../../shared/tail-cache.mjs'
import { clearStateCache, convEgCallsFromLedger, readConversationState } from './state_reader.mjs'

const __dirname = dirname(fileURLToPath(import.meta.url))
const PUBLIC_DIR = join(__dirname, 'public')
const SIDECAR_BUILD_TOKEN = randomBytes(16).toString('hex')
const BOOT_TAG = randomBytes(6).toString('hex')

const STATIC = {
  '/styles.css': ['styles.css', 'text/css; charset=utf-8'],
  '/app_views.js': ['app_views.js', 'application/javascript; charset=utf-8'],
  '/app_tabs.js': ['app_tabs.js', 'application/javascript; charset=utf-8'],
  '/app.js': ['app.js', 'application/javascript; charset=utf-8'],
  '/patch_dom.js': ['patch_dom.js', 'application/javascript; charset=utf-8'],
}

const tailCache = new TailCache()
const engineDeepCache = new Map()
const engineDeepInFlight = new Map()
const LOOPBACK_HOST_RE = /^(?:127\.0\.0\.1|localhost|\[::1\])(?::\d{1,5})?$/i

function readHeader(req, name) {
  const headers = req?.headers
  if (!headers) return ''
  if (typeof headers.get === 'function') return String(headers.get(name) || '')
  const lower = name.toLowerCase()
  const val = headers[lower] ?? headers[name] ?? ''
  return Array.isArray(val) ? String(val[0] || '') : String(val)
}

function isAllowedLoopbackHost(req) {
  const host = readHeader(req, 'host').trim()
  if (!host) return true
  return LOOPBACK_HOST_RE.test(host)
}

function hasValidBuildToken(data, req) {
  const fromHeader = readHeader(req, 'x-engram-build-token')
  const fromData = typeof data?.buildToken === 'string' ? data.buildToken : ''
  const provided = fromHeader || fromData
  if (!provided || provided.length !== SIDECAR_BUILD_TOKEN.length) return false
  try {
    return timingSafeEqual(Buffer.from(provided, 'utf8'), Buffer.from(SIDECAR_BUILD_TOKEN, 'utf8'))
  } catch {
    return false
  }
}

function forbiddenJson(error = 'forbidden', status = 403) {
  return new Response(JSON.stringify({ ok: false, error }), {
    status,
    contentType: 'application/json',
  })
}
const controller = new SessionController({
  runSession: (opts) => runEgSession(opts),
  runBuild: (root) => runEgBuild(root),
})

function fileStamp(path) {
  try {
    const st = statSync(path)
    return `${st.ino}:${st.size}:${st.mtimeMs}`
  } catch {
    return ''
  }
}

const VALID_WINDOWS = new Set(WINDOWS.map((w) => w.id))

function normalizeWindow(raw) {
  return VALID_WINDOWS.has(raw) ? raw : 'session'
}

export function readUsageEntries(usageLogPath, since, agent) {
  try {
    const raw = readFileSync(usageLogPath, 'utf8')
    const entries = []
    for (const line of raw.split('\n')) {
      if (!line.trim()) continue
      try {
        const e = JSON.parse(line)
        if (typeof e?.ts !== 'number' || e.ts < since) continue
        if (agent && e.agent !== agent) continue
        entries.push(e)
      } catch {
        // Ignore malformed line.
      }
    }
    return { readable: true, entries }
  } catch {
    return { readable: false, entries: [] }
  }
}

function makeEtag(parts) {
  return createHash('sha256').update(JSON.stringify(parts)).digest('hex').slice(0, 24)
}

export function makeSessionEtag({ winId, repo, error, doc, ledger, pending = [], subagentCount = 0 }) {
  return makeEtag({
    winId,
    repo,
    error,
    calls: doc?.calls ?? null,
    errors: doc?.errors ?? null,
    misses: doc?.misses ?? null,
    stale: doc?.stale ?? null,
    saved: doc?.saved_tokens ?? null,
    netSaved: doc?.net_saved_tokens ?? null,
    index: doc?.index ?? null,
    engine: doc?.engine ?? null,
    recentTop: doc?.recent?.[0]?.t ?? null,
    tools: doc?.tools?.map((t) => [t.tool, t.calls, t.saved_tokens, t.errors, t.misses]) ?? null,
    previous: doc?.previous ?? null,
    elsewhereCalls: doc?.elsewhere?.calls ?? 0,
    elsewhereRepos: doc?.elsewhere?.repos ?? null,
    ledgerLen: ledger.length,
    ledgerLast: ledger[ledger.length - 1] ?? null,
    pending,
    subagentCount,
  })
}

async function buildSessionPayload(data) {
  const convId = String(data.conversationId || app.config.conversationId || '')
  const winId = normalizeWindow(data.window)
  const subagents = data.subagents === 'parent' ? 'parent' : 'all'
  const force = data.force === '1' || data.force === 'true'
  if (force) {
    clearStateCache()
    clearEgCache()
    tailCache.clear()
    controller.clear()
  }

  const nowMs = Date.now()
  const nowSec = Math.floor(nowMs / 1000)
  const conv = readConversationState(convId, undefined, { subagents })
  const repo = conv.repo || inferLatestRepoFromGlobalLog()
  const startedAt = conv.startedAt || nowSec
  const since = windowSince(winId, startedAt, nowSec)
  const globalDir = process.env.ENGRAM_GLOBAL_DIR || join(homedir(), '.engram')
  const cacheKey = `${convId}\0${winId}\0${subagents}\0${repo}`
  const probe = tailCache.probeWorkspace({ repo, globalDir, convDir: conv.convDir })
  const ver = controller.recordProbe(repo, {
    usageChanged: probe.usageChanged,
    engineChanged: probe.engineChanged,
  })

  const convEgCalls = winId === 'session' ? convEgCallsFromLedger(conv.ledger, since) : []
  const lastCall = convEgCalls[convEgCalls.length - 1]
  const scopedKey = `${ver.usage}:${since}:${convEgCalls.length}:${lastCall?.ts_ms ?? lastCall?.t ?? 0}:${lastCall?.tool ?? ''}`

  const { doc, error } = await controller.getSession({
    cacheKey,
    repo,
    winId,
    since,
    agent: 'antigravity',
    force,
    nowMs,
    scopedKey,
    scopeDoc:
      winId === 'session'
        ? (rawDoc) =>
            scopeSessionDocToConversation(
              rawDoc,
              join(repo, '.engram', 'usage.log'),
              convEgCalls,
              since,
              nowSec,
              readUsageEntries,
              join(globalDir, 'usage.log'),
            )
        : undefined,
  })

  const etag = makeSessionEtag({
    winId,
    repo,
    error,
    doc,
    ledger: conv.ledger,
    pending: conv.pending,
    subagentCount: conv.subagentCount,
  })

  if (!force && data.etag && data.etag === etag) {
    return { unchanged: true, etag, generatedAt: doc?.generated_at ?? nowSec }
  }

  const vm = doc
    ? toViewModel(doc, {
        ledger: conv.ledger,
        now: nowSec,
        maxTools: 20,
        pending: conv.pending,
        subagentCount: conv.subagentCount,
        directivesInjected: conv.injectedDirectiveCards,
        recallsInjected: conv.injectedRecallCards,
      })
    : null
  const meta = doc
    ? {
        totalCalls: doc.calls,
        version: doc.engram_version || '',
        staleCalls: doc.funnel?.stale ?? doc.stale ?? 0,
        generatedAt: doc.generated_at ?? nowSec,
        scopeLabel: winId === 'session' ? 'this chat' : 'repo',
        repo,
        repoName: repo ? basename(repo) : '',
        subagentCount: conv.subagentCount,
      }
    : null
  return {
    ok: Boolean(vm),
    unchanged: false,
    etag,
    window: winId,
    repoDetected: Boolean(repo),
    error,
    meta,
    vm,
  }
}

const app = new SidecarApp()

app.page('/', () =>
  new Response(
    readFileSync(join(PUBLIC_DIR, 'index.html'), 'utf8')
      .replace('__SIDECAR_BUILD_TOKEN__', SIDECAR_BUILD_TOKEN)
      .replaceAll('__BOOT_TAG__', BOOT_TAG),
    { contentType: 'text/html; charset=utf-8', headers: { 'Cache-Control': 'no-store' } },
  ),
)

for (const [route, [file, contentType]] of Object.entries(STATIC)) {
  app.api(
    route,
    () =>
      new Response(readFileSync(join(PUBLIC_DIR, file), 'utf8'), {
        contentType,
        headers: { 'Cache-Control': 'no-store' },
      }),
    'GET',
  )
}

app.api('/api/session', async (data, req) => {
  if (!isAllowedLoopbackHost(req)) return forbiddenJson('invalid host')
  const force = data?.force === '1' || data?.force === 'true'
  if (force && !hasValidBuildToken(data, req)) return forbiddenJson('missing or invalid build token')
  return buildSessionPayload(data)
}, 'GET')

app.api('/api/engine-deep', async (data, req) => {
  if (!isAllowedLoopbackHost(req)) return forbiddenJson('invalid host')
  const force = data?.force === '1' || data?.force === 'true'
  if (force && !hasValidBuildToken(data, req)) return forbiddenJson('missing or invalid build token')
  const convId = String(data?.conversationId || app.config.conversationId || '')
  const conv = readConversationState(convId)
  const repo = conv.repo || inferLatestRepoFromGlobalLog()
  if (!repo) return { ok: false, arch: null, reuse: null, error: 'no repo detected' }
  const idxStamp = fileStamp(join(repo, '.engram', 'index.db'))
  const memStamp = fileStamp(join(repo, '.engram', 'memory.db'))
  const key = `${repo}\0${idxStamp}\0${memStamp}`
  if (!force && engineDeepCache.has(key)) {
    return { ok: true, repo, ...engineDeepCache.get(key) }
  }
  let pending = engineDeepInFlight.get(key)
  if (!pending) {
    pending = runEgEngineDeep(repo).finally(() => {
      if (engineDeepInFlight.get(key) === pending) {
        engineDeepInFlight.delete(key)
      }
    })
    engineDeepInFlight.set(key, pending)
  }
  const res = await pending
  if (!res.error) {
    if (engineDeepCache.size >= 16) {
      const oldest = engineDeepCache.keys().next().value
      if (oldest !== undefined) engineDeepCache.delete(oldest)
    }
    engineDeepCache.set(key, { arch: res.arch, reuse: res.reuse })
  }
  return { ok: !res.error, repo, arch: res.arch, reuse: res.reuse, error: res.error || '' }
}, 'GET')

app.api('/api/refresh', async (data, req) => {
  if (!isAllowedLoopbackHost(req)) return forbiddenJson('invalid host')
  if (!hasValidBuildToken(data, req)) return forbiddenJson('missing or invalid build token')
  return buildSessionPayload({ ...data, force: '1' })
}, 'POST')

app.api('/api/build', async (data, req) => {
  if (!isAllowedLoopbackHost(req)) return forbiddenJson('invalid host')
  if (!hasValidBuildToken(data, req)) return forbiddenJson('missing or invalid build token')
  const convId = String(data?.conversationId || app.config.conversationId || '')
  const conv = readConversationState(convId)
  const expectedRepo = conv.repo || inferLatestRepoFromGlobalLog()
  const reqRepo = typeof data?.repo === 'string' ? data.repo : ''
  if (!expectedRepo || reqRepo !== expectedRepo) {
    return forbiddenJson('repo mismatch', 400)
  }
  const res = await controller.runSingleFlightBuild(expectedRepo)
  if (res.conflict) {
    return forbiddenJson(res.error, 409)
  }
  tailCache.clear()
  return { ok: res.ok, error: res.error, durationMs: res.durationMs }
}, 'POST')

app.run()
