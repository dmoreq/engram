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
import { classifyTool, isCodeLookup, isCodePath, isPureEgShell, isRepoDiscovery, LEDGER_KEEP_SECS, LEDGER_MAX } from '../../shared/ledger.ts';

const DIAG_EG = new Set(['session', 'usage', 'stats', 'doctor', 'dashboard', 'other']);

const ID_RE = /^[0-9a-f-]{8,}$/i;
const V1_REALM_RE = /^[A-Za-z0-9_-]{1,64}$/;
const V1_ACTOR_RE = /^[A-Za-z0-9][A-Za-z0-9_.-]{0,63}(?:@[A-Za-z0-9][A-Za-z0-9_.-]{0,63})?$/;
const V1_LEAF_RE = /^[A-Za-z0-9][A-Za-z0-9_-]{0,127}$/;

const TRANSCRIPT_TAIL_BYTES = 16 * 1024 * 1024;
const META_TTL_MS = 2000;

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
    // Target may not exist yet; verify sub itself if it exists.
    try {
      const realRoot = realpathSync(root);
      const realPrefix = realRoot.endsWith(sep) ? realRoot : realRoot + sep;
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

function readJsonSafe(path) {
  try {
    return JSON.parse(readFileSync(path, 'utf8'));
  } catch {
    return null;
  }
}

function readHookLedger(path, cutoffSec) {
  try {
    const raw = readFileSync(path, 'utf8');
    const out = [];
    for (const line of raw.split('\n')) {
      if (!line.trim()) continue;
      try {
        const row = JSON.parse(line);
        if (row && typeof row.t === 'number' && typeof row.k === 'string' && row.t > cutoffSec) {
          out.push(row);
        }
      } catch {
        // Ignore torn trailing line.
      }
    }
    return out.slice(-LEDGER_MAX);
  } catch {
    return [];
  }
}

const transcriptCache = new Map();

export function clearStateCache() {
  transcriptCache.clear();
  appDataCache = { key: '', at: 0, dirs: [] };
}

function findRepoRootFromPath(filePath) {
  if (typeof filePath !== 'string' || !filePath.startsWith('/')) return '';
  let cur = filePath;
  try {
    if (existsSync(cur) && statSync(cur).isFile()) cur = dirname(cur);
  } catch {
    cur = dirname(cur);
  }
  for (let i = 0; i < 12; i++) {
    if (existsSync(join(cur, '.git')) || existsSync(join(cur, '.engram'))) {
      return cur;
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
        const k = classifyTool({
          tool: tc?.name || '',
          command: cmd,
          server: args.ServerName,
          toolName: args.ToolName,
        });
        const pathArg = args.Path || args.path || args.TargetFile || args.AbsolutePath || args.DirectoryPath;
        if (!state.inferredRepo) {
          const found = findRepoRootFromPath(pathArg);
          if (found) state.inferredRepo = found;
        }
        const skipSize =
          (tc?.name === 'run_command' || tc?.name === 'Bash') &&
          k?.startsWith('eg:') &&
          typeof cmd === 'string' &&
          !isPureEgShell(cmd);
        const code =
          k === 'discover'
            ? isRepoDiscovery(cmd, state.inferredRepo)
            : k === 'edit'
              ? isCodePath(typeof pathArg === 'string' ? pathArg : undefined)
              : undefined;
        state.pendingQueue.push(
          k
            ? {
                t: ts || Math.floor(Date.now() / 1000),
                k,
                ...(code !== undefined ? { code } : {}),
                ...(k === 'discover' ? { sym: Boolean(code) && isCodeLookup(cmd) } : {}),
                ...(skipSize ? { _skipSize: true } : {}),
              }
            : null,
        );
      }
    } else if (step?.type === 'GENERIC' && state.pendingQueue.length > 0) {
      const pending = state.pendingQueue.shift();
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

function readFirstTranscriptTs(fd) {
  try {
    const buf = Buffer.allocUnsafe(512);
    const read = readSync(fd, buf, 0, buf.length, 0);
    const firstLine = buf.subarray(0, read).toString('utf8').split('\n')[0];
    if (!firstLine) return 0;
    const step = JSON.parse(firstLine);
    const ts = step?.created_at ? Math.floor(Date.parse(step.created_at) / 1000) : 0;
    return Number.isFinite(ts) && ts > 0 ? ts : 0;
  } catch {
    return 0;
  }
}

export function readTranscriptInfo(transcriptPath) {
  let fd = -1;
  try {
    fd = openSync(transcriptPath, 'r');
    const st = fstatSync(fd);
    const hit = transcriptCache.get(transcriptPath);
    if (hit && hit.ino === st.ino && hit.size === st.size && hit.mtime === st.mtimeMs) {
      return { entries: hit.entries, firstTs: hit.firstTs, inferredRepo: hit.inferredRepo, truncated: hit.truncated };
    }
    if (hit && hit.ino === st.ino && st.size >= hit.readOffset) {
      const delta = st.size - hit.readOffset;
      if (delta > 0) {
        const buf = Buffer.allocUnsafe(delta);
        const read = readSync(fd, buf, 0, delta, hit.readOffset);
        const text = hit.rem + buf.subarray(0, read).toString('utf8');
        const lastNl = text.lastIndexOf('\n');
        const complete = lastNl >= 0 ? text.slice(0, lastNl) : '';
        hit.rem = lastNl >= 0 ? text.slice(lastNl + 1) : text;
        hit.readOffset += read;
        hit.size = st.size;
        hit.mtime = st.mtimeMs;
        if (complete) parseTranscriptStepList(complete.split('\n'), hit);
      }
      return { entries: hit.entries, firstTs: hit.firstTs, inferredRepo: hit.inferredRepo, truncated: hit.truncated };
    }

    // Cold start or rotated/truncated file: read up to tail cap.
    const len = Math.min(st.size, TRANSCRIPT_TAIL_BYTES);
    const pos = Math.max(0, st.size - len);
    const buf = Buffer.allocUnsafe(len);
    const read = readSync(fd, buf, 0, len, pos);
    let text = buf.subarray(0, read).toString('utf8');
    if (pos > 0) {
      const firstNl = text.indexOf('\n');
      text = firstNl >= 0 ? text.slice(firstNl + 1) : '';
    }
    const lastNl = text.lastIndexOf('\n');
    const complete = lastNl >= 0 ? text.slice(0, lastNl) : '';
    const fresh = {
      ino: st.ino,
      size: st.size,
      mtime: st.mtimeMs,
      readOffset: pos + read,
      rem: lastNl >= 0 ? text.slice(lastNl + 1) : text,
      pendingQueue: [],
      entries: [],
      firstTs: readFirstTranscriptTs(fd),
      inferredRepo: '',
      truncated: pos > 0,
    };
    if (complete) parseTranscriptStepList(complete.split('\n'), fresh);
    transcriptCache.set(transcriptPath, fresh);
    return {
      entries: fresh.entries,
      firstTs: fresh.firstTs,
      inferredRepo: fresh.inferredRepo,
      truncated: fresh.truncated,
    };
  } catch {
    return { entries: [], firstTs: 0, inferredRepo: '', truncated: false };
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
    let bestIdx = -1;
    let bestDiff = 20;
    for (let i = 0; i < transcriptEntries.length; i++) {
      if (used.has(i)) continue;
      const te = transcriptEntries[i];
      if (te.k !== he.k) continue;
      const diff = Math.abs(te.t - he.t);
      if (diff <= bestDiff) {
        bestDiff = diff;
        bestIdx = i;
        if (diff <= 1) break;
      }
    }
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

export function readConversationState(convId, appDataDirs = findAppDataDirs()) {
  const nowSec = Math.floor(Date.now() / 1000);
  const cutoff = nowSec - LEDGER_KEEP_SECS;
  const resolved = resolveConversationDir(convId, appDataDirs);
  if (!resolved) {
    return {
      found: false,
      repo: '',
      startedAt: 0,
      ledger: [],
      transcriptTruncated: false,
    };
  }
  const { appData } = resolved;
  const metaPath = brainPath(appData, convId, 'scratch', '.engram_sidebar', 'meta.json');
  const ledgerPath = brainPath(appData, convId, 'scratch', '.engram_sidebar', 'ledger.jsonl');
  const fullTranscriptPath = brainPath(appData, convId, '.system_generated', 'logs', 'transcript_full.jsonl');
  const compactTranscriptPath = brainPath(appData, convId, '.system_generated', 'logs', 'transcript.jsonl');
  const transcriptPath =
    fullTranscriptPath && existsSync(fullTranscriptPath) ? fullTranscriptPath : compactTranscriptPath;

  const meta = metaPath ? readJsonSafe(metaPath) : null;
  const hookEntries = ledgerPath ? readHookLedger(ledgerPath, cutoff) : [];
  const transcript = transcriptPath
    ? readTranscriptInfo(transcriptPath)
    : { entries: [], firstTs: 0, inferredRepo: '', truncated: false };
  const ledger = mergeLedgers(hookEntries, transcript.entries.filter((e) => e.t > cutoff));

  const repo = (typeof meta?.repo === 'string' && meta.repo) || transcript.inferredRepo || '';
  const tsCandidates = [meta?.startedAt, transcript.firstTs].filter((v) => typeof v === 'number' && v > 0);
  const startedAt = tsCandidates.length > 0 ? Math.min(...tsCandidates) : nowSec;

  return {
    found: true,
    repo,
    startedAt,
    ledger,
    transcriptTruncated: Boolean(transcript.truncated),
  };
}

export function convEgCallsFromLedger(ledger, since) {
  return ledger
    .filter((e) => e.t >= since && e.k.startsWith('eg:') && !DIAG_EG.has(e.k.slice(3)))
    .map((e) => ({ t: e.t, tool: e.k.slice(3) }));
}
