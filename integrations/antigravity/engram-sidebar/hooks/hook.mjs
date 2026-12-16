import { spawnSync } from 'node:child_process';
import { createHash } from 'node:crypto';
import {
  appendFileSync,
  closeSync,
  existsSync,
  mkdirSync,
  openSync,
  readdirSync,
  readFileSync,
  readSync,
  renameSync,
  rmdirSync,
  statSync,
  unlinkSync,
  writeFileSync,
} from 'node:fs';
import { homedir } from 'node:os';
import { join, resolve } from 'node:path';
import { pathToFileURL } from 'node:url';
import { classifyTool, isCodeLookup, isCodePath, isRepoDiscovery, LEDGER_KEEP_SECS, LEDGER_MAX } from '../shared/ledger.ts';
import {
  DIRECTIVE_CAPTURE_HINT,
  WRITE_HINT,
  detectPromptDomains,
  extractPromptKeywords,
  hasPreferenceCue,
  hintAfter,
  writeHintAfter,
} from '../shared/steer.ts';

const HINT_TEXT =
  'engram: call `search` (pass `terms`, not `query`, and `root` in worktrees), `callers`, or `context` on the `engram` MCP server for path:line and caller counts in one call. Fall back to shell or grep only when engram has no answer.';
const EDIT_HINT_TEXT =
  'engram: before or after editing source code, check `impact` and `reuse` on the `engram` MCP server (pass `root` in worktrees) to catch affected callers and duplicate helpers.';
const EDIT_LOOKBACK_TOOLS = new Set(['eg:search', 'eg:context', 'eg:callers', 'eg:impact', 'eg:reuse']);
const QUIET_SECS = 120;
const EDIT_QUIET_SECS = 180;

function extractSearchTerm(command) {
  if (typeof command !== 'string' || !command) return '';
  const m = command.match(/(?:^|\s)(?:rg|grep)\b(?:\s+-[A-Za-z0-9-]+)*\s+["']?([A-Za-z_][A-Za-z0-9_-]{2,47})["']?/);
  return m?.[1] || '';
}

function discoveryHintText(command, repo) {
  const term = extractSearchTerm(command);
  if (!term) return HINT_TEXT;
  const rootPart = repo ? `, root="${repo}"` : '';
  return `engram: use engram MCP \`search\` (terms="${term}"${rootPart}), \`callers\`, or \`context\` for path:line + caller counts in one call before rg.`;
}

function safeId(raw) {
  const s = String(raw || 'call').replace(/[^A-Za-z0-9_.-]/g, '_');
  return s.slice(0, 96) || 'call';
}

function stateDirFor(payload) {
  const art = typeof payload?.artifactDirectoryPath === 'string' ? payload.artifactDirectoryPath.trim() : '';
  if (!art) return null;
  return resolve(art, 'scratch', '.engram_sidebar');
}

const PENDING_STALE_MS = 3_600_000;

function ensureDirs(dir) {
  mkdirSync(join(dir, 'pending'), { recursive: true });
}

function pruneStalePending(dir, nowMs) {
  const pendingDir = join(dir, 'pending');
  try {
    for (const name of readdirSync(pendingDir)) {
      const p = join(pendingDir, name);
      try {
        if (nowMs - statSync(p).mtimeMs > PENDING_STALE_MS) unlinkSync(p);
      } catch {}
    }
  } catch {}
}

function readJson(path, fallback) {
  try {
    return JSON.parse(readFileSync(path, 'utf8'));
  } catch {
    return fallback;
  }
}

function writeJsonAtomic(path, data) {
  const tmp = `${path}.tmp.${process.pid}`;
  writeFileSync(tmp, JSON.stringify(data));
  renameSync(tmp, path);
}

function readLedger(ledgerPath, now) {
  try {
    const raw = readFileSync(ledgerPath, 'utf8');
    const cutoff = now - LEDGER_KEEP_SECS;
    const rows = [];
    for (const line of raw.split('\n')) {
      if (!line.trim()) continue;
      try {
        const entry = JSON.parse(line);
        if (entry && typeof entry.t === 'number' && typeof entry.k === 'string' && entry.t > cutoff) {
          rows.push(entry);
        }
      } catch {
        // Ignore torn trailing line.
      }
    }
    return rows.slice(-LEDGER_MAX);
  } catch {
    return [];
  }
}

const COMPACT_LOCK_STALE_MS = 10_000;

function acquireCompactLock(lockDir) {
  try {
    mkdirSync(lockDir);
    return true;
  } catch (err) {
    if (err?.code !== 'EEXIST') return false;
    try {
      if (Date.now() - statSync(lockDir).mtimeMs > COMPACT_LOCK_STALE_MS) {
        rmdirSync(lockDir);
        mkdirSync(lockDir);
        return true;
      }
    } catch {
      // Another process reclaimed or holds the lock.
    }
    return false;
  }
}

export function appendLedger(ledgerPath, entry, now) {
  const line = `${JSON.stringify(entry)}\n`;
  appendFileSync(ledgerPath, line);
  // Periodically compact if the file has grown well past LEDGER_MAX.
  try {
    const raw = readFileSync(ledgerPath, 'utf8');
    const lines = raw.split('\n').filter(Boolean);
    if (lines.length <= LEDGER_MAX + 250) return;

    const lockDir = `${ledgerPath}.compact.lock`;
    if (!acquireCompactLock(lockDir)) return;
    try {
      const latestLines = readFileSync(ledgerPath, 'utf8').split('\n').filter(Boolean);
      if (latestLines.length <= LEDGER_MAX + 250) return;
      const kept = readLedger(ledgerPath, now).map((r) => JSON.stringify(r)).join('\n');
      const tmp = `${ledgerPath}.tmp.${process.pid}`;
      writeFileSync(tmp, kept ? `${kept}\n` : '');
      renameSync(tmp, ledgerPath);
    } finally {
      try { rmdirSync(lockDir); } catch {}
    }
  } catch {
    // Best effort.
  }
}

function firstWorkspace(payload) {
  if (Array.isArray(payload?.workspacePaths) && typeof payload.workspacePaths[0] === 'string' && payload.workspacePaths[0]) {
    return payload.workspacePaths[0];
  }
  if (typeof payload?.cwd === 'string' && payload.cwd) return payload.cwd;
  return '';
}

function classifyAntigravityTool(toolCall) {
  if (!toolCall || typeof toolCall.name !== 'string') return { kind: null, command: undefined, targetPath: undefined };
  const args = toolCall.args && typeof toolCall.args === 'object' ? toolCall.args : {};
  const command = typeof args.CommandLine === 'string' ? args.CommandLine : typeof args.command === 'string' ? args.command : undefined;
  const targetPath =
    typeof args.Path === 'string'
      ? args.Path
      : typeof args.TargetFile === 'string'
        ? args.TargetFile
        : typeof args.path === 'string'
          ? args.path
          : undefined;
  const kind = classifyTool({
    tool: toolCall.name,
    command,
    server: args.ServerName,
    toolName: args.ToolName,
  });
  return { kind, command, targetPath };
}

function firstTranscriptTs(transcriptPath) {
  if (typeof transcriptPath !== 'string' || !transcriptPath) return 0;
  let fd = -1;
  try {
    fd = openSync(transcriptPath, 'r');
    const buf = Buffer.allocUnsafe(512);
    const read = readSync(fd, buf, 0, buf.length, 0);
    const firstLine = buf.subarray(0, read).toString('utf8').split('\n')[0];
    if (!firstLine) return 0;
    const step = JSON.parse(firstLine);
    const ts = step?.created_at ? Math.floor(Date.parse(step.created_at) / 1000) : 0;
    return Number.isFinite(ts) && ts > 0 ? ts : 0;
  } catch {
    return 0;
  } finally {
    if (fd >= 0) {
      try { closeSync(fd); } catch {}
    }
  }
}

function resolveStartedAt(prevStartedAt, transcriptPath, now) {
  const candidates = [prevStartedAt, firstTranscriptTs(transcriptPath), now].filter(
    (v) => typeof v === 'number' && v > 0,
  );
  return candidates.length > 0 ? Math.min(...candidates) : now;
}

const DIRECTIVE_LINE_RE = /^key=(\S+)\s+\[directive\]\s+\(([^)]+)\)\s+(.+)$/;
const DIRECTIVE_INJECT_MAX_BYTES = 768;

function globalEnDir() {
  return process.env.ENGRAM_GLOBAL_DIR || join(homedir(), '.engram');
}

function fileMtimeMs(path) {
  if (!path) return 0;
  try {
    return statSync(path).mtimeMs;
  } catch {
    return 0;
  }
}

function dbStampMs(dbPath) {
  if (!dbPath) return 0;
  return Math.max(fileMtimeMs(dbPath), fileMtimeMs(`${dbPath}-wal`));
}

function parseDirectiveLines(stdout) {
  const items = [];
  for (const line of String(stdout || '').split('\n')) {
    const m = DIRECTIVE_LINE_RE.exec(line.trim());
    if (!m) continue;
    const [, key, scope, rest] = m;
    items.push({
      key,
      always: scope === 'always',
      domains: scope === 'always' ? [] : scope.split(',').map((s) => s.trim()).filter(Boolean),
      card: `[${key}] (${scope}) ${rest}`,
    });
  }
  return items;
}

function queryDirectives(repo, globalDir) {
  const candidates = process.env.ENGRAM_BIN
    ? [process.env.ENGRAM_BIN]
    : ['eg', join(homedir(), '.cargo/bin/eg'), join(homedir(), '.local/bin/eg')];
  const env = { ...process.env, ENGRAM_GLOBAL_DIR: globalDir };
  const args = ['--root', repo || process.cwd(), '--no-journal', 'mem', 'query', '--kind', 'directive', '--compact', '--limit', '20', '--max-bytes', '1536'];
  for (const bin of candidates) {
    const res = spawnSync(bin, args, { timeout: 2500, encoding: 'utf8', env });
    if (res.error?.code === 'ENOENT') continue;
    if (res.status !== 0) return [];
    return parseDirectiveLines(res.stdout);
  }
  return [];
}

function queryPromptRecall(repo, globalDir, keywords) {
  const candidates = process.env.ENGRAM_BIN
    ? [process.env.ENGRAM_BIN]
    : ['eg', join(homedir(), '.cargo/bin/eg'), join(homedir(), '.local/bin/eg')];
  const env = { ...process.env, ENGRAM_GLOBAL_DIR: globalDir };
  const args = ['--root', repo || process.cwd(), '--no-journal', 'mem', 'query', '--compact', '--limit', '2', '--max-bytes', '384', '--', keywords];
  for (const bin of candidates) {
    const res = spawnSync(bin, args, { timeout: 1500, encoding: 'utf8', env });
    if (res.error?.code === 'ENOENT') continue;
    if (res.status !== 0) return [];
    const items = [];
    for (const raw of String(res.stdout || '').split('\n')) {
      if (raw.startsWith('  ')) continue;
      const line = raw.trim();
      if (!line.startsWith('key=') || line.includes(' [directive] ')) continue;
      const key = line.slice(4).split(/\s+/, 1)[0];
      if (key) items.push({ key, card: line });
    }
    return items;
  }
  return [];
}

function loadDirectiveCache(prevCache, repo) {
  const globalDir = globalEnDir();
  const localMtimeMs = repo ? dbStampMs(join(repo, '.engram', 'memory.db')) : 0;
  const globalMtimeMs = dbStampMs(join(globalDir, 'memory.db'));
  if (localMtimeMs === 0 && globalMtimeMs === 0) {
    const unchanged = prevCache?.localMtimeMs === 0 && prevCache?.globalMtimeMs === 0;
    return { cache: { localMtimeMs: 0, globalMtimeMs: 0, items: [] }, changed: !unchanged };
  }
  if (prevCache && prevCache.localMtimeMs === localMtimeMs && prevCache.globalMtimeMs === globalMtimeMs) {
    return { cache: prevCache, changed: false };
  }
  return {
    cache: { localMtimeMs, globalMtimeMs, items: queryDirectives(repo, globalDir) },
    changed: true,
  };
}

export function handleHook(payload, nowMs = Date.now()) {
  const dir = stateDirFor(payload);
  if (!dir) return {};
  ensureDirs(dir);
  const now = Math.floor(nowMs / 1000);
  const metaPath = join(dir, 'meta.json');
  const ledgerPath = join(dir, 'ledger.jsonl');
  const event = payload?.hookEventName;

  if (event === 'SessionStart') {
    pruneStalePending(dir, nowMs);
    const prev = readJson(metaPath, {});
    const repo = firstWorkspace(payload) || prev.repo || '';
    const next = {
      ...prev,
      conversationId: payload.conversationId || prev.conversationId || '',
      repo,
      startedAt: resolveStartedAt(prev.startedAt, payload.transcriptPath, now),
      lastHint: typeof prev.lastHint === 'number' ? prev.lastHint : 0,
      pendingHint: prev.pendingHint ?? '',
    };
    writeJsonAtomic(metaPath, next);
    return {};
  }

  if (event === 'PreToolUse') {
    const { kind, command, targetPath } = classifyAntigravityTool(payload.toolCall);
    const prev = readJson(metaPath, {});
    const resolvedStart = resolveStartedAt(prev.startedAt, payload.transcriptPath, now);
    const repo = prev.repo || firstWorkspace(payload);
    if (!prev.repo || resolvedStart !== prev.startedAt) {
      if (repo || resolvedStart !== prev.startedAt) {
        writeJsonAtomic(metaPath, {
          ...prev,
          conversationId: payload.conversationId || prev.conversationId || '',
          repo,
          startedAt: resolvedStart,
          lastHint: typeof prev.lastHint === 'number' ? prev.lastHint : 0,
          pendingHint: prev.pendingHint ?? '',
        });
      }
    }
    if (!kind) return {};
    const id = safeId(payload.toolCall?.id || `${payload.stepIdx ?? '0'}-${payload.toolCall?.name}`);
    const pendingPath = join(dir, 'pending', `${id}.json`);
    const code =
      kind === 'discover'
        ? isRepoDiscovery(command, repo)
        : kind === 'edit'
          ? isCodePath(targetPath)
          : undefined;
    const pending = {
      startedMs: nowMs,
      k: kind,
      ...(code !== undefined ? { code } : {}),
      ...(kind === 'discover' ? { sym: Boolean(code) && isCodeLookup(command) } : {}),
    };
    writeJsonAtomic(pendingPath, pending);
    return {};
  }

  if (event === 'PostToolUse') {
    const { kind, command, targetPath } = classifyAntigravityTool(payload.toolCall);
    const id = safeId(payload.toolCall?.id || `${payload.stepIdx ?? '0'}-${payload.toolCall?.name}`);
    const pendingPath = join(dir, 'pending', `${id}.json`);
    const pending = readJson(pendingPath, null);
    if (existsSync(pendingPath)) {
      try { unlinkSync(pendingPath); } catch {}
    }
    const finalKind = pending?.k || kind;
    if (!finalKind) return {};
    const meta = readJson(metaPath, { lastHint: 0, pendingHint: '' });
    const repo = meta.repo || firstWorkspace(payload);
    const code =
      pending?.code !== undefined
        ? pending.code
        : finalKind === 'discover'
          ? isRepoDiscovery(command, repo)
          : finalKind === 'edit'
            ? isCodePath(targetPath)
            : undefined;
    const ms = typeof pending?.startedMs === 'number' ? Math.max(0, nowMs - pending.startedMs) : undefined;
    const entry = {
      t: now,
      k: finalKind,
      ...(ms !== undefined ? { ms } : {}),
      ...(code !== undefined ? { code } : {}),
      ...(pending?.sym !== undefined
        ? { sym: pending.sym }
        : finalKind === 'discover'
          ? { sym: Boolean(code) && isCodeLookup(command) }
          : {}),
    };
    if (!payload.error) {
      let nextHint = '';
      let nextLastWriteHint = meta.lastWriteHint || 0;
      const recent = readLedger(ledgerPath, now);
      if (finalKind === 'discover' && code !== false) {
        if (hintAfter(recent, meta.lastHint || 0, now, command)) {
          nextHint = discoveryHintText(command, repo);
        }
      } else if (finalKind === 'edit' && code !== false) {
        const lastReuseIdx = recent.findLastIndex((x) => x.k === 'eg:reuse');
        const editsSinceReuse =
          recent.slice(lastReuseIdx + 1).filter((x) => x.k === 'edit' && x.code !== false).length + 1;
        const sinceLastHint = now - (meta.lastHint || 0);
        const hasLookup = recent.slice(-10).some((x) => EDIT_LOOKBACK_TOOLS.has(x.k));

        if (editsSinceReuse >= 3 && sinceLastHint >= EDIT_QUIET_SECS) {
          nextHint = `engram: ${editsSinceReuse} source edits since last reuse check — run \`impact\` and \`reuse\` on the \`engram\` MCP server${repo ? ` (root="${repo}")` : ''} to verify affected callers and avoid duplicate helpers.`;
        } else if (sinceLastHint >= QUIET_SECS && !hasLookup) {
          nextHint = EDIT_HINT_TEXT;
        }
      } else if (finalKind === 'eg:reuse') {
        if (writeHintAfter([...recent, entry], nextLastWriteHint)) {
          nextHint = WRITE_HINT;
          nextLastWriteHint = now;
        }
      }
      if (nextHint) {
        entry.h = true;
        writeJsonAtomic(metaPath, {
          ...meta,
          conversationId: payload.conversationId || meta.conversationId || '',
          repo,
          startedAt: resolveStartedAt(meta.startedAt, payload.transcriptPath, now),
          lastHint: now,
          lastWriteHint: nextLastWriteHint,
          pendingHint: nextHint,
        });
      }
    }
    appendLedger(ledgerPath, entry, now);
    return {};
  }

  if (event === 'PreInvocation') {
    const meta = readJson(metaPath, {});
    const repo = meta.repo || firstWorkspace(payload);
    const userPrompt =
      [payload?.lastUserInput, payload?.userPrompt, payload?.prompt].find((s) => typeof s === 'string' && s.trim()) || '';
    const parts = [];
    let metaChanged = false;
    const nextMeta = { ...meta };

    const pendingMsg =
      typeof meta.pendingHint === 'string' && meta.pendingHint
        ? meta.pendingHint
        : meta.pendingHint === true
          ? HINT_TEXT
          : '';
    if (pendingMsg) {
      parts.push(pendingMsg);
      nextMeta.pendingHint = '';
      metaChanged = true;
    }

    if ((payload?.invocationNum ?? 0) === 0) {
      const { cache, changed } = loadDirectiveCache(meta.directiveCache, repo);
      if (changed) {
        nextMeta.directiveCache = cache;
        metaChanged = true;
      }
      const promptDomains = userPrompt ? detectPromptDomains(userPrompt) : [];
      const injectedCards =
        meta.injectedDirectiveCards && typeof meta.injectedDirectiveCards === 'object'
          ? { ...meta.injectedDirectiveCards }
          : Object.fromEntries(
              (Array.isArray(meta.injectedDirectiveKeys) ? meta.injectedDirectiveKeys : []).map((k) => [k, true]),
            );
      const lines = [];
      let usedBytes = Buffer.byteLength('Active user directives:', 'utf8');
      for (const item of cache.items) {
        if (injectedCards[item.key] === item.card || injectedCards[item.key] === true) continue;
        if (!item.always && !item.domains.some((d) => promptDomains.includes(d))) continue;
        const lineBytes = 1 + Buffer.byteLength(item.card, 'utf8');
        if (usedBytes + lineBytes > DIRECTIVE_INJECT_MAX_BYTES) continue;
        usedBytes += lineBytes;
        lines.push(item.card);
        injectedCards[item.key] = item.card;
      }
      if (lines.length > 0) {
        parts.push(`Active user directives:\n${lines.join('\n')}`);
        nextMeta.injectedDirectiveCards = injectedCards;
        nextMeta.injectedDirectiveKeys = Object.keys(injectedCards);
        metaChanged = true;
      }
      if (userPrompt && (cache.localMtimeMs > 0 || cache.globalMtimeMs > 0)) {
        const kw = extractPromptKeywords(userPrompt);
        if (kw) {
          const recalled = queryPromptRecall(repo, globalEnDir(), kw);
          const injectedRecall =
            meta.injectedRecallCards && typeof meta.injectedRecallCards === 'object'
              ? { ...meta.injectedRecallCards }
              : {};
          const recallLines = [];
          for (const item of recalled) {
            if (injectedRecall[item.key] === item.card) continue;
            recallLines.push(item.card);
            injectedRecall[item.key] = item.card;
          }
          if (recallLines.length > 0) {
            parts.push(`Relevant memory:\n${recallLines.join('\n')}`);
            nextMeta.injectedRecallCards = injectedRecall;
            metaChanged = true;
          }
        }
      }
    }

    if (userPrompt && hasPreferenceCue(userPrompt)) {
      const cueHash = createHash('sha256').update(userPrompt.trim()).digest('hex').slice(0, 16);
      if (cueHash !== meta.lastCueHash) {
        parts.push(DIRECTIVE_CAPTURE_HINT);
        nextMeta.lastCueHash = cueHash;
        metaChanged = true;
      }
    }

    if (metaChanged) writeJsonAtomic(metaPath, nextMeta);
    if (parts.length === 0) return {};
    return {
      injectSteps: [
        {
          systemMessage: {
            systemMessage: parts.join('\n\n'),
          },
        },
      ],
      terminationBehavior: '',
    };
  }

  return {};
}

function main() {
  try {
    const raw = readFileSync(0, 'utf8');
    const payload = raw.trim() ? JSON.parse(raw) : {};
    const out = handleHook(payload);
    process.stdout.write(`${JSON.stringify(out)}\n`);
  } catch {
    process.stdout.write('{}\n');
  }
}

if (process.argv[1] && import.meta.url === pathToFileURL(resolve(process.argv[1])).href) {
  main();
}
