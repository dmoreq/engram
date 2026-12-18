import { createHash, randomBytes } from 'node:crypto'
import { readFileSync } from 'node:fs'
import { homedir } from 'node:os'
import { dirname, join } from 'node:path'
import { fileURLToPath } from 'node:url'
import { SidecarApp, Response } from 'sidecar_sdk'
import { SessionController } from '../../shared/controller.ts'
import { clearEgCache, inferLatestRepoFromGlobalLog, runEgBuild, runEgSession } from '../../shared/eg-runner.mjs'
import { scopeSessionDocToConversation } from '../../shared/session-scope.ts'
import { toViewModel, WINDOWS, windowSince } from '../../shared/session-view.ts'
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
const controller = new SessionController({
  runSession: (opts) => runEgSession(opts),
  runBuild: (root) => runEgBuild(root),
})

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
    elsewhereCalls: doc?.elsewhere?.calls ?? 0,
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

app.api('/api/session', async (data) => buildSessionPayload(data), 'GET')

app.api('/api/refresh', async (data) => buildSessionPayload({ ...data, force: '1' }), 'POST')

app.api('/api/build', async (data) => {
  const token = typeof data?.buildToken === 'string' ? data.buildToken : ''
  if (token !== SIDECAR_BUILD_TOKEN) {
    return new Response(JSON.stringify({ ok: false, error: 'forbidden' }), {
      status: 403,
      contentType: 'application/json',
    })
  }
  const convId = String(data?.conversationId || app.config.conversationId || '')
  const conv = readConversationState(convId)
  const expectedRepo = conv.repo || inferLatestRepoFromGlobalLog()
  const reqRepo = typeof data?.repo === 'string' ? data.repo : ''
  if (!expectedRepo || reqRepo !== expectedRepo) {
    return new Response(JSON.stringify({ ok: false, error: 'repo mismatch' }), {
      status: 400,
      contentType: 'application/json',
    })
  }
  const res = await controller.runSingleFlightBuild(expectedRepo)
  if (res.conflict) {
    return new Response(JSON.stringify({ ok: false, error: res.error }), {
      status: 409,
      contentType: 'application/json',
    })
  }
  tailCache.clear()
  return { ok: res.ok, error: res.error, durationMs: res.durationMs }
}, 'POST')

app.run()
