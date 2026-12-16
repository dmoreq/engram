import { createHash } from 'node:crypto';
import { readFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { SidecarApp, Response } from 'sidecar_sdk';
import { toViewModel, WINDOWS, windowSince } from '../../shared/session-view.ts';
import { clearEgCache, inferLatestRepoFromGlobalLog, runEgSession } from './eg_runner.mjs';
import { scopeSessionDocToConversation } from './session_scope.mjs';
import { clearStateCache, convEgCallsFromLedger, readConversationState } from './state_reader.mjs';

const __dirname = dirname(fileURLToPath(import.meta.url));
const PUBLIC_DIR = join(__dirname, 'public');

const STATIC = {
  '/styles.css': ['styles.css', 'text/css; charset=utf-8'],
  '/app.js': ['app.js', 'application/javascript; charset=utf-8'],
};

const VALID_WINDOWS = new Set(WINDOWS.map((w) => w.id));

function normalizeWindow(raw) {
  return VALID_WINDOWS.has(raw) ? raw : 'session';
}

function makeEtag(parts) {
  return createHash('sha256').update(JSON.stringify(parts)).digest('hex').slice(0, 24);
}

export function makeSessionEtag({ winId, repo, error, doc, ledger }) {
  return makeEtag({
    winId,
    repo,
    error,
    calls: doc?.calls ?? null,
    errors: doc?.errors ?? null,
    misses: doc?.misses ?? null,
    stale: doc?.stale ?? null,
    saved: doc?.saved_tokens ?? null,
    index: doc?.index ?? null,
    recentTop: doc?.recent?.[0]?.t ?? null,
    tools: doc?.tools?.map((t) => [t.tool, t.calls, t.saved_tokens, t.errors, t.misses]) ?? null,
    attentionCount: doc?.anomalies?.length ?? 0,
    elsewhereCalls: doc?.elsewhere?.calls ?? 0,
    outdated: doc?.outdated_servers ?? 0,
    ledgerLen: ledger.length,
    ledgerLast: ledger[ledger.length - 1] ?? null,
  });
}

async function buildSessionPayload(data) {
  const convId = String(data.conversationId || app.config.conversationId || '');
  const winId = normalizeWindow(data.window);
  const force = data.force === '1' || data.force === 'true';
  if (force) {
    clearStateCache();
    clearEgCache();
  }

  const nowSec = Math.floor(Date.now() / 1000);
  const conv = readConversationState(convId);
  const repo = conv.repo || inferLatestRepoFromGlobalLog();
  const startedAt = conv.startedAt || nowSec;
  const since = windowSince(winId, startedAt, nowSec);

  const { doc: rawDoc, error } = await runEgSession({
    root: repo,
    since,
    compare: winId !== 'session',
    agent: 'antigravity',
  });

  const convEgCalls = winId === 'session' ? convEgCallsFromLedger(conv.ledger, since) : [];
  const doc =
    winId === 'session' && rawDoc
      ? scopeSessionDocToConversation(rawDoc, join(repo, '.engram', 'usage.log'), convEgCalls, since, nowSec)
      : rawDoc;

  const etag = makeSessionEtag({ winId, repo, error, doc, ledger: conv.ledger });

  if (!force && data.etag && data.etag === etag) {
    return { unchanged: true, etag, generatedAt: doc?.generated_at ?? nowSec };
  }

  const vm = doc
    ? toViewModel(doc, {
        ledger: conv.ledger,
        now: nowSec,
        maxTools: 20,
        suppressStaleAttention: true,
      })
    : null;
  const meta = doc
    ? {
        totalCalls: doc.calls,
        version: doc.engram_version || '',
        staleCalls: doc.funnel?.stale ?? doc.stale ?? 0,
        generatedAt: doc.generated_at ?? nowSec,
        scopeLabel: winId === 'session' ? 'this chat' : 'repo',
      }
    : null;
  return {
    ok: Boolean(vm),
    unchanged: false,
    etag,
    window: winId,
    repoDetected: Boolean(repo),
    error,
    meta,
    vm,
  };
}

const app = new SidecarApp();

app.page('/', () => readFileSync(join(PUBLIC_DIR, 'index.html'), 'utf8'));

for (const [route, [file, contentType]] of Object.entries(STATIC)) {
  app.api(
    route,
    () => new Response(readFileSync(join(PUBLIC_DIR, file), 'utf8'), { contentType }),
    'GET',
  );
}

app.api('/api/session', async (data) => buildSessionPayload(data), 'GET');

app.api('/api/refresh', async (data) => buildSessionPayload({ ...data, force: '1' }), 'POST');

app.run();
