import assert from 'node:assert/strict';
import { mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { test } from 'node:test';
import { describeEgFailure, inferLatestRepoFromGlobalLog, runEgSession } from '../../shared/eg-runner.mjs';
import { scopeSessionDocToConversation } from '../../shared/session-scope.mjs';
import { TailCache } from '../../shared/tail-cache.mjs';
import {
  brainPath,
  clearStateCache,
  convEgCallsFromLedger,
  isValidConversationId,
  mergeLedgers,
  readConversationState,
  readTranscriptInfo,
} from './state_reader.mjs';

const readUsage = (p, since, agent) => {
  try {
    const entries = readFileSync(p, 'utf8')
      .split('\n')
      .filter((l) => l.trim())
      .map((l) => JSON.parse(l))
      .filter((e) => typeof e?.ts === 'number' && e.ts >= since && (!agent || e.agent === agent));
    return { readable: true, entries };
  } catch {
    return { readable: false, entries: [] };
  }
};

test('isValidConversationId accepts UUIDs and valid v1 ids and rejects traversal', () => {
  assert.equal(isValidConversationId('20eb4e85-77a4-47ba-aaa0-45355f7a3053'), true);
  assert.equal(isValidConversationId('v1/realm/user@host/leaf-1'), true);
  assert.equal(isValidConversationId('../etc/passwd'), false);
  assert.equal(isValidConversationId('v1/realm/../leaf'), false);
  assert.equal(isValidConversationId(''), false);
});

test('brainPath enforces brain directory containment', () => {
  const tmp = mkdtempSync(join(tmpdir(), 'eg-sidecar-brain-'));
  try {
    mkdirSync(join(tmp, 'brain', 'aaaaaaaa-bbbb-cccc-dddd-eeeeeeeeeeee'), { recursive: true });
    const ok = brainPath(tmp, 'aaaaaaaa-bbbb-cccc-dddd-eeeeeeeeeeee', 'meta.json');
    assert.equal(ok?.endsWith('meta.json'), true);
    assert.equal(brainPath(tmp, '../outside', 'meta.json'), null);
  } finally {
    rmSync(tmp, { recursive: true, force: true });
  }
});

test('scopeSessionDocToConversation enforces strict S1 isolation and preserves index', () => {
  const tmp = mkdtempSync(join(tmpdir(), 'eg-s1-scope-'));
  try {
    const now = 1_797_417_000;
    const logPath = join(tmp, 'usage.log');
    const lines = [
      { ts: now - 100, tool: 'search', agent: 'antigravity', exit_code: 0, result_count: 2, shown: 2, latency_us: 10_000, output_bytes: 500, stale: false },
      { ts: now - 90, tool: 'context', agent: 'antigravity', exit_code: 0, result_count: 3, shown: 3, latency_us: 20_000, output_bytes: 900, stale: false },
      { ts: now - 50, tool: 'context', agent: 'antigravity', exit_code: 0, result_count: 4, shown: 4, latency_us: 30_000, output_bytes: 1200, stale: false },
    ];
    writeFileSync(logPath, `${lines.map((l) => JSON.stringify(l)).join('\n')}\n`);

    const repoDoc = {
      schema: 'engram.session/1',
      engram_version: '1.4.1',
      generated_at: now,
      scope: { repo: tmp, agent: 'antigravity', since: now - 200 },
      calls: 3,
      index: { symbols: 100, stale_files: 0 },
      elsewhere: { calls: 0, repos: [] },
      outdated_servers: 0,
      tools: [],
      pillars: [],
    };

    // 0 conv calls -> returns 0 calls while preserving index
    const empty = scopeSessionDocToConversation(repoDoc, logPath, [], now - 200, now, readUsage);
    assert.equal(empty.calls, 0);
    assert.deepEqual(empty.index, { symbols: 100, stale_files: 0 });

    // Only 1 search call in this chat -> strips both foreign context calls
    const convCalls = convEgCallsFromLedger([{ t: now - 100, k: 'eg:search' }, { t: now - 80, k: 'eg:session' }], now - 200);
    assert.equal(convCalls.length, 1);
    const scoped = scopeSessionDocToConversation(repoDoc, logPath, convCalls, now - 200, now, readUsage);
    assert.equal(scoped.calls, 1);
    assert.equal(scoped.saved_tokens, 700);
    assert.equal(scoped.measured.calls, 1);
    assert.equal(scoped.measured.avg_bytes, 500);
  } finally {
    rmSync(tmp, { recursive: true, force: true });
  }
});

test('scopeSessionDocToConversation does not leak sibling session calls when doc.calls <= convEgCalls.length', () => {
  const tmp = mkdtempSync(join(tmpdir(), 'eg-s1-sibling-'));
  try {
    const now = 1_797_417_000;
    const logPath = join(tmp, 'usage.log');
    // Only a sibling chat's context call exists in usage.log (doc.calls === 1).
    writeFileSync(
      logPath,
      `${JSON.stringify({ ts: now - 50, tool: 'context', agent: 'antigravity', exit_code: 0, result_count: 2, shown: 2, latency_us: 10_000, output_bytes: 500 })}\n`,
    );
    const repoDoc = {
      schema: 'engram.session/1',
      engram_version: '1.4.1',
      generated_at: now,
      scope: { repo: tmp, agent: 'antigravity', since: now - 200 },
      calls: 1,
      index: { symbols: 100, stale_files: 0 },
      elsewhere: { calls: 0, repos: [] },
      outdated_servers: 0,
      tools: [],
      pillars: [],
    };
    const convCalls = convEgCallsFromLedger([{ t: now - 100, k: 'eg:search' }], now - 200);
    const scoped = scopeSessionDocToConversation(repoDoc, logPath, convCalls, now - 200, now, readUsage);
    assert.equal(scoped.calls, 0);
    assert.deepEqual(scoped.index, { symbols: 100, stale_files: 0 });
  } finally {
    rmSync(tmp, { recursive: true, force: true });
  }
});

test('scopeSessionDocToConversation matches nested worktree entries from global usage.log', () => {
  const tmp = mkdtempSync(join(tmpdir(), 'eg-s1-worktree-'));
  try {
    const now = 1_797_417_000;
    const localLog = join(tmp, 'local-usage.log');
    const globalLog = join(tmp, 'global-usage.log');
    writeFileSync(localLog, '');
    writeFileSync(
      globalLog,
      [
        { ts: now - 80, tool: 'mem_query', repo: `${tmp}/.tmp/worktrees/w01`, agent: 'antigravity', exit_code: 0, result_count: 1, shown: 1, latency_us: 12_000, output_bytes: 400 },
        { ts: now - 70, tool: 'search', repo: `${tmp}/.tmp/worktrees/w01`, agent: 'antigravity', exit_code: 0, result_count: 2, shown: 2, latency_us: 18_000, output_bytes: 800 },
        { ts: now - 60, tool: 'search', repo: '/tmp/other-repo', agent: 'antigravity', exit_code: 0, result_count: 5, shown: 5, latency_us: 15_000, output_bytes: 2000 },
      ]
        .map((l) => JSON.stringify(l))
        .join('\n') + '\n',
    );
    const repoDoc = {
      schema: 'engram.session/1',
      engram_version: '1.4.1',
      generated_at: now,
      scope: { repo: tmp, agent: 'antigravity', since: now - 200 },
      calls: 0,
      index: { symbols: 100, stale_files: 0 },
      elsewhere: { calls: 0, repos: [] },
      outdated_servers: 0,
      tools: [],
      pillars: [],
    };
    const convCalls = convEgCallsFromLedger(
      [
        { t: now - 80, k: 'eg:mem_query' },
        { t: now - 70, k: 'eg:search' },
      ],
      now - 200,
    );
    const scoped = scopeSessionDocToConversation(repoDoc, localLog, convCalls, now - 200, now, readUsage, globalLog);
    assert.equal(scoped.calls, 2);
    assert.equal(scoped.measured.calls, 2);
    assert.equal(scoped.measured.avg_bytes, 600);
  } finally {
    rmSync(tmp, { recursive: true, force: true });
  }
});

test('scopeSessionDocToConversation matches long-running eg calls using ms execution window', () => {
  const tmp = mkdtempSync(join(tmpdir(), 'eg-s1-long-ms-'));
  try {
    const now = 1_797_458_200;
    const logPath = join(tmp, 'usage.log');
    writeFileSync(
      logPath,
      JSON.stringify({
        ts: now - 60,
        tool: 'reuse',
        repo: tmp,
        agent: 'antigravity',
        exit_code: 0,
        result_count: 1,
        shown: 1,
        latency_us: 26_700_000,
        output_bytes: 512,
      }) + '\n',
    );
    const repoDoc = {
      schema: 'engram.session/1',
      engram_version: '1.5.0',
      generated_at: now,
      scope: { repo: tmp, agent: 'antigravity', since: now - 200 },
      calls: 1,
      index: { symbols: 100, stale_files: 0 },
      elsewhere: { calls: 0, repos: [] },
      outdated_servers: 0,
      tools: [],
      pillars: [],
    };
    const convCalls = convEgCallsFromLedger([{ t: now - 33, k: 'eg:reuse', ms: 27_000 }], now - 200);
    const scoped = scopeSessionDocToConversation(repoDoc, logPath, convCalls, now - 200, now, readUsage);
    assert.equal(scoped.calls, 1);
    assert.equal(scoped.measured.calls, 1);
  } finally {
    rmSync(tmp, { recursive: true, force: true });
  }
});

test('readTranscriptInfo tails incrementally and readConversationState merges hook + transcript', () => {
  clearStateCache();
  const tmp = mkdtempSync(join(tmpdir(), 'eg-sidecar-state-'));
  try {
    const convId = 'aaaaaaaa-bbbb-cccc-dddd-eeeeeeeeeeee';
    const convDir = join(tmp, 'brain', convId);
    mkdirSync(join(convDir, '.system_generated', 'logs'), { recursive: true });
    mkdirSync(join(convDir, 'scratch', '.engram_sidebar'), { recursive: true });

    const now = Math.floor(Date.now() / 1000);
    writeFileSync(
      join(convDir, 'scratch', '.engram_sidebar', 'meta.json'),
      JSON.stringify({ conversationId: convId, repo: '/tmp/my-repo', startedAt: now - 30 }),
    );
    writeFileSync(
      join(convDir, 'scratch', '.engram_sidebar', 'ledger.jsonl'),
      `${JSON.stringify({ t: now - 10, k: 'discover', ms: 25, sym: true })}\n`,
    );

    const tPath = join(convDir, '.system_generated', 'logs', 'transcript.jsonl');
    const step1 = {
      type: 'PLANNER_RESPONSE',
      created_at: new Date((now - 10) * 1000).toISOString(),
      tool_calls: [{ name: 'grep_search', args: { Query: 'foo' } }],
    };
    const step2 = {
      type: 'GENERIC',
      created_at: new Date((now - 9) * 1000).toISOString(),
      content: 'x'.repeat(1200),
    };
    writeFileSync(tPath, `${JSON.stringify(step1)}\n${JSON.stringify(step2)}\n`);

    const tInfo = readTranscriptInfo(tPath);
    assert.equal(tInfo.entries.length, 1);
    assert.equal(tInfo.entries[0].n, 1200);
    assert.equal(tInfo.truncated, false);

    const state = readConversationState(convId, [tmp]);
    assert.equal(state.found, true);
    assert.equal(state.repo, '/tmp/my-repo');
    assert.equal(state.ledger.length, 1);
    assert.equal(state.ledger[0].ms, 25);
    assert.equal(state.ledger[0].n, 1200);
    assert.equal(state.transcriptTruncated, false);
  } finally {
    rmSync(tmp, { recursive: true, force: true });
  }
});

test('readConversationState prefers transcript_full.jsonl, takes min startedAt, and skips size on mixed shell commands', () => {
  clearStateCache();
  const tmp = mkdtempSync(join(tmpdir(), 'eg-sidecar-full-'));
  try {
    const convId = 'bbbbbbbb-cccc-dddd-eeee-ffffffffffff';
    const convDir = join(tmp, 'brain', convId);
    mkdirSync(join(convDir, '.system_generated', 'logs'), { recursive: true });
    mkdirSync(join(convDir, 'scratch', '.engram_sidebar'), { recursive: true });

    const now = Math.floor(Date.now() / 1000);
    // meta.startedAt is later than transcript firstTs (simulating mid-session plugin enable)
    writeFileSync(
      join(convDir, 'scratch', '.engram_sidebar', 'meta.json'),
      JSON.stringify({ conversationId: convId, repo: '/tmp/my-repo', startedAt: now - 5 }),
    );
    const compactPath = join(convDir, '.system_generated', 'logs', 'transcript.jsonl');
    const fullPath = join(convDir, '.system_generated', 'logs', 'transcript_full.jsonl');
    const tEarly = new Date((now - 600) * 1000).toISOString();
    const steps = [
      { type: 'PLANNER_RESPONSE', created_at: tEarly, tool_calls: [{ name: 'read_file', args: { Path: '/tmp/my-repo/a.ts' } }] },
      { type: 'GENERIC', created_at: tEarly, content: 'x'.repeat(9000) },
      { type: 'PLANNER_RESPONSE', created_at: tEarly, tool_calls: [{ name: 'run_command', args: { CommandLine: 'unzip -l a.zip && eg mem query "foo"' } }] },
      { type: 'GENERIC', created_at: tEarly, content: 'y'.repeat(3000) },
    ];
    writeFileSync(compactPath, `${JSON.stringify({ type: 'GENERIC', created_at: tEarly, content: 'short' })}\n`);
    writeFileSync(fullPath, `${steps.map((s) => JSON.stringify(s)).join('\n')}\n`);

    const state = readConversationState(convId, [tmp]);
    assert.equal(state.startedAt, now - 600);
    assert.equal(state.ledger[0].k, 'read');
    assert.equal(state.ledger[0].n, 9000);
    assert.equal(state.ledger[1].k, 'eg:mem_query');
    assert.equal(state.ledger[1].n, undefined);
  } finally {
    rmSync(tmp, { recursive: true, force: true });
  }
});

test('mergeLedgers keeps pre-hook transcript entries and backfills n', () => {
  const merged = mergeLedgers(
    [{ t: 200, k: 'discover', ms: 12 }],
    [
      { t: 100, k: 'read', n: 800 },
      { t: 201, k: 'discover', n: 4000 },
    ],
  );
  assert.deepEqual(merged, [
    { t: 100, k: 'read', n: 800 },
    { t: 200, k: 'discover', ms: 12, n: 4000 },
  ]);
});

test('eg_runner maps errors, handles missing workspace dir, and reads fallback repo from global usage log', async () => {
  assert.match(describeEgFailure({ code: 'ENOENT' }), /eg not found/);
  assert.match(describeEgFailure({ code: 5 }), /schema skew/);
  const missing = await runEgSession({ root: '/tmp/eg-nonexistent-worktree-12345', since: 0 });
  assert.equal(missing.doc, null);
  assert.match(missing.error, /no longer exists/);
  const tmp = mkdtempSync(join(tmpdir(), 'eg-glob-'));
  try {
    const p = join(tmp, 'usage.log');
    writeFileSync(p, `${JSON.stringify({ repo: '/tmp/repo-one' })}\n${JSON.stringify({ repo: '/tmp/repo-two' })}\n`);
    assert.equal(inferLatestRepoFromGlobalLog(p), '/tmp/repo-two');
  } finally {
    rmSync(tmp, { recursive: true, force: true });
  }
});

test('TailCache detects changes and resets offset on file truncation/rotation', () => {
  const tmp = mkdtempSync(join(tmpdir(), 'eg-tailcache-'));
  try {
    const logPath = join(tmp, 'usage.log');
    writeFileSync(logPath, 'line1\nline2\n');
    const tc = new TailCache();
    const p1 = tc.probeFiles([logPath]);
    assert.equal(p1.changed, true);
    assert.deepEqual(p1.rotated, []);

    const p2 = tc.probeFiles([logPath]);
    assert.equal(p2.changed, false);

    // Truncate file to trigger size < offset reset.
    writeFileSync(logPath, 'x\n');
    const p3 = tc.probeFiles([logPath]);
    assert.equal(p3.changed, true);
    assert.deepEqual(p3.rotated, [logPath]);
  } finally {
    rmSync(tmp, { recursive: true, force: true });
  }
});

test('readConversationState merges pending items and subagent ledger entries', () => {
  const tmp = mkdtempSync(join(tmpdir(), 'eg-sub-'));
  try {
    const appData = join(tmp, 'app');
    const parentId = '11111111-1111-4111-8111-111111111111';
    const childId = '22222222-2222-4222-8222-222222222222';
    const pDir = join(appData, 'brain', parentId);
    const cDir = join(appData, 'brain', childId);
    mkdirSync(join(pDir, 'scratch', '.engram_sidebar', 'pending'), { recursive: true });
    mkdirSync(join(pDir, '.system_generated', 'logs'), { recursive: true });
    mkdirSync(join(cDir, 'scratch', '.engram_sidebar'), { recursive: true });

    const nowSec = Math.floor(Date.now() / 1000);
    const nowMs = Date.now();
    writeFileSync(join(pDir, 'scratch', '.engram_sidebar', 'meta.json'), JSON.stringify({ repo: '/tmp/r', startedAt: nowSec - 10 }));
    writeFileSync(join(pDir, 'scratch', '.engram_sidebar', 'pending', 'tc-live.json'), JSON.stringify({ startedMs: nowMs - 200, k: 'eg:search' }));
    writeFileSync(
      join(pDir, '.system_generated', 'logs', 'transcript.jsonl'),
      `${JSON.stringify({ type: 'PLANNER_RESPONSE', created_at: new Date(nowMs - 5000).toISOString(), tool_calls: [{ name: 'invoke_subagent', args: {} }] })}\n` +
        `${JSON.stringify({ type: 'GENERIC', created_at: new Date(nowMs - 4000).toISOString(), content: JSON.stringify({ conversationId: childId }) })}\n`,
    );
    writeFileSync(
      join(cDir, 'scratch', '.engram_sidebar', 'ledger.jsonl'),
      `${JSON.stringify({ t: nowSec - 2, ts_ms: nowMs - 2000, k: 'eg:callers', repo: '/tmp/r', ms: 15 })}\n`,
    );

    clearStateCache();
    const stAll = readConversationState(parentId, [appData], { subagents: 'all' });
    assert.equal(stAll.subagentCount, 1);
    assert.equal(stAll.pending.length, 1);
    assert.equal(stAll.pending[0].k, 'eg:search');
    assert.equal(stAll.ledger.some((e) => e.k === 'eg:callers' && e.sub === true), true);

    const stParent = readConversationState(parentId, [appData], { subagents: 'parent' });
    assert.equal(stParent.ledger.some((e) => e.k === 'eg:callers'), false);
  } finally {
    rmSync(tmp, { recursive: true, force: true });
  }
});

test('scopeSessionDocToConversation matches by (ts_ms, repo, tool)', () => {
  const tmp = mkdtempSync(join(tmpdir(), 'eg-scope-ms-'));
  try {
    const usagePath = join(tmp, 'usage.log');
    const nowSec = Math.floor(Date.now() / 1000);
    const tsMs = nowSec * 1000 + 250;
    writeFileSync(
      usagePath,
      `${JSON.stringify({ ts: nowSec, ts_ms: tsMs, agent: 'antigravity', repo: '/tmp/other', tool: 'search', exit_code: 0, result_count: 5, latency_us: 1000 })}\n` +
        `${JSON.stringify({ ts: nowSec, ts_ms: tsMs, agent: 'antigravity', repo: '/tmp/target', tool: 'search', exit_code: 0, result_count: 2, latency_us: 2000 })}\n`,
    );
    const baseDoc = {
      scope: { agent: 'antigravity', repo: '/tmp/target' },
    };
    const scoped = scopeSessionDocToConversation(
      baseDoc,
      usagePath,
      [{ t: nowSec, ts_ms: tsMs + 100, repo: '/tmp/target', tool: 'search', ms: 100 }],
      nowSec - 60,
      nowSec + 60,
      readUsage,
      '',
    );
    assert.equal(scoped.calls, 1);
    assert.equal(scoped.tools[0].items, 2);
  } finally {
    rmSync(tmp, { recursive: true, force: true });
  }
});

test('readConversationState returns stamp-cached state on unchanged files and invalidates on ledger append', () => {
  clearStateCache();
  const tmp = mkdtempSync(join(tmpdir(), 'eg-state-cache-'));
  try {
    const convId = 'cccccccc-dddd-4eee-8fff-000000000001';
    const convDir = join(tmp, 'brain', convId);
    mkdirSync(join(convDir, 'scratch', '.engram_sidebar'), { recursive: true });
    mkdirSync(join(convDir, '.system_generated', 'logs'), { recursive: true });
    const nowSec = Math.floor(Date.now() / 1000);
    const ledgerPath = join(convDir, 'scratch', '.engram_sidebar', 'ledger.jsonl');
    writeFileSync(
      join(convDir, 'scratch', '.engram_sidebar', 'meta.json'),
      JSON.stringify({ repo: '/tmp/my-repo', startedAt: nowSec - 30 }),
    );
    writeFileSync(ledgerPath, `${JSON.stringify({ t: nowSec - 10, k: 'eg:search', ms: 12 })}\n`);
    writeFileSync(join(convDir, '.system_generated', 'logs', 'transcript.jsonl'), '');

    const first = readConversationState(convId, [tmp]);
    const second = readConversationState(convId, [tmp]);
    assert.equal(first.ledger.length, 1);
    assert.equal(second.ledger, first.ledger);

    writeFileSync(
      ledgerPath,
      `${JSON.stringify({ t: nowSec - 10, k: 'eg:search', ms: 12 })}\n` +
        `${JSON.stringify({ t: nowSec - 5, k: 'eg:context', ms: 8 })}\n`,
    );
    const third = readConversationState(convId, [tmp]);
    assert.equal(third.ledger.length, 2);
    assert.notEqual(third.ledger, first.ledger);
  } finally {
    rmSync(tmp, { recursive: true, force: true });
  }
});
