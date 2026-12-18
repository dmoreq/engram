import { createHash } from 'node:crypto';
import {
  appendFileSync,
  existsSync,
  mkdirSync,
  readdirSync,
  readFileSync,
  renameSync,
  rmdirSync,
  statSync,
  unlinkSync,
  writeFileSync,
} from 'node:fs';
import { homedir } from 'node:os';
import { join, relative, resolve } from 'node:path';
import { pathToFileURL } from 'node:url';
import { firstTranscriptTs, readJson, readLedgerTail, runEgSync } from './node_io.mjs';
import {
  classifyShellAll,
  classifyTool,
  isCodeLookup,
  isCodePath,
  isPureSymbolSearch,
  isRepoDiscovery,
  isVerifyCommand,
  LEDGER_KEEP_SECS,
  LEDGER_MAX,
} from '../shared/ledger.ts';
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
const NAV_EG_SET = new Set(['eg:search', 'eg:callers', 'eg:callees', 'eg:context', 'eg:symbols', 'eg:impact', 'eg:imports']);
const QUIET_SECS = 120;
const DISC_QUIET_ARM_SECS = 60;
const EDIT_QUIET_SECS = 180;
const DEFAULT_STEER_ARM = 'A4';
const VALID_ARMS = new Set(['A0', 'A1', 'A2', 'A3', 'A4']);

function resolveSteerArm() {
  const fromEnv = typeof process.env.ENGRAM_STEER_ARM === 'string' ? process.env.ENGRAM_STEER_ARM.trim() : '';
  if (VALID_ARMS.has(fromEnv)) return fromEnv;
  try {
    const armFile = join(globalEnDir(), 'steer_arm');
    if (existsSync(armFile)) {
      const firstLine = readFileSync(armFile, 'utf8').split(/\r?\n/, 1)[0]?.trim() || '';
      if (VALID_ARMS.has(firstLine)) return firstLine;
    }
  } catch {}
  return DEFAULT_STEER_ARM;
}

function hasEngramIndex(repo) {
  return Boolean(repo && existsSync(join(repo, '.engram', 'index.db')));
}

function normalizeRepoRel(targetPath, repo) {
  if (typeof targetPath !== 'string' || !targetPath) return '';
  if (!repo || !targetPath.startsWith('/')) return targetPath;
  const rel = relative(repo, targetPath);
  if (!rel || rel.startsWith('..')) return targetPath;
  return rel;
}

function pushUniqueCapped(arr, val, cap = 8) {
  const base = Array.isArray(arr) ? arr.filter((x) => typeof x === 'string' && x && x !== val) : [];
  if (!val) return base.slice(-cap);
  return [...base, val].slice(-cap);
}

function routingCardText(repo) {
  const r = repo ? `, root: "${repo}"` : '';
  return [
    'engram: code graph is indexed for this repo — use `call_mcp_tool(ServerName="engram", ...)` BEFORE `rg`/`grep_search` for symbol lookups:',
    `- Navigate: \`search\` ({terms: "<sym>"${r}}), \`context\` ({name: "<sym>", body: true, max_lines: 80${r}}), \`callers\` ({name: "<sym>"${r}})`,
    `- Post-edit: \`reuse\` ({paths: ["<edited>"], deep: true${r}}) and \`impact\` ({diff: true, co_change: true${r}})`,
    '- Fall back to `rg` only when `engram` returns no match or the target is non-code.',
  ].join('\n');
}

function buildPostEditHint(repo, needReuse, needImpact) {
  const r = repo ? `, root: "${repo}"` : '';
  const calls = [];
  if (needReuse.length > 0) {
    calls.push(`call_mcp_tool(ServerName="engram", ToolName="reuse", Arguments={paths: ${JSON.stringify(needReuse)}, deep: true${r}})`);
  }
  if (needImpact.length > 0) {
    calls.push(`call_mcp_tool(ServerName="engram", ToolName="impact", Arguments={diff: true, co_change: true${r}})`);
  }
  if (calls.length === 0) return EDIT_HINT_TEXT;
  return `engram: source edits pending post-edit verification (${needReuse.length || needImpact.length} file(s)). Run:\n- ${calls.join('\n- ')}`;
}

function extractProbeHits(stdout) {
  if (!stdout) return [];
  const hits = [];
  for (const raw of String(stdout).split('\n')) {
    const line = raw.trim();
    if (!line || line.startsWith('eg:') || line.startsWith('showing ') || line.startsWith('[')) continue;
    hits.push(line);
    if (hits.length >= 5) break;
  }
  return hits;
}

function extractGrepSearchTerm(toolCall) {
  if (!toolCall || toolCall.name !== 'grep_search') return '';
  const args = toolCall.args && typeof toolCall.args === 'object' ? toolCall.args : {};
  if (args.IsRegex || args.isRegex) return '';
  const q = typeof args.Query === 'string' ? args.Query : typeof args.query === 'string' ? args.query : '';
  const trimmed = q.trim();
  return /^[A-Za-z_][A-Za-z0-9_.:-]{2,63}$/.test(trimmed) ? trimmed : '';
}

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

function writeJsonAtomic(path, data) {
  const tmp = `${path}.tmp.${process.pid}`;
  writeFileSync(tmp, JSON.stringify(data));
  renameSync(tmp, path);
}

function readLedger(ledgerPath, now) {
  return readLedgerTail(ledgerPath, now - LEDGER_KEEP_SECS, 32768);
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
  const env = { ...process.env, ENGRAM_GLOBAL_DIR: globalDir };
  const args = ['--root', repo || process.cwd(), '--no-journal', 'mem', 'query', '--kind', 'directive', '--compact', '--limit', '20', '--max-bytes', '1536'];
  const stdout = runEgSync(args, 2500, env);
  return stdout === null ? [] : parseDirectiveLines(stdout);
}

function queryPromptRecall(repo, globalDir, keywords) {
  const env = { ...process.env, ENGRAM_GLOBAL_DIR: globalDir };
  const args = ['--root', repo || process.cwd(), '--no-journal', 'mem', 'query', '--compact', '--limit', '2', '--max-bytes', '384', '--', keywords];
  const stdout = runEgSync(args, 1500, env);
  if (stdout === null) return [];
  const items = [];
  for (const raw of stdout.split('\n')) {
    if (raw.startsWith('  ')) continue;
    const line = raw.trim();
    if (!line.startsWith('key=') || line.includes(' [directive] ')) continue;
    const key = line.slice(4).split(/\s+/, 1)[0];
    if (key) items.push({ key, card: line });
  }
  return items;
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

function handleSessionStart(payload, dir, metaPath, now, nowMs) {
  pruneStalePending(dir, nowMs);
  const prev = readJson(metaPath, {});
  const repo = firstWorkspace(payload) || prev.repo || '';
  const arm = resolveSteerArm();
  const shouldInjectRouting = arm !== 'A0' && hasEngramIndex(repo) && !prev.routingInjected;
  writeJsonAtomic(metaPath, {
    ...prev,
    conversationId: payload.conversationId || prev.conversationId || '',
    repo,
    steerArm: arm,
    startedAt: resolveStartedAt(prev.startedAt, payload.transcriptPath, now),
    lastHint: typeof prev.lastHint === 'number' ? prev.lastHint : 0,
    pendingHint: prev.pendingHint ?? '',
    ...(shouldInjectRouting ? { routingInjected: true } : {}),
  });
  if (shouldInjectRouting) {
    return {
      injectSteps: [{ systemMessage: { systemMessage: routingCardText(repo) } }],
    };
  }
  return {};
}

function tryPreToolRedirect(payload, meta, repo, ledgerPath, now, nowMs, command) {
  const toolName = payload.toolCall?.name;
  let term = '';
  if (toolName === 'run_command') {
    const parsed = isPureSymbolSearch(command);
    if (parsed.ok) term = parsed.term;
  } else if (toolName === 'grep_search') {
    term = extractGrepSearchTerm(payload.toolCall);
  }
  if (!term) return null;

  const recent = readLedger(ledgerPath, now);
  if (recent.some((x) => x.t >= now - 60 && NAV_EG_SET.has(x.k))) return null;

  const redirectedTerms = meta.redirectedTerms && typeof meta.redirectedTerms === 'object' ? { ...meta.redirectedTerms } : {};
  if (typeof redirectedTerms[term] === 'number' && now - redirectedTerms[term] < 300) return null;
  const recentRedirects = Object.values(redirectedTerms).filter((t) => typeof t === 'number' && now - t < 600).length;
  if (recentRedirects >= 3) return null;

  const env = { ...process.env, ENGRAM_GLOBAL_DIR: globalEnDir() };
  const stdout = runEgSync(['--root', repo, '--no-journal', 'search', '--limit', '5', '--', term], 600, env);
  const hits = extractProbeHits(stdout);
  if (hits.length === 0) return null;

  redirectedTerms[term] = now;
  for (const [k, ts] of Object.entries(redirectedTerms)) {
    if (typeof ts !== 'number' || now - ts >= 3600) delete redirectedTerms[k];
  }
  return {
    term,
    hits,
    redirectedTerms,
  };
}

function handlePreToolUse(payload, dir, metaPath, ledgerPath, now, nowMs) {
  const { kind, command, targetPath } = classifyAntigravityTool(payload.toolCall);
  const prev = readJson(metaPath, {});
  const resolvedStart = resolveStartedAt(prev.startedAt, payload.transcriptPath, now);
  const repo = prev.repo || firstWorkspace(payload);
  const arm = resolveSteerArm();
  const baseMeta = {
    ...prev,
    conversationId: payload.conversationId || prev.conversationId || '',
    repo,
    steerArm: arm,
    startedAt: resolvedStart,
    lastHint: typeof prev.lastHint === 'number' ? prev.lastHint : 0,
    pendingHint: prev.pendingHint ?? '',
  };
  if (!prev.repo || resolvedStart !== prev.startedAt || prev.steerArm !== arm) {
    if (repo || resolvedStart !== prev.startedAt || prev.steerArm !== arm) {
      writeJsonAtomic(metaPath, baseMeta);
    }
  }
  if (!kind) return {};

  const code =
    kind === 'discover'
      ? isRepoDiscovery(command, repo)
      : kind === 'edit'
        ? isCodePath(targetPath)
        : undefined;

  if (arm === 'A4' && kind === 'discover' && code === true && hasEngramIndex(repo)) {
    const redir = tryPreToolRedirect(payload, baseMeta, repo, ledgerPath, now, nowMs, command);
    if (redir) {
      writeJsonAtomic(metaPath, {
        ...baseMeta,
        redirectedTerms: redir.redirectedTerms,
        redirectCount: (typeof prev.redirectCount === 'number' ? prev.redirectCount : 0) + 1,
      });
      appendLedger(ledgerPath, { t: now, ts_ms: nowMs, k: 'eg:redirect', repo, sym: true }, now);
      return {
        decision: 'deny',
        reason: `engram already indexed \`${redir.term}\`:\n${redir.hits.join('\n')}\nCall call_mcp_tool(ServerName="engram", ToolName="context"|"callers"|"search", Arguments={..., root:"${repo}"}) to inspect; retry rg immediately if you need raw text/comments.`,
      };
    }
  }

  const id = safeId(payload.toolCall?.id || `${payload.stepIdx ?? '0'}-${payload.toolCall?.name}`);
  const pendingPath = join(dir, 'pending', `${id}.json`);
  writeJsonAtomic(pendingPath, {
    startedMs: nowMs,
    k: kind,
    ...(code !== undefined ? { code } : {}),
    ...(kind === 'discover' ? { sym: Boolean(code) && isCodeLookup(command) } : {}),
  });
  return {};
}

function handlePostToolUse(payload, dir, metaPath, ledgerPath, now, nowMs) {
  const { kind, command, targetPath } = classifyAntigravityTool(payload.toolCall);
  const id = safeId(payload.toolCall?.id || `${payload.stepIdx ?? '0'}-${payload.toolCall?.name}`);
  const pendingPath = join(dir, 'pending', `${id}.json`);
  const pending = readJson(pendingPath, null);
  if (existsSync(pendingPath)) {
    try { unlinkSync(pendingPath); } catch {}
  }
  const finalKind = pending?.k || kind;
  const arm = resolveSteerArm();
  const isPhaseArm = arm === 'A2' || arm === 'A3' || arm === 'A4';
  const meta = readJson(metaPath, { lastHint: 0, pendingHint: '' });
  const repo = meta.repo || firstWorkspace(payload);

  // Even for non-ledger tools (e.g. `cargo test`, `pytest`), track verification transition in A2..A4.
  if (!finalKind) {
    if (isPhaseArm && !payload.error && hasEngramIndex(repo)) {
      const needReuse = Array.isArray(meta.editedFilesSinceReuse) ? meta.editedFilesSinceReuse : [];
      const needImpact = Array.isArray(meta.editedFilesSinceImpact) ? meta.editedFilesSinceImpact : [];
      if (needReuse.length > 0 || needImpact.length > 0) {
        const nextNonEdit = (meta.nonEditSinceLastEdit || 0) + 1;
        const editSeq = meta.editSeq || 0;
        const shouldRemind = meta.lastPostEditRemindedSeq !== editSeq && (isVerifyCommand(command) || nextNonEdit >= 2);
        writeJsonAtomic(metaPath, {
          ...meta,
          steerArm: arm,
          nonEditSinceLastEdit: nextNonEdit,
          ...(shouldRemind
            ? {
                lastEditHint: now,
                lastPostEditRemindedSeq: editSeq,
                pendingHint: buildPostEditHint(repo, needReuse, needImpact),
              }
            : {}),
        });
      }
    }
    return {};
  }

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
    ts_ms: nowMs,
    k: finalKind,
    ...(repo ? { repo } : {}),
    ...(ms !== undefined ? { ms } : {}),
    ...(code !== undefined ? { code } : {}),
    ...(pending?.sym !== undefined
      ? { sym: pending.sym }
      : finalKind === 'discover'
        ? { sym: Boolean(code) && isCodeLookup(command) }
        : {}),
  };

  const shellKinds =
    payload.toolCall?.name === 'run_command' && typeof command === 'string' ? classifyShellAll(command) : [];
  const extraEgKinds = shellKinds.filter((k) => k.startsWith('eg:') && k !== finalKind);

  if (!payload.error) {
    let nextHint = '';
    let nextLastWriteHint = meta.lastWriteHint || 0;
    const recent = readLedger(ledgerPath, now);
    const nextMetaPatch = { steerArm: arm };

    if (!isPhaseArm) {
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
          ...nextMetaPatch,
          conversationId: payload.conversationId || meta.conversationId || '',
          repo,
          startedAt: resolveStartedAt(meta.startedAt, payload.transcriptPath, now),
          lastHint: now,
          lastWriteHint: nextLastWriteHint,
          pendingHint: nextHint,
        });
      }
    } else {
      // Phase-aligned A2..A4 state machine with independent discovery and post-edit cooldowns.
      let needReuse = Array.isArray(meta.editedFilesSinceReuse) ? [...meta.editedFilesSinceReuse] : [];
      let needImpact = Array.isArray(meta.editedFilesSinceImpact) ? [...meta.editedFilesSinceImpact] : [];
      let editSeq = typeof meta.editSeq === 'number' ? meta.editSeq : 0;
      let nonEditSinceLastEdit = typeof meta.nonEditSinceLastEdit === 'number' ? meta.nonEditSinceLastEdit : 0;
      let lastDiscoveryHint = typeof meta.lastDiscoveryHint === 'number' ? meta.lastDiscoveryHint : 0;
      let lastEditHint = typeof meta.lastEditHint === 'number' ? meta.lastEditHint : 0;
      let lastPostEditRemindedSeq = typeof meta.lastPostEditRemindedSeq === 'number' ? meta.lastPostEditRemindedSeq : 0;
      let metaDirty = false;
      const allEgKinds = new Set(shellKinds.filter((k) => k.startsWith('eg:')));
      if (finalKind.startsWith('eg:')) allEgKinds.add(finalKind);

      if (finalKind === 'edit' && code !== false) {
        const rel = normalizeRepoRel(targetPath, repo) || 'edited-file';
        needReuse = pushUniqueCapped(needReuse, rel);
        needImpact = pushUniqueCapped(needImpact, rel);
        editSeq += 1;
        nonEditSinceLastEdit = 0;
        metaDirty = true;
      } else {
        if (allEgKinds.has('eg:reuse')) {
          if (needReuse.length > 0) {
            needReuse = [];
            metaDirty = true;
          }
          if (writeHintAfter([...recent, entry], nextLastWriteHint)) {
            nextHint = WRITE_HINT;
            nextLastWriteHint = now;
          }
        }
        if (allEgKinds.has('eg:impact')) {
          if (needImpact.length > 0) {
            needImpact = [];
            metaDirty = true;
          }
        }
        if (!allEgKinds.has('eg:reuse') && !allEgKinds.has('eg:impact') && (needReuse.length > 0 || needImpact.length > 0)) {
          nonEditSinceLastEdit += 1;
          metaDirty = true;
        }
      }

      if (finalKind === 'discover' && code !== false) {
        const lastDisc = recent.length > 0 ? recent[recent.length - 1] : null;
        const consecutiveSym = Boolean(entry.sym) && lastDisc?.k === 'discover' && Boolean(lastDisc?.sym);
        const stdHint = hintAfter(recent, lastDiscoveryHint, now, command);
        if (stdHint || (consecutiveSym && now - lastDiscoveryHint >= DISC_QUIET_ARM_SECS)) {
          nextHint = discoveryHintText(command, repo);
          lastDiscoveryHint = now;
        }
      }

      if (
        !nextHint &&
        finalKind !== 'edit' &&
        hasEngramIndex(repo) &&
        (needReuse.length > 0 || needImpact.length > 0) &&
        lastPostEditRemindedSeq !== editSeq &&
        (isVerifyCommand(command) || nonEditSinceLastEdit >= 2)
      ) {
        nextHint = buildPostEditHint(repo, needReuse, needImpact);
        lastEditHint = now;
        lastPostEditRemindedSeq = editSeq;
      }

      if (nextHint) {
        entry.h = true;
        metaDirty = true;
      }
      if (metaDirty) {
        writeJsonAtomic(metaPath, {
          ...meta,
          ...nextMetaPatch,
          conversationId: payload.conversationId || meta.conversationId || '',
          repo,
          startedAt: resolveStartedAt(meta.startedAt, payload.transcriptPath, now),
          lastHint: nextHint ? now : (meta.lastHint || 0),
          lastDiscoveryHint,
          lastEditHint,
          lastWriteHint: nextLastWriteHint,
          editedFilesSinceReuse: needReuse,
          editedFilesSinceImpact: needImpact,
          editSeq,
          lastPostEditRemindedSeq,
          nonEditSinceLastEdit,
          ...(nextHint ? { pendingHint: nextHint } : {}),
        });
      }
    }
  }
  appendLedger(ledgerPath, entry, now);
  for (const extraKind of extraEgKinds) {
    appendLedger(ledgerPath, { t: now, ts_ms: nowMs, k: extraKind, ...(repo ? { repo } : {}) }, now);
  }
  return {};
}

function handlePreInvocation(payload, metaPath, now) {
  const meta = readJson(metaPath, {});
  const repo = meta.repo || firstWorkspace(payload);
  const arm = resolveSteerArm();
  const userPrompt =
    [payload?.lastUserInput, payload?.userPrompt, payload?.prompt].find((s) => typeof s === 'string' && s.trim()) || '';
  const parts = [];
  let metaChanged = meta.steerArm !== arm;
  const nextMeta = { ...meta, steerArm: arm };

  if ((payload?.invocationNum ?? 0) === 0 && arm !== 'A0' && hasEngramIndex(repo) && !meta.routingInjected) {
    parts.push(routingCardText(repo));
    nextMeta.routingInjected = true;
    metaChanged = true;
  }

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
    injectSteps: [{ systemMessage: { systemMessage: parts.join('\n\n') } }],
    terminationBehavior: '',
  };
}

function handleStop(payload, metaPath) {
  const arm = resolveSteerArm();
  if (arm !== 'A3' && arm !== 'A4') return {};
  if (payload?.terminationReason !== 'NO_TOOL_CALL') return {};
  if (payload?.continuationActive) return {};
  if (payload?.fullyIdle === false) return {};

  const meta = readJson(metaPath, {});
  const repo = meta.repo || firstWorkspace(payload);
  if (!hasEngramIndex(repo)) return {};

  const needReuse = Array.isArray(meta.editedFilesSinceReuse) ? meta.editedFilesSinceReuse : [];
  const needImpact = Array.isArray(meta.editedFilesSinceImpact) ? meta.editedFilesSinceImpact : [];
  if (needReuse.length === 0 && needImpact.length === 0) return {};

  const editSeq = typeof meta.editSeq === 'number' ? meta.editSeq : 0;
  if (meta.lastStopGateEditSeq === editSeq) return {};

  writeJsonAtomic(metaPath, {
    ...meta,
    steerArm: arm,
    lastStopGateEditSeq: editSeq,
    stopGateCount: (typeof meta.stopGateCount === 'number' ? meta.stopGateCount : 0) + 1,
  });
  return {
    decision: 'continue',
    reason: buildPostEditHint(repo, needReuse, needImpact),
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

  if (event === 'SessionStart') return handleSessionStart(payload, dir, metaPath, now, nowMs);
  if (event === 'PreToolUse') return handlePreToolUse(payload, dir, metaPath, ledgerPath, now, nowMs);
  if (event === 'PostToolUse') return handlePostToolUse(payload, dir, metaPath, ledgerPath, now, nowMs);
  if (event === 'PreInvocation') return handlePreInvocation(payload, metaPath, now);
  if (event === 'Stop') return handleStop(payload, metaPath);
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
