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
import { join, resolve } from 'node:path';
import { pathToFileURL } from 'node:url';
import { classifyTool, isCodeLookup, isCodePath, isRepoDiscovery, LEDGER_KEEP_SECS, LEDGER_MAX } from '../shared/ledger.ts';
import { hintAfter } from '../shared/steer.ts';

const HINT_TEXT =
  'engram: call `search` (pass `terms`, not `query`, and `root` in worktrees), `callers`, or `context` on the `engram` MCP server for path:line and caller counts in one call. Fall back to shell or grep only when engram has no answer.';
const EDIT_HINT_TEXT =
  'engram: before or after editing source code, check `impact` and `reuse` on the `engram` MCP server (pass `root` in worktrees) to catch affected callers and duplicate helpers.';
const MEM_WRITE_HINT_TEXT =
  'engram: you have made multiple source edits without recording project memory — after verifying this fix, save non-obvious gotchas or decisions via `mem_write` (kind: gotcha|decision).';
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
      conversationId: payload.conversationId || prev.conversationId || '',
      repo,
      startedAt: resolveStartedAt(prev.startedAt, payload.transcriptPath, now),
      lastHint: typeof prev.lastHint === 'number' ? prev.lastHint : 0,
      pendingHint: Boolean(prev.pendingHint),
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
      let memHinted = Boolean(meta.memHinted);
      const recent = readLedger(ledgerPath, now);
      if (finalKind === 'discover' && code !== false) {
        if (hintAfter(recent, meta.lastHint || 0, now, command)) {
          nextHint = discoveryHintText(command, repo);
        }
      } else if (finalKind === 'edit' && code !== false) {
        const lastReuseIdx = recent.findLastIndex((x) => x.k === 'eg:reuse');
        const editsSinceReuse =
          recent.slice(lastReuseIdx + 1).filter((x) => x.k === 'edit' && x.code !== false).length + 1;
        const totalCodeEdits = recent.filter((x) => x.k === 'edit' && x.code !== false).length + 1;
        const hasMemWrite = recent.some((x) => x.k === 'eg:mem_write');
        const sinceLastHint = now - (meta.lastHint || 0);
        const hasLookup = recent.slice(-10).some((x) => EDIT_LOOKBACK_TOOLS.has(x.k));

        if (!memHinted && totalCodeEdits >= 5 && !hasMemWrite && sinceLastHint >= QUIET_SECS) {
          nextHint = MEM_WRITE_HINT_TEXT;
          memHinted = true;
        } else if (editsSinceReuse >= 3 && sinceLastHint >= EDIT_QUIET_SECS) {
          nextHint = `engram: ${editsSinceReuse} source edits since last reuse check — run \`impact\` and \`reuse\` on the \`engram\` MCP server${repo ? ` (root="${repo}")` : ''} to verify affected callers and avoid duplicate helpers.`;
        } else if (sinceLastHint >= QUIET_SECS && !hasLookup) {
          nextHint = EDIT_HINT_TEXT;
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
          pendingHint: nextHint,
          memHinted,
        });
      }
    }
    appendLedger(ledgerPath, entry, now);
    return {};
  }

  if (event === 'PreInvocation') {
    const meta = readJson(metaPath, null);
    const msg =
      typeof meta?.pendingHint === 'string' && meta.pendingHint
        ? meta.pendingHint
        : meta?.pendingHint === true
          ? HINT_TEXT
          : '';
    if (!msg) return {};
    writeJsonAtomic(metaPath, { ...meta, pendingHint: '' });
    return {
      injectSteps: [
        {
          systemMessage: {
            systemMessage: msg,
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
