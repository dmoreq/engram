import {
  closeSync,
  existsSync,
  fstatSync,
  openSync,
  readdirSync,
  readFileSync,
  readSync,
  realpathSync,
  statSync,
} from 'node:fs';
import { homedir } from 'node:os';
import { basename, dirname, isAbsolute, join, resolve as resolvePath, sep } from 'node:path';
import { nearestUnusedIndex, readFirstTranscriptTs, readJson, readLedgerRows } from '../../hooks/node_io.mjs';
import { normalizeRepoRoot } from '../../shared/eg-runner.mjs';
import { classifyTool, isCodeLookup, isCodePath, isPureEgShell, isRepoDiscovery, LEDGER_KEEP_SECS, LEDGER_MAX } from '../../shared/ledger.mjs';

const DIAG_EG = new Set(['session', 'usage', 'stats', 'doctor', 'dashboard', 'other']);

const ID_RE = /^[0-9a-f-]{8,}$/i;
const V1_REALM_RE = /^[A-Za-z0-9_-]{1,64}$/;
const V1_ACTOR_RE = /^[A-Za-z0-9][A-Za-z0-9_.-]{0,63}(?:@[A-Za-z0-9][A-Za-z0-9_.-]{0,63})?$/;
const V1_LEAF_RE = /^[A-Za-z0-9][A-Za-z0-9_-]{0,127}$/;

const TRANSCRIPT_TAIL_BYTES = 16 * 1024 * 1024;
const META_TTL_MS = 2000;
const PENDING_LIVE_TTL_MS = 300_000;
const CONV_STATE_CACHE_MAX = 32;
const TRANSCRIPT_CACHE_MAX = 32;
const CONV_STATE_TTL_SEC = 60;

export function isValidConversationId(id) {
  if (typeof id !== 'string' || !id) return false;
  if (ID_RE.test(id)) return true;
  if (!id.startsWith('v1/') || id.includes('..')) return false;
  const parts = id.split('/');
  return (
    parts.length === 4 &&
    V1_REALM_RE.test(parts[1]) &&
    V1_ACTOR_RE.test(parts[2]) &&
    V1_LEAF_RE.test(parts[3])
  );
}

function safeReaddir(path) {
  try {
    return readdirSync(path);
  } catch {
    return [];
  }
}

function sidecarAppDataDir() {
  const raw = process.env.ANTIGRAVITY_SIDECAR_APP_DATA_DIR;
  if (!raw) return null;
  if (raw.trim() !== raw || /[\0,;]/.test(raw) || !isAbsolute(raw)) return '';
  const rest = /^[A-Za-z]:[\\/]/.test(raw) ? raw.slice(2) : raw;
  return rest.includes(':') ? '' : resolvePath(raw);
}

let appDataCache = { key: '', at: 0, dirs: [] };

export function findAppDataDirs() {
  const now = Date.now();
  const key = `${process.env.ANTIGRAVITY_SIDECAR_APP_DATA_DIR || ''}\0${process.env.ANTIGRAVITY_EXECUTABLE_DATA_DIR || ''}`;
  if (appDataCache.key === key && now - appDataCache.at < META_TTL_MS) return appDataCache.dirs;

  let dirs = [];
  const override = sidecarAppDataDir();
  if (override !== null) {
    dirs = override && existsSync(join(override, 'brain')) ? [override] : [];
  } else {
    const dataDir = process.env.ANTIGRAVITY_EXECUTABLE_DATA_DIR;
    if (dataDir) {
      for (let d = dataDir; d !== dirname(d); d = dirname(d)) {
        if (basename(d) !== 'sidecar_data') continue;
        const appData = dirname(d);
        if (existsSync(join(appData, 'brain'))) dirs = [appData];
        break;
      }
    } else {
      const root = join(homedir(), '.gemini');
      dirs = safeReaddir(root)
        .sort()
        .map((name) => join(root, name))
        .filter((c) => existsSync(join(c, 'brain')));
    }
  }
  if (dirs.length) appDataCache = { key, at: now, dirs };
  return dirs;
}

export function brainPath(appData, convId, ...rel) {
  if (!appData || !isValidConversationId(convId)) return null;
  const root = resolvePath(appData, 'brain');
  const sub = resolvePath(root, ...convId.split('/'));
  const prefix = root.endsWith(sep) ? root : root + sep;
  if (!sub.startsWith(prefix)) return null;
  const target = join(sub, ...rel);
  try {
    const realRoot = realpathSync(root);
    const realPrefix = realRoot.endsWith(sep) ? realRoot : realRoot + sep;
    const realTarget = realpathSync(target);
    if (!realTarget.startsWith(realPrefix)) return null;
    return realTarget;
  } catch {
    // Target may not exist yet; verify the nearest existing ancestor inside root.
    try {
      const realRoot = realpathSync(root);
      const realPrefix = realRoot.endsWith(sep) ? realRoot : realRoot + sep;
      let cur = target;
      while (cur !== dirname(cur)) {
        if (existsSync(cur)) {
          const realCur = realpathSync(cur);
          if (realCur !== realRoot && !realCur.startsWith(realPrefix)) return null;
          break;
        }
        cur = dirname(cur);
      }
      if (existsSync(sub) && !realpathSync(sub).startsWith(realPrefix)) return null;
    } catch {
      return null;
    }
    return target;
  }
}

export function resolveConversationDir(convId, appDataDirs = findAppDataDirs()) {
  if (!isValidConversationId(convId)) return null;
  for (const appData of appDataDirs) {
    const dir = brainPath(appData, convId);
    if (dir && existsSync(dir)) return { appData, convDir: dir };
  }
  return null;
}

const transcriptCache = new Map();
const convStateCache = new Map();

export function clearStateCache() {
  transcriptCache.clear();
  convStateCache.clear();
  appDataCache = { key: '', at: 0, dirs: [] };
}

function fileStampKey(path) {
  if (!path) return '';
  try {
    const st = statSync(path);
    return `${st.ino}:${st.size}:${st.mtimeMs}`;
  } catch {
    return '';
  }
}

function findRepoRootFromPath(filePath) {
  if (typeof filePath !== 'string' || !filePath.startsWith('/')) return '';
  const home = resolvePath(homedir());
  let cur = resolvePath(filePath);
  try {
    if (existsSync(cur) && statSync(cur).isFile()) cur = dirname(cur);
  } catch {
    cur = dirname(cur);
  }
  for (let i = 0; i < 12; i++) {
    if (cur === '/' || cur === home) break;
    if (existsSync(join(cur, '.git')) || existsSync(join(cur, '.engram'))) {
      const valid = normalizeRepoRoot(cur);
      if (valid) return valid;
    }
    const parent = dirname(cur);
    if (parent === cur) break;
    cur = parent;
  }
  return '';
}

function parseTranscriptStepList(lines, state) {
  for (const line of lines) {
    if (!line.trim()) continue;
    let step;
    try {
      step = JSON.parse(line);
    } catch {
      continue;
    }
    const ts = step?.created_at ? Math.floor(Date.parse(step.created_at) / 1000) : 0;
    if (ts > 0 && (!state.firstTs || ts < state.firstTs)) state.firstTs = ts;

    if (step?.type === 'PLANNER_RESPONSE' && Array.isArray(step.tool_calls)) {
      state.pendingQueue = [];
      for (const tc of step.tool_calls) {
        const args = tc?.args && typeof tc.args === 'object' ? tc.args : {};
        const cmd = typeof args.CommandLine === 'string' ? args.CommandLine : typeof args.command === 'string' ? args.command : undefined;
        const tcName = tc?.name || '';
        const k = classifyTool({
          tool: tcName,
          command: cmd,
          server: args.ServerName,
          toolName: args.ToolName,
        });
        if (tcName === 'invoke_subagent') {
          const cid = args.conversationId || args.ConversationId;
          if (typeof cid === 'string' && isValidConversationId(cid)) {
            state.subagentIds.add(cid);
          }
        }
        const pathArg = args.Path || args.path || args.TargetFile || args.AbsolutePath || args.DirectoryPath;
        if (!state.inferredRepo) {
          const found = findRepoRootFromPath(pathArg);
          if (found) state.inferredRepo = found;
        }
        const skipSize =
          (tcName === 'run_command' || tcName === 'Bash') &&
          k?.startsWith('eg:') &&
          typeof cmd === 'string' &&
          !isPureEgShell(cmd);
        const code =
          k === 'discover'
            ? isRepoDiscovery(cmd, state.inferredRepo)
            : k === 'edit'
              ? isCodePath(typeof pathArg === 'string' ? pathArg : undefined, state.inferredRepo)
              : undefined;
        state.pendingQueue.push({
          entry: k
            ? {
                t: ts || Math.floor(Date.now() / 1000),
                k,
                ...(code !== undefined ? { code } : {}),
                ...(k === 'discover' ? { sym: Boolean(code) && isCodeLookup(cmd) } : {}),
                ...(skipSize ? { _skipSize: true } : {}),
              }
            : null,
          isSubagentInvoke: tcName === 'invoke_subagent',
        });
      }
    } else if (step?.type === 'GENERIC' && state.pendingQueue.length > 0) {
      const slot = state.pendingQueue.shift();
      if (slot?.isSubagentInvoke && typeof step.content === 'string') {
        const m = step.content.match(/"conversationId"\s*:\s*"([^"]+)"/);
        if (m?.[1] && isValidConversationId(m[1])) {
          state.subagentIds.add(m[1]);
        }
      }
      const pending = slot?.entry;
      if (pending) {
        const skipSize = pending._skipSize === true;
        delete pending._skipSize;
        const len = !skipSize && typeof step.content === 'string' ? step.content.length : 0;
        if (len > 0) pending.n = len;
        state.entries.push(pending);
      }
    }
  }
  if (state.entries.length > LEDGER_MAX) {
    state.entries = state.entries.slice(-LEDGER_MAX);
  }
}

export function readTranscriptInfo(transcriptPath) {
  let fd = -1;
  try {
    fd = openSync(transcriptPath, 'r');
    const st = fstatSync(fd);
    const hit = transcriptCache.get(transcriptPath);
    if (hit && hit.ino === st.ino && hit.size === st.size && hit.mtime === st.mtimeMs) {
      // Promote hit to most-recently-used.
      transcriptCache.delete(transcriptPath);
      transcriptCache.set(transcriptPath, hit);
      return {
        entries: hit.entries,
        firstTs: hit.firstTs,
        inferredRepo: hit.inferredRepo,
        truncated: hit.truncated,
        subagentIds: [...hit.subagentIds],
      };
    }
    if (hit && hit.ino === st.ino && st.size >= hit.readOffset) {
      transcriptCache.delete(transcriptPath);
      transcriptCache.set(transcriptPath, hit);
      const delta = st.size - hit.readOffset;
      if (delta > 0) {
        const buf = Buffer.allocUnsafe(delta);
        const read = readSync(fd, buf, 0, delta, hit.readOffset);
        const combined = hit.remBuf.length > 0
          ? Buffer.concat([hit.remBuf, buf.subarray(0, read)])
          : buf.subarray(0, read);
        const lastNl = combined.lastIndexOf(0x0a);
        const complete = lastNl >= 0 ? combined.subarray(0, lastNl).toString('utf8') : '';
        hit.remBuf = lastNl >= 0 ? Buffer.from(combined.subarray(lastNl + 1)) : Buffer.from(combined);
        hit.readOffset += read;
        hit.size = st.size;
        hit.mtime = st.mtimeMs;
        if (complete) parseTranscriptStepList(complete.split('\n'), hit);
      }
      return {
        entries: hit.entries,
        firstTs: hit.firstTs,
        inferredRepo: hit.inferredRepo,
        truncated: hit.truncated,
        subagentIds: [...hit.subagentIds],
      };
    }

    // Cold start or rotated/truncated file: read up to tail cap.
    const len = Math.min(st.size, TRANSCRIPT_TAIL_BYTES);
    const pos = Math.max(0, st.size - len);
    const buf = Buffer.allocUnsafe(len);
    const read = readSync(fd, buf, 0, len, pos);
    let chunk = buf.subarray(0, read);
    if (pos > 0) {
      const firstNl = chunk.indexOf(0x0a);
      chunk = firstNl >= 0 ? chunk.subarray(firstNl + 1) : Buffer.alloc(0);
    }
    const lastNl = chunk.lastIndexOf(0x0a);
    const complete = lastNl >= 0 ? chunk.subarray(0, lastNl).toString('utf8') : '';
    const fresh = {
      ino: st.ino,
      size: st.size,
      mtime: st.mtimeMs,
      readOffset: pos + read,
      remBuf: lastNl >= 0 ? Buffer.from(chunk.subarray(lastNl + 1)) : Buffer.from(chunk),
      pendingQueue: [],
      entries: [],
      subagentIds: new Set(),
      firstTs: readFirstTranscriptTs(fd),
      inferredRepo: '',
      truncated: pos > 0,
    };
    if (complete) parseTranscriptStepList(complete.split('\n'), fresh);
    transcriptCache.delete(transcriptPath);
    if (transcriptCache.size >= TRANSCRIPT_CACHE_MAX) {
      const oldest = transcriptCache.keys().next().value;
      if (oldest !== undefined) transcriptCache.delete(oldest);
    }
    transcriptCache.set(transcriptPath, fresh);
    return {
      entries: fresh.entries,
      firstTs: fresh.firstTs,
      inferredRepo: fresh.inferredRepo,
      truncated: fresh.truncated,
      subagentIds: [...fresh.subagentIds],
    };
  } catch {
    return { entries: [], firstTs: 0, inferredRepo: '', truncated: false, subagentIds: [] };
  } finally {
    if (fd >= 0) {
      try { closeSync(fd); } catch {}
    }
  }
}

/**
 * Merge hook ledger (has exact `ms` and `h`) with transcript entries (has exact `n`).
 * Hook entries are authoritative for count/timing; transcript backfills `n` onto
 * matching hook entries and supplies entries if hooks were not active.
 */
export function mergeLedgers(hookEntries, transcriptEntries) {
  if (hookEntries.length === 0) return transcriptEntries;
  if (transcriptEntries.length === 0) return hookEntries;

  const used = new Set();
  const merged = hookEntries.map((he) => {
    const bestIdx = nearestUnusedIndex(transcriptEntries, used, he.t, (te) => te.t, (te) => te.k === he.k);
    if (bestIdx >= 0) {
      used.add(bestIdx);
      const te = transcriptEntries[bestIdx];
      return {
        ...he,
        ...(he.n === undefined && te.n !== undefined ? { n: te.n } : {}),
      };
    }
    return he;
  });

  // Also include transcript entries that occurred before hooks were enabled.
  const firstHookT = hookEntries[0]?.t ?? Infinity;
  const preHook = transcriptEntries.filter((te, i) => !used.has(i) && te.t < firstHookT - 5);
  return [...preHook, ...merged].slice(-LEDGER_MAX);
}

function readPendingEntries(appData, convId, nowMs) {
  const pendingDir = brainPath(appData, convId, 'scratch', '.engram_sidebar', 'pending');
  if (!pendingDir || !existsSync(pendingDir)) return [];
  let realPrefix = '';
  try {
    const realDir = realpathSync(pendingDir);
    realPrefix = realDir.endsWith(sep) ? realDir : realDir + sep;
  } catch {
    return [];
  }
  const out = [];
  for (const name of safeReaddir(pendingDir)) {
    if (!name.endsWith('.json')) continue;
    const candidate = join(pendingDir, name);
    let realCandidate = '';
    try {
      realCandidate = realpathSync(candidate);
    } catch {
      continue;
    }
    if (!realCandidate.startsWith(realPrefix)) continue;
    const data = readJson(realCandidate, null);
    if (!data || typeof data.startedMs !== 'number' || typeof data.k !== 'string') continue;
    if (nowMs - data.startedMs > PENDING_LIVE_TTL_MS) continue;
    out.push({ id: name.slice(0, -5), ...data });
  }
  return out.sort((a, b) => a.startedMs - b.startedMs);
}

export function readConversationState(convId, appDataDirs = findAppDataDirs(), opts = {}) {
  const nowMs = Date.now();
  const nowSec = Math.floor(nowMs / 1000);
  const cutoff = nowSec - LEDGER_KEEP_SECS;
  const includeSubagents = opts.subagents !== 'parent';
  const resolved = resolveConversationDir(convId, appDataDirs);
  if (!resolved) {
    return {
      found: false,
      convDir: '',
      repo: '',
      startedAt: 0,
      ledger: [],
      pending: [],
      subagentCount: 0,
      injectedDirectiveCards: 0,
      injectedRecallCards: 0,
      transcriptTruncated: false,
    };
  }
  const { appData, convDir } = resolved;
  const metaPath = brainPath(appData, convId, 'scratch', '.engram_sidebar', 'meta.json');
  const ledgerPath = brainPath(appData, convId, 'scratch', '.engram_sidebar', 'ledger.jsonl');
  const fullTranscriptPath = brainPath(appData, convId, '.system_generated', 'logs', 'transcript_full.jsonl');
  const compactTranscriptPath = brainPath(appData, convId, '.system_generated', 'logs', 'transcript.jsonl');
  const transcriptPath =
    fullTranscriptPath && existsSync(fullTranscriptPath) ? fullTranscriptPath : compactTranscriptPath;

  const transcript = transcriptPath
    ? readTranscriptInfo(transcriptPath)
    : { entries: [], firstTs: 0, inferredRepo: '', truncated: false, subagentIds: [] };
  const subIds = Array.isArray(transcript.subagentIds) ? transcript.subagentIds.filter((id) => id !== convId) : [];

  const pending = readPendingEntries(appData, convId, nowMs);
  const subLedgerPaths = [];
  if (includeSubagents && subIds.length > 0) {
    for (const subId of subIds) {
      const subLedgerPath = brainPath(appData, subId, 'scratch', '.engram_sidebar', 'ledger.jsonl');
      if (subLedgerPath && existsSync(subLedgerPath)) {
        subLedgerPaths.push(subLedgerPath);
      }
      for (const p of readPendingEntries(appData, subId, nowMs)) {
        pending.push({ ...p, sub: true });
      }
    }
  }

  const cacheKey = `${convDir}\0${includeSubagents ? 'all' : 'parent'}`;
  const stamp = [
    fileStampKey(metaPath),
    fileStampKey(ledgerPath),
    fileStampKey(transcriptPath),
    ...subLedgerPaths.map((p) => fileStampKey(p)),
  ].join('|');
  const cached = convStateCache.get(cacheKey);
  if (cached && cached.stamp === stamp && nowSec - cached.builtAtSec < CONV_STATE_TTL_SEC) {
    return { ...cached.state, pending };
  }

  const meta = metaPath ? readJson(metaPath, null) : null;
  const hookEntries = ledgerPath ? readLedgerRows(ledgerPath, cutoff) : [];
  let ledger = mergeLedgers(hookEntries, transcript.entries.filter((e) => e.t > cutoff));

  if (subLedgerPaths.length > 0) {
    const childEntries = [];
    for (const subLedgerPath of subLedgerPaths) {
      for (const row of readLedgerRows(subLedgerPath, cutoff)) {
        childEntries.push({ ...row, sub: true });
      }
    }
    if (childEntries.length > 0) {
      ledger = [...ledger, ...childEntries]
        .sort((a, b) => (a.ts_ms ?? a.t * 1000) - (b.ts_ms ?? b.t * 1000))
        .slice(-LEDGER_MAX);
    }
  }

  const repo = normalizeRepoRoot(meta?.repo) || normalizeRepoRoot(transcript.inferredRepo) || '';
  const tsCandidates = [meta?.startedAt, transcript.firstTs].filter((v) => typeof v === 'number' && v > 0);
  const startedAt = tsCandidates.length > 0 ? Math.min(...tsCandidates) : nowSec;
  const injectedDirectiveCards =
    meta?.injectedDirectiveCards && typeof meta.injectedDirectiveCards === 'object'
      ? Object.keys(meta.injectedDirectiveCards).length
      : Array.isArray(meta?.injectedDirectiveKeys)
        ? meta.injectedDirectiveKeys.length
        : 0;
  const injectedRecallCards =
    meta?.injectedRecallCards && typeof meta.injectedRecallCards === 'object'
      ? Object.keys(meta.injectedRecallCards).length
      : 0;

  const baseState = {
    found: true,
    convDir,
    repo,
    startedAt,
    ledger,
    subagentCount: subIds.length,
    injectedDirectiveCards,
    injectedRecallCards,
    transcriptTruncated: Boolean(transcript.truncated),
  };
  if (convStateCache.size >= CONV_STATE_CACHE_MAX) {
    const oldest = convStateCache.keys().next().value;
    if (oldest !== undefined) convStateCache.delete(oldest);
  }
  convStateCache.set(cacheKey, { stamp, builtAtSec: nowSec, state: baseState });

  return { ...baseState, pending };
}

export function convEgCallsFromLedger(ledger, since) {
  return ledger
    .filter((e) => e.t >= since && e.k.startsWith('eg:') && !DIAG_EG.has(e.k.slice(3)))
    .map((e) => ({
      t: e.t,
      ...(typeof e.ts_ms === 'number' ? { ts_ms: e.ts_ms } : {}),
      ...(typeof e.repo === 'string' && e.repo ? { repo: e.repo } : {}),
      tool: e.k.slice(3),
      ...(typeof e.ms === 'number' ? { ms: e.ms } : {}),
      ...(e.sub ? { sub: true } : {}),
    }));
}
