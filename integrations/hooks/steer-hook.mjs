#!/usr/bin/env node
// Headless Arm A4 lifecycle steering hook for Claude Code and Codex.
// Zero UI, zero network, strictly fail-open ({} + exit 0 on any error).
// State lives strictly under <ENGRAM_GLOBAL_DIR || ~/.engram>/hook-state/<host>/<session>/.

import { spawnSync } from 'node:child_process';
import { createHash } from 'node:crypto';
import {
  appendFileSync,
  closeSync,
  existsSync,
  fstatSync,
  mkdirSync,
  openSync,
  readdirSync,
  readFileSync,
  readSync,
  realpathSync,
  renameSync,
  rmSync,
  statSync,
  unlinkSync,
  writeFileSync,
} from 'node:fs';
import { homedir } from 'node:os';
import { dirname, join, relative, resolve } from 'node:path';
import { pathToFileURL } from 'node:url';
import {
  DEFAULT_STEER_ARM,
  DIRECTIVE_INJECT_MAX_BYTES,
  MEM_CLEAR_TOOLS,
  MEM_STALE_KEYS_CAP,
  NAV_EG_SET,
  VALID_ARMS,
  extractProbeHits,
  formatRecallCandidateBlock,
  parseDirectiveLines,
  parseRecallCards,
  pushUniqueCapped,
} from './shared/hook-core.mjs';
import {
  classifyShellAll,
  classifyTool,
  detectVerifyLoop,
  extractPatchPaths,
  findSymbolLookup,
  isCodeLookup,
  isCodePath,
  isPureSymbolSearch,
  isRepoDiscovery,
  searchDirs,
  shellEditTargets,
  isVerifyCommand,
  LEDGER_KEEP_SECS,
  LEDGER_MAX,
} from './shared/ledger.mjs';
import {
  DIRECTIVE_CAPTURE_HINT,
  LOOP_QUIET_SECS,
  RECALL_STALE_FOOTER,
  WRITE_HINT,
  buildStaleMemHint,
  detectPromptDomains,
  extractPromptKeywords,
  hasPreferenceCue,
  hintAfter,
  normalizeErrorSignature,
  parseStaleCompactCards,
  verifyLoopHint,
  writeHintAfter,
} from './shared/steer.mjs';
import { globalEngramDir as globalEnDir, loadTuning, note, startTrace, writeEvent } from './telemetry.mjs';

const SYMBOL_IDENT_RE = /^[A-Za-z_][A-Za-z0-9_.:-]{2,63}$/;
const SESSION_TTL_MS = LEDGER_KEEP_SECS * 1000;
const COMPACT_LOCK_STALE_MS = 10_000;
const COMPACT_MIN_BYTES = 32 * 1024;
/** Built-in subagents that never navigate repository code. */
const NON_CODE_AGENTS = new Set(['web-fetch', 'claude-code-guide', 'statusline-setup']);
let tuning = loadTuning();

function resolveEgBin() {
  if (process.env.EG_BIN) return process.env.EG_BIN;
  const cargoBin = join(homedir(), '.cargo', 'bin', 'eg');
  if (existsSync(cargoBin)) return cargoBin;
  return 'eg';
}

function runEg(args, timeoutMs = 600) {
  try {
    const res = spawnSync(resolveEgBin(), args, {
      encoding: 'utf8',
      timeout: timeoutMs,
      maxBuffer: 256 * 1024,
      stdio: ['ignore', 'pipe', 'pipe'],
      env: { ...process.env, ENGRAM_GLOBAL_DIR: globalEnDir() },
    });
    return { status: res.status ?? -1, stdout: res.stdout || '', stderr: res.stderr || '' };
  } catch {
    return { status: -1, stdout: '', stderr: '' };
  }
}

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

function safeId(raw) {
  const s = String(raw || 'default').replace(/[^A-Za-z0-9_.-]/g, '_');
  return s.slice(0, 96) || 'default';
}

function findGitRoot(cwd) {
  if (!cwd || typeof cwd !== 'string') return '';
  let cur = resolve(cwd);
  for (;;) {
    if (existsSync(join(cur, '.git'))) return cur;
    const parent = dirname(cur);
    if (parent === cur) return resolve(cwd);
    cur = parent;
  }
}

/** Checkout a shell search runs in: a nested worktree has its own index, and the session repo's lines can differ. */
function searchRepo(command, cwd, repo) {
  const dirs = searchDirs(command).map((d) => d.replace(/^~(?=\/|$)/, homedir()));
  if (dirs.some((d) => /[$`]/.test(d) || d === '-')) return repo;
  const root = findGitRoot(resolve(cwd || repo || '.', ...dirs));
  return existsSync(join(root, '.git')) ? root : repo;
}

function hasEngramIndex(repo) {
  return Boolean(repo && existsSync(join(repo, '.engram', 'index.db')));
}

function hasMemoryDb(repo) {
  return Boolean(repo && existsSync(join(repo, '.engram', 'memory.db')));
}

function queryStaleNotesForFiles(repo, files, seenKeys, maxItems = 3) {
  if (!hasMemoryDb(repo) || !Array.isArray(files) || files.length === 0) return [];
  const collected = [];
  const seen = new Set(seenKeys);
  for (const file of files.slice(-3)) {
    const res = runEg(
      ['--root', repo, '--no-journal', 'mem', 'query', '--local', '--stale', '--ref', file, '--compact', '--limit', String(maxItems), '--max-bytes', '768'],
      400,
    );
    if (res.status !== 0 || !res.stdout) continue;
    for (const card of parseStaleCompactCards(res.stdout, maxItems)) {
      if (seen.has(card.key)) continue;
      seen.add(card.key);
      collected.push(card);
      if (collected.length >= maxItems) return collected;
    }
  }
  return collected;
}

function queryOneBrokenNote(repo, seenKeys) {
  if (!hasMemoryDb(repo)) return null;
  const res = runEg(
    ['--root', repo, '--no-journal', 'mem', 'query', '--local', '--stale', '--compact', '--limit', '5', '--max-bytes', '768'],
    400,
  );
  if (res.status !== 0 || !res.stdout) return null;
  const seen = new Set(seenKeys);
  return parseStaleCompactCards(res.stdout, 5).find((c) => c.broken && !seen.has(c.key)) || null;
}

function normalizeRepoRel(targetPath, repo) {
  if (typeof targetPath !== 'string' || !targetPath) return '';
  if (!repo || !targetPath.startsWith('/')) return targetPath;
  const rel = relative(repo, targetPath);
  if (!rel || rel.startsWith('..')) return targetPath;
  return rel;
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

function fileMtimeMs(path) {
  try {
    return statSync(path).mtimeMs;
  } catch {
    return 0;
  }
}

function dbStampMs(dbPath) {
  return Math.max(fileMtimeMs(dbPath), fileMtimeMs(`${dbPath}-wal`));
}

function readLedgerTail(path, cutoffSec, maxBytes = 32768) {
  let fd = -1;
  try {
    fd = openSync(path, 'r');
    const { size } = fstatSync(fd);
    if (size === 0) return [];
    const len = Math.min(size, maxBytes);
    const pos = Math.max(0, size - len);
    const buf = Buffer.allocUnsafe(len);
    const read = readSync(fd, buf, 0, len, pos);
    let raw = buf.subarray(0, read).toString('utf8');
    if (pos > 0) {
      const nl = raw.indexOf('\n');
      raw = nl >= 0 ? raw.slice(nl + 1) : '';
    }
    const rows = [];
    for (const line of raw.split('\n')) {
      if (!line.trim()) continue;
      try {
        const entry = JSON.parse(line);
        if (entry && typeof entry.t === 'number' && typeof entry.k === 'string' && entry.t > cutoffSec) {
          rows.push(entry);
        }
      } catch {}
    }
    return rows.slice(-LEDGER_MAX);
  } catch {
    return [];
  } finally {
    if (fd >= 0) {
      try { closeSync(fd); } catch {}
    }
  }
}

function readLedgerRows(path, cutoffSec) {
  try {
    const raw = readFileSync(path, 'utf8');
    const rows = [];
    for (const line of raw.split('\n')) {
      if (!line.trim()) continue;
      try {
        const entry = JSON.parse(line);
        if (entry && typeof entry.t === 'number' && typeof entry.k === 'string' && entry.t > cutoffSec) {
          rows.push(entry);
        }
      } catch {}
    }
    return rows.slice(-LEDGER_MAX);
  } catch {
    return [];
  }
}

function isPidAlive(pid) {
  if (!Number.isInteger(pid) || pid <= 0) return false;
  try {
    process.kill(pid, 0);
    return true;
  } catch (err) {
    return err?.code === 'EPERM';
  }
}

function acquireCompactLock(lockPath) {
  for (let attempt = 0; attempt < 2; attempt++) {
    let fd = -1;
    try {
      fd = openSync(lockPath, 'wx');
      writeFileSync(fd, `${process.pid} ${Date.now()}\n`);
      closeSync(fd);
      fd = -1;
      return true;
    } catch (err) {
      if (fd >= 0) {
        try { closeSync(fd); } catch {}
      }
      if (err?.code !== 'EEXIST' || attempt === 1) return false;
      try {
        const ageMs = Date.now() - statSync(lockPath).mtimeMs;
        let stale = ageMs > COMPACT_LOCK_STALE_MS;
        if (!stale) {
          const pid = Number.parseInt(readFileSync(lockPath, 'utf8').trim().split(/\s+/)[0] || '', 10);
          if (Number.isInteger(pid) && pid > 0 && !isPidAlive(pid)) stale = true;
        }
        if (stale) {
          unlinkSync(lockPath);
          continue;
        }
      } catch {}
      return false;
    }
  }
  return false;
}

function appendLedger(ledgerPath, entry, now) {
  try {
    appendFileSync(ledgerPath, `${JSON.stringify(entry)}\n`);
    if (statSync(ledgerPath).size < COMPACT_MIN_BYTES) return;
    const raw = readFileSync(ledgerPath, 'utf8');
    if (raw.split('\n').filter(Boolean).length <= LEDGER_MAX + 250) return;

    const lockPath = `${ledgerPath}.compact.lock`;
    if (!acquireCompactLock(lockPath)) return;
    try {
      if (readFileSync(ledgerPath, 'utf8').split('\n').filter(Boolean).length <= LEDGER_MAX + 250) return;
      const cutoff = (typeof now === 'number' ? now : Math.floor(Date.now() / 1000)) - LEDGER_KEEP_SECS;
      const kept = readLedgerRows(ledgerPath, cutoff).map((r) => JSON.stringify(r)).join('\n');
      const tmp = `${ledgerPath}.tmp.${process.pid}`;
      writeFileSync(tmp, kept ? `${kept}\n` : '');
      renameSync(tmp, ledgerPath);
    } finally {
      try { unlinkSync(lockPath); } catch {}
    }
  } catch {}
}

function pruneOldSessions(hostDir, nowMs) {
  try {
    for (const name of readdirSync(hostDir)) {
      const p = join(hostDir, name);
      try {
        if (nowMs - statSync(p).mtimeMs > SESSION_TTL_MS) {
          rmSync(p, { recursive: true, force: true });
        }
      } catch {}
    }
  } catch {}
}

function routingCardText(host, repo) {
  const r = repo ? `, root: "${repo}"` : '';
  if (host === 'codex') {
    return [
      'engram: code graph is indexed for this repo — prefer `tools.mcp__engram__*` BEFORE `exec_command("rg ...")` for symbol lookups:',
      `- Navigate: \`mcp__engram__search\` ({terms: "<sym>"${r}}), \`mcp__engram__context\` ({name: "<sym>", body: true, max_lines: 80${r}}), \`mcp__engram__callers\` ({name: "<sym>"${r}})`,
      `- Post-edit: \`mcp__engram__reuse\` ({paths: ["<edited>"], deep: true${r}}) and \`mcp__engram__impact\` ({diff: true, co_change: true${r}})`,
      '- Fall back to `rg` only when `engram` returns no match or the target is non-code.',
    ].join('\n');
  }
  return [
    'engram: code graph is indexed for this repo. Load deferred MCP tools once via `ToolSearch("select:mcp__engram__search,mcp__engram__context,mcp__engram__callers,mcp__engram__reuse,mcp__engram__impact,mcp__engram__mem_query,mcp__engram__mem_write")` (or fall back to `eg` CLI if MCP is unavailable):',
    `- Navigate: \`mcp__engram__search\` ({terms: "<sym>"${r}}), \`mcp__engram__context\` ({name: "<sym>", body: true, max_lines: 80${r}}), \`mcp__engram__callers\` ({name: "<sym>"${r}})`,
    `- Post-edit: \`mcp__engram__reuse\` ({paths: ["<edited>"], deep: true${r}}) and \`mcp__engram__impact\` ({diff: true, co_change: true${r}})`,
    '- Fall back to Bash/Grep only when `engram` returns no match or the target is non-code.',
  ].join('\n');
}

function buildPostEditHint(host, repo, needReuse, needImpact) {
  const r = repo ? `, root: "${repo}"` : '';
  const calls = [];
  if (needReuse.length > 0) {
    calls.push(`mcp__engram__reuse({paths: ${JSON.stringify(needReuse)}, deep: true${r}})`);
  }
  if (needImpact.length > 0) {
    calls.push(`mcp__engram__impact({diff: true, co_change: true${r}})`);
  }
  const fallback =
    host === 'codex'
      ? ' (or `eg reuse --deep && eg impact --diff --co-change`)'
      : ' (load via ToolSearch if deferred, or run `eg reuse --deep && eg impact --diff --co-change`)';
  const count = needReuse.length || needImpact.length;
  return `engram: source edits pending post-edit verification (${count} file(s))${fallback}:\n- ${calls.join('\n- ')}`;
}

function loadDirectiveCache(prevCache, repo) {
  const localMtimeMs = repo ? dbStampMs(join(repo, '.engram', 'memory.db')) : 0;
  const globalMtimeMs = dbStampMs(join(globalEnDir(), 'memory.db'));
  if (globalMtimeMs === 0) {
    const unchanged = prevCache?.localMtimeMs === localMtimeMs && prevCache?.globalMtimeMs === 0;
    return { cache: { localMtimeMs, globalMtimeMs: 0, items: [] }, changed: !unchanged };
  }
  if (prevCache && prevCache.globalMtimeMs === globalMtimeMs) {
    const changed = prevCache.localMtimeMs !== localMtimeMs;
    return { cache: changed ? { ...prevCache, localMtimeMs } : prevCache, changed };
  }
  const res = runEg(
    ['--root', repo || process.cwd(), '--no-journal', 'mem', 'query', '--global', '--kind', 'directive', '--compact', '--limit', '20', '--max-bytes', '1536'],
    2500,
  );
  const items = res.status === 0 ? parseDirectiveLines(res.stdout) : [];
  return { cache: { localMtimeMs, globalMtimeMs, items }, changed: true };
}

function queryPromptRecall(repo, keywords) {
  const res = runEg(
    ['--root', repo || process.cwd(), '--no-journal', 'mem', 'query', '--compact', '--limit', '2', '--max-bytes', '384', '--', keywords],
    1500,
  );
  if (res.status !== 0 || !res.stdout) return [];
  return parseRecallCards(res.stdout);
}

function collectDirectives(meta, repo, promptDomains, includeScoped) {
  const { cache, changed } = loadDirectiveCache(meta.directiveCache, repo);
  const injectedCards =
    meta.injectedDirectiveCards && typeof meta.injectedDirectiveCards === 'object'
      ? { ...meta.injectedDirectiveCards }
      : {};
  const lines = [];
  let usedBytes = Buffer.byteLength('Active user directives:', 'utf8');
  for (const item of cache.items) {
    if (injectedCards[item.key] === item.card) continue;
    if (!item.always && (!includeScoped || !item.domains.some((d) => promptDomains.includes(d)))) continue;
    const lineBytes = 1 + Buffer.byteLength(item.card, 'utf8');
    if (usedBytes + lineBytes > DIRECTIVE_INJECT_MAX_BYTES) continue;
    usedBytes += lineBytes;
    lines.push(item.card);
    injectedCards[item.key] = item.card;
  }
  return { cache, changed, injectedCards, lines };
}

function extractCommand(toolInput) {
  if (!toolInput || typeof toolInput !== 'object') return undefined;
  if (typeof toolInput.command === 'string') return toolInput.command;
  if (typeof toolInput.cmd === 'string') return toolInput.cmd;
  return undefined;
}

/** Files an in-place shell edit changed; empty when unknown, which keeps the edit counted. */
function shellEditFiles(command, cwd) {
  const files = [];
  for (const parts of shellEditTargets(command) || []) {
    const steps = parts.map((d) => d.replace(/^~(?=\/|$)/, homedir()));
    // The payload cwd can already include the command's own `cd`.
    const file = [resolve(cwd || '.', ...steps), resolve(cwd || '.', steps.at(-1))].find((f) => existsSync(f));
    if (!file) return [];
    files.push(file);
  }
  return files;
}

/** Source that `eg reuse` and `eg impact --diff` can check: Git-ignored files are neither indexed nor in a diff. */
function isCheckableEdit(path, cwd, repo) {
  if (!isCodePath(path, repo)) return false;
  const file = resolve(cwd || repo || '.', path);
  const root = findGitRoot(dirname(file));
  if (!existsSync(join(root, '.git'))) return Boolean(repo) && file.startsWith(`${repo}/`);
  return spawnSync('git', ['-C', root, 'check-ignore', '-q', '--', file], { stdio: 'ignore', timeout: 500 }).status !== 0;
}

function extractEditTargets(toolName, toolInput) {
  if (toolName === 'apply_patch') {
    const raw =
      typeof toolInput === 'string'
        ? toolInput
        : typeof toolInput?.input === 'string'
          ? toolInput.input
          : typeof toolInput?.patch === 'string'
            ? toolInput.patch
            : '';
    return extractPatchPaths(raw);
  }
  if (toolInput && typeof toolInput === 'object') {
    const p = toolInput.file_path || toolInput.notebook_path || toolInput.path;
    if (typeof p === 'string' && p) return [p];
  }
  return [];
}

function extractGrepSymbolTerm(toolInput, repo) {
  if (!toolInput || typeof toolInput !== 'object') return { term: '', scope: '' };
  if (toolInput.glob || toolInput.type) return { term: '', scope: '' };
  const mode = toolInput.output_mode;
  if (mode === 'files_with_matches' || mode === 'count') return { term: '', scope: '' };
  const rawPat = typeof toolInput.pattern === 'string' ? toolInput.pattern.trim() : '';
  if (!SYMBOL_IDENT_RE.test(rawPat)) return { term: '', scope: '' };
  let scope = '';
  if (typeof toolInput.path === 'string' && toolInput.path.trim()) {
    const rawPath = toolInput.path.trim();
    if (!isCodePath(rawPath, repo)) return { term: '', scope: '' };
    if (rawPath.startsWith('/')) {
      const rel = normalizeRepoRel(rawPath, repo);
      if (rel.startsWith('/')) return { term: '', scope: '' };
      scope = rel.replace(/\/$/, '').replace(/^\.\/?$/, '');
    } else {
      scope = rawPath.replace(/\/$/, '').replace(/^\.\/?$/, '');
    }
  }
  return { term: rawPat, scope };
}

function hookContext(eventName, text) {
  return { hookSpecificOutput: { hookEventName: eventName, additionalContext: text } };
}

function handleSessionStart(payload, host, metaPath, now) {
  const meta = readJson(metaPath, {});
  const repo = findGitRoot(payload.cwd) || meta.repo || '';
  const arm = resolveSteerArm();
  const indexed = hasEngramIndex(repo);
  if (indexed) {
    const probe = runEg(['--root', repo, '--no-journal', 'search', '--limit', '1', '--', '__schema_probe__'], 800);
    if (probe.status === 5) {
      runEg(['--root', repo, '--no-journal', 'build'], 4000);
    }
  }
  const parts = [];
  const nextMeta = { ...meta, repo, host, steerArm: arm, startedAt: meta.startedAt || now };
  if (arm !== 'A0' && indexed && !meta.routingInjected) {
    parts.push(routingCardText(host, repo));
    nextMeta.routingInjected = true;
  }
  if (indexed || dbStampMs(join(globalEnDir(), 'memory.db')) > 0) {
    const dirRes = collectDirectives(meta, repo, [], false);
    nextMeta.directiveCache = dirRes.cache;
    nextMeta.injectedDirectiveCards = dirRes.injectedCards;
    if (dirRes.lines.length > 0) parts.push(`Active user directives:\n${dirRes.lines.join('\n')}`);
  }
  writeJsonAtomic(metaPath, nextMeta);
  if (parts.length === 0) return {};
  note({ action: 'card' });
  return hookContext('SessionStart', parts.join('\n\n'));
}

function handleUserPromptSubmit(payload, host, metaPath, now) {
  const meta = readJson(metaPath, {});
  const repo = meta.repo || findGitRoot(payload.cwd);
  const arm = resolveSteerArm();
  const indexed = hasEngramIndex(repo);
  const prompt = typeof payload.prompt === 'string' ? payload.prompt : '';
  const parts = [];
  const nextMeta = { ...meta, repo, host, steerArm: arm, startedAt: meta.startedAt || now };
  let dirty = meta.steerArm !== arm || meta.repo !== repo;

  if (arm !== 'A0' && indexed && !meta.routingInjected) {
    parts.push(routingCardText(host, repo));
    nextMeta.routingInjected = true;
    dirty = true;
  }
  if (indexed || dbStampMs(join(globalEnDir(), 'memory.db')) > 0) {
    const domains = prompt ? detectPromptDomains(prompt) : [];
    const dirRes = collectDirectives(meta, repo, domains, true);
    if (dirRes.changed || dirRes.lines.length > 0) {
      nextMeta.directiveCache = dirRes.cache;
      nextMeta.injectedDirectiveCards = dirRes.injectedCards;
      dirty = true;
    }
    if (dirRes.lines.length > 0) parts.push(`Active user directives:\n${dirRes.lines.join('\n')}`);
    if (prompt && (dirRes.cache.localMtimeMs > 0 || dirRes.cache.globalMtimeMs > 0)) {
      const kw = extractPromptKeywords(prompt);
      if (kw) {
        const recalled = queryPromptRecall(repo, kw);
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
          parts.push(formatRecallCandidateBlock(recallLines, RECALL_STALE_FOOTER));
          nextMeta.injectedRecallCards = injectedRecall;
          dirty = true;
        }
      }
    }
  }
  if (arm !== 'A0' && hasMemoryDb(repo) && !nextMeta.brokenMemReminded) {
    let remindedKeys = Array.isArray(nextMeta.staleMemRemindedKeys) ? [...nextMeta.staleMemRemindedKeys] : [];
    const broken = queryOneBrokenNote(repo, remindedKeys);
    nextMeta.brokenMemReminded = true;
    dirty = true;
    if (broken) {
      parts.push(buildStaleMemHint([broken], 'broken', repo));
      remindedKeys = pushUniqueCapped(remindedKeys, broken.key, MEM_STALE_KEYS_CAP);
      nextMeta.staleMemRemindedKeys = remindedKeys;
    }
  }
  if (prompt && hasPreferenceCue(prompt)) {
    const cueHash = createHash('sha256').update(prompt.trim()).digest('hex').slice(0, 16);
    if (cueHash !== meta.lastCueHash) {
      parts.push(DIRECTIVE_CAPTURE_HINT);
      nextMeta.lastCueHash = cueHash;
      dirty = true;
    }
  }
  if (dirty) writeJsonAtomic(metaPath, nextMeta);
  if (parts.length === 0) return {};
  note({ action: 'card' });
  return hookContext('UserPromptSubmit', parts.join('\n\n'));
}

function skip(reason) {
  note({ reason });
  return {};
}

function handleSubagentStart(payload, metaPath) {
  if (resolveSteerArm() === 'A0' || !tuning.subagent_card) return skip('arm_off');
  if (NON_CODE_AGENTS.has(payload.agent_type)) return skip('non_code_agent');
  const repo = readJson(metaPath, {}).repo || findGitRoot(payload.cwd);
  if (!hasEngramIndex(repo)) return skip('no_index');
  note({ action: 'card' });
  return hookContext('SubagentStart', [
    `engram: a code graph of ${repo} is indexed. For symbol lookups run these in Bash before rg/grep:`,
    '- `eg search "<sym>"` (definitions + caller counts), `eg context <sym> --body` (source, callers, callees), `eg callers <sym>`',
    '- Use rg/grep for free text, comments, docs, or when `eg` returns no match.',
  ].join('\n'));
}

/** Attach index hits to a chained symbol search that already ran: it cannot be denied without losing its other steps. */
function inlineHits(meta, repo, lookup, recent, now) {
  if (!lookup.eligible || !hasEngramIndex(repo)) return null;
  if (recent.some((x) => x.t >= now - tuning.recent_nav_secs && NAV_EG_SET.has(x.k))) return null;
  const shown = {};
  for (const [term, ts] of Object.entries(meta.inlineTerms || {})) if (now - ts < 3600) shown[term] = ts;
  if (new Set(Object.values(shown).filter((ts) => now - ts < 600)).size >= tuning.inline_max_per_10m) return null;
  const lines = [];
  for (const term of lookup.terms.filter((t) => !shown[t]).slice(0, tuning.inline_max_terms)) {
    const probe = runEg(['--root', repo, '--no-journal', 'search', '--limit', '5', '--', term], 600);
    shown[term] = now;
    if (probe.status === 0) lines.push(...extractProbeHits(probe.stdout, term, '').slice(0, 3));
  }
  const text = lines.length === 0 ? '' : `engram index hits for this search:\n${lines.join('\n')}\nFor source, callers, and callees use \`eg context <sym> --body\` or \`mcp__engram__context\` (root="${repo}") instead of another rg/grep.`;
  return { shown, text };
}

function handlePreToolUse(payload, host, metaPath, ledgerPath, now, nowMs) {
  const arm = resolveSteerArm();
  const meta = readJson(metaPath, {});
  const toolName = typeof payload.tool_name === 'string' ? payload.tool_name : '';
  const toolInput = payload.tool_input;
  const sessionRepo = meta.repo || findGitRoot(payload.cwd);
  const repo = toolName === 'Bash' ? searchRepo(extractCommand(toolInput), payload.cwd, sessionRepo) : sessionRepo;
  if (arm !== 'A4' && arm !== 'A5') return skip('arm_off');
  if (!hasEngramIndex(repo)) return skip('no_index');

  let term = '';
  let scope = '';

  if (toolName === 'Bash') {
    const cmd = extractCommand(toolInput);
    const lookup = findSymbolLookup(cmd, repo);
    note({ nav_eligible: lookup.eligible });
    if (!isRepoDiscovery(cmd, repo)) return skip(lookup.eligible ? 'compound' : lookup.reason);
    const parsed = isPureSymbolSearch(cmd);
    if (!parsed.ok) return skip(lookup.eligible ? 'compound' : lookup.reason);
    const words = cmd.trim().split(/\s+/);
    const index = words.findIndex((word) => word.replace(/^['"]|['"]$/g, '') === parsed.term);
    if (index < 1 || words.length > index + 2) return skip('compound');
    term = parsed.term;
    scope = (words[index + 1] || '').replace(/\/$/, '').replace(/^\.\/?$/, '');
  } else if (toolName === 'Grep') {
    const extracted = extractGrepSymbolTerm(toolInput, repo);
    term = extracted.term;
    scope = extracted.scope;
  }
  if (!term) return skip('not_symbol');

  const recent = readLedgerTail(ledgerPath, now - LEDGER_KEEP_SECS);
  if (recent.some((x) => x.t >= now - tuning.recent_nav_secs && NAV_EG_SET.has(x.k))) return skip('recent_nav');

  const redirectedTerms = meta.redirectedTerms && typeof meta.redirectedTerms === 'object' ? { ...meta.redirectedTerms } : {};
  if (typeof redirectedTerms[term] === 'number' && now - redirectedTerms[term] < tuning.redirect_term_quiet_secs) return skip('retry');
  const recentRedirects = Object.values(redirectedTerms).filter((t) => typeof t === 'number' && now - t < 600).length;
  if (recentRedirects >= tuning.redirect_max_per_10m) return skip('redirect_cap');

  const probe = runEg(['--root', repo, '--no-journal', 'search', '--limit', '5', '--', term], 600);
  if (probe.status !== 0) return skip('probe_failed');
  const hits = extractProbeHits(probe.stdout, term, scope);
  if (hits.length === 0) return skip('probe_miss');

  redirectedTerms[term] = now;
  for (const [k, ts] of Object.entries(redirectedTerms)) {
    if (typeof ts !== 'number' || now - ts >= 3600) delete redirectedTerms[k];
  }
  writeJsonAtomic(metaPath, {
    ...meta,
    repo,
    host,
    steerArm: arm,
    redirectedTerms,
    redirectCount: (typeof meta.redirectCount === 'number' ? meta.redirectCount : 0) + 1,
  });
  appendLedger(ledgerPath, { t: now, ts_ms: nowMs, k: 'eg:redirect', repo, sym: true }, now);

  note({ action: 'redirect', reason: 'symbol' });
  const reason = `engram already indexed \`${term}\`:\n${hits.join('\n')}\nUse mcp__engram__context/callers/search (load via ToolSearch if deferred) or \`eg context <sym> --body\`; retry Bash/Grep immediately if you need raw text or comments.`;
  return {
    hookSpecificOutput: {
      hookEventName: 'PreToolUse',
      permissionDecision: 'deny',
      permissionDecisionReason: reason,
    },
  };
}

function handlePostToolUse(payload, host, metaPath, ledgerPath, now, nowMs) {
  const toolName = typeof payload.tool_name === 'string' ? payload.tool_name : '';
  const toolInput = payload.tool_input;
  const command = toolName === 'Bash' ? extractCommand(toolInput) : undefined;
  const kind = classifyTool({ tool: toolName, command });
  const arm = resolveSteerArm();
  const isPhaseArm = arm === 'A2' || arm === 'A3' || arm === 'A4' || arm === 'A5';
  const meta = readJson(metaPath, {});
  const repo = meta.repo || findGitRoot(payload.cwd);

  let needReuse = Array.isArray(meta.editedFilesSinceReuse) ? [...meta.editedFilesSinceReuse] : [];
  let needImpact = Array.isArray(meta.editedFilesSinceImpact) ? [...meta.editedFilesSinceImpact] : [];
  let needMem = Array.isArray(meta.editedFilesSinceMemCheck) ? [...meta.editedFilesSinceMemCheck] : [];
  let remindedKeys = Array.isArray(meta.staleMemRemindedKeys) ? [...meta.staleMemRemindedKeys] : [];
  let editSeq = typeof meta.editSeq === 'number' ? meta.editSeq : 0;
  let nonEditSinceLastEdit = typeof meta.nonEditSinceLastEdit === 'number' ? meta.nonEditSinceLastEdit : 0;
  let lastDiscoveryHint = typeof meta.lastDiscoveryHint === 'number' ? meta.lastDiscoveryHint : 0;
  let lastPostEditRemindedSeq = typeof meta.lastPostEditRemindedSeq === 'number' ? meta.lastPostEditRemindedSeq : 0;
  let lastWriteHint = typeof meta.lastWriteHint === 'number' ? meta.lastWriteHint : 0;
  let metaDirty = meta.steerArm !== arm || meta.repo !== repo;
  let inlineTerms = meta.inlineTerms;
  let hint = '';
  let why = '';
  const lookupRepo = toolName === 'Bash' ? searchRepo(command, payload.cwd, repo) : repo;
  const lookup = toolName === 'Bash' ? findSymbolLookup(command, lookupRepo) : { eligible: false, terms: [] };
  if (lookup.eligible) note({ repo: lookupRepo, indexed: hasEngramIndex(lookupRepo) });
  note({ kind: kind || '', nav_eligible: lookup.eligible || (toolName === 'Grep' && Boolean(extractGrepSymbolTerm(toolInput, repo).term)) });

  if (!kind) {
    let lastLoopHint = typeof meta.lastLoopHint === 'number' ? meta.lastLoopHint : 0;
    if (isPhaseArm && hasEngramIndex(repo) && (needReuse.length > 0 || needImpact.length > 0 || needMem.length > 0)) {
      nonEditSinceLastEdit += 1;
      metaDirty = true;
      if (lastPostEditRemindedSeq !== editSeq && (isVerifyCommand(command) || nonEditSinceLastEdit >= tuning.post_edit_calls)) {
        const hintParts = [];
        if (needReuse.length > 0 || needImpact.length > 0) {
          hintParts.push(buildPostEditHint(host, repo, needReuse, needImpact));
        }
        if (needMem.length > 0 && hasMemoryDb(repo)) {
          const staleCards = queryStaleNotesForFiles(repo, needMem, remindedKeys, 3);
          if (staleCards.length > 0) {
            hintParts.push(buildStaleMemHint(staleCards, 'edited', repo));
            for (const c of staleCards) remindedKeys = pushUniqueCapped(remindedKeys, c.key, MEM_STALE_KEYS_CAP);
          }
          needMem = [];
        }
        hint = hintParts.join('\n\n');
        why = 'post_edit';
        lastPostEditRemindedSeq = editSeq;
      }
    }
    if (arm === 'A5' && typeof command === 'string' && isVerifyCommand(command)) {
      const resp = payload.tool_response;
      const exitCode = typeof resp?.exit_code === 'number' ? resp.exit_code : typeof resp?.exitCode === 'number' ? resp.exitCode : undefined;
      const hasIsError = typeof resp?.is_error === 'boolean';
      if (exitCode !== undefined || hasIsError) {
        const ok = !resp?.is_error && (exitCode === undefined || exitCode === 0);
        const rawErr = ok ? '' : (resp?.stderr || resp?.output || resp?.content || '');
        const errSig = ok ? '' : normalizeErrorSignature(rawErr, exitCode);
        const cmdHash = createHash('sha256').update(command.trim().toLowerCase().replace(/\s+/g, ' ')).digest('hex').slice(0, 12);
        const errHash = errSig ? createHash('sha256').update(errSig).digest('hex').slice(0, 12) : '';
        const vEntry = {
          t: now,
          ts_ms: nowMs,
          k: 'verify',
          ...(repo ? { repo } : {}),
          cmd: cmdHash,
          ...(errHash ? { err: errHash } : {}),
          ok,
        };
        const recent = readLedgerTail(ledgerPath, now - 300);
        appendLedger(ledgerPath, vEntry, now);
        if (!ok && now - lastLoopHint >= LOOP_QUIET_SECS) {
          const loop = detectVerifyLoop([...recent, vEntry], 300, now);
          if (loop) {
            const lg = verifyLoopHint(loop, repo);
            hint = hint ? `${hint}\n${lg}` : lg;
            why = 'verify_loop';
            lastLoopHint = now;
            metaDirty = true;
          }
        }
      }
    }
    if (metaDirty) {
      writeJsonAtomic(metaPath, {
        ...meta,
        repo,
        host,
        steerArm: arm,
        nonEditSinceLastEdit,
        lastPostEditRemindedSeq,
        lastLoopHint,
        editedFilesSinceMemCheck: needMem,
        staleMemRemindedKeys: remindedKeys,
      });
    }
    return postHint(hint, why);
  }

  const editTargets = kind !== 'edit' ? [] : toolName === 'Bash' ? shellEditFiles(command, payload.cwd) : extractEditTargets(toolName, toolInput);
  const codeTargets = editTargets.filter((p) => isCheckableEdit(p, payload.cwd, repo));
  const code =
    kind === 'discover'
      ? lookup.eligible || isRepoDiscovery(command, repo)
      : kind === 'edit'
        ? editTargets.length === 0 || codeTargets.length > 0
        : undefined;
  const entry = {
    t: now,
    ts_ms: nowMs,
    k: kind,
    ...(repo ? { repo } : {}),
    ...(payload.agent_id ? { sub: true } : {}),
    ...(code !== undefined ? { code } : {}),
    ...(kind === 'discover' ? { sym: Boolean(code) && isCodeLookup(command) } : {}),
  };
  const shellKinds = toolName === 'Bash' && typeof command === 'string' ? classifyShellAll(command) : [];
  const allEgKinds = new Set(shellKinds.filter((k) => k.startsWith('eg:')));
  if (kind.startsWith('eg:')) allEgKinds.add(kind);
  note({ ...(code !== undefined ? { code } : {}), ...(allEgKinds.size > 1 ? { kinds: [...allEgKinds] } : {}) });
  const recent = readLedgerTail(ledgerPath, now - LEDGER_KEEP_SECS);

  const toolResp = payload.tool_response;
  const toolFailed = Boolean(
    payload.error ||
    toolResp?.is_error === true ||
    (typeof toolResp?.exit_code === 'number' && toolResp.exit_code !== 0) ||
    (typeof toolResp?.exitCode === 'number' && toolResp.exitCode !== 0),
  );

  if (isPhaseArm && !toolFailed) {
    if (kind === 'edit' && code !== false) {
      for (const p of codeTargets.length > 0 ? codeTargets : ['edited-file']) {
        const rel = normalizeRepoRel(p, repo) || p;
        needReuse = pushUniqueCapped(needReuse, rel);
        needImpact = pushUniqueCapped(needImpact, rel);
        needMem = pushUniqueCapped(needMem, rel);
      }
      editSeq += 1;
      nonEditSinceLastEdit = 0;
      metaDirty = true;
    } else {
      if (allEgKinds.has('eg:reuse')) {
        if (needReuse.length > 0) {
          needReuse = [];
          metaDirty = true;
        }
        if (writeHintAfter([...recent, entry], lastWriteHint)) {
          hint = WRITE_HINT;
          why = 'mem_write';
          lastWriteHint = now;
          metaDirty = true;
        }
      }
      if (allEgKinds.has('eg:impact') && needImpact.length > 0) {
        needImpact = [];
        metaDirty = true;
      }
      if ([...MEM_CLEAR_TOOLS].some((k) => allEgKinds.has(k)) && needMem.length > 0) {
        needMem = [];
        metaDirty = true;
      }
      if (
        !allEgKinds.has('eg:reuse') &&
        !allEgKinds.has('eg:impact') &&
        (needReuse.length > 0 || needImpact.length > 0 || needMem.length > 0)
      ) {
        nonEditSinceLastEdit += 1;
        metaDirty = true;
      }
    }

    if (!hint && (arm === 'A4' || arm === 'A5') && allEgKinds.size === 0) {
      const inline = inlineHits(meta, lookupRepo, lookup, recent, now);
      if (inline) {
        inlineTerms = inline.shown;
        metaDirty = true;
        hint = inline.text;
        why = hint ? 'inline_hits' : 'probe_miss';
        if (hint) lastDiscoveryHint = now;
      }
    }

    if (!hint && kind === 'discover' && code !== false && hasEngramIndex(lookupRepo)) {
      const lastDisc = recent.length > 0 ? recent[recent.length - 1] : null;
      const consecutiveSym = Boolean(entry.sym) && lastDisc?.k === 'discover' && Boolean(lastDisc?.sym);
      if (hintAfter(recent, lastDiscoveryHint, now, command) || (consecutiveSym && now - lastDiscoveryHint >= tuning.discovery_quiet_secs)) {
        hint = `engram: use \`mcp__engram__search\` (terms, root="${lookupRepo}"), \`callers\`, or \`context\` for path:line + caller counts before Bash/Grep.`;
        why = 'discovery';
        lastDiscoveryHint = now;
        metaDirty = true;
      }
    }

    if (
      !hint &&
      kind !== 'edit' &&
      hasEngramIndex(repo) &&
      (needReuse.length > 0 || needImpact.length > 0 || needMem.length > 0) &&
      lastPostEditRemindedSeq !== editSeq &&
      (isVerifyCommand(command) || nonEditSinceLastEdit >= tuning.post_edit_calls)
    ) {
      const hintParts = [];
      if (needReuse.length > 0 || needImpact.length > 0) {
        hintParts.push(buildPostEditHint(host, repo, needReuse, needImpact));
      }
      if (needMem.length > 0 && hasMemoryDb(repo)) {
        const staleCards = queryStaleNotesForFiles(repo, needMem, remindedKeys, 3);
        if (staleCards.length > 0) {
          hintParts.push(buildStaleMemHint(staleCards, 'edited', repo));
          for (const c of staleCards) remindedKeys = pushUniqueCapped(remindedKeys, c.key, MEM_STALE_KEYS_CAP);
        }
        needMem = [];
      }
      hint = hintParts.join('\n\n');
      why = 'post_edit';
      lastPostEditRemindedSeq = editSeq;
      metaDirty = true;
    }
  }

  if (metaDirty) {
    writeJsonAtomic(metaPath, {
      ...meta,
      repo,
      host,
      steerArm: arm,
      startedAt: meta.startedAt || now,
      inlineTerms,
      lastDiscoveryHint,
      lastWriteHint,
      lastPostEditRemindedSeq,
      editedFilesSinceReuse: needReuse,
      editedFilesSinceImpact: needImpact,
      editedFilesSinceMemCheck: needMem,
      staleMemRemindedKeys: remindedKeys,
      editSeq,
      nonEditSinceLastEdit,
    });
  }
  appendLedger(ledgerPath, entry, now);
  for (const extraKind of shellKinds.filter((k) => k.startsWith('eg:') && k !== kind)) {
    appendLedger(ledgerPath, { t: now, ts_ms: nowMs, k: extraKind, ...(repo ? { repo } : {}), ...(payload.agent_id ? { sub: true } : {}) }, now);
  }
  return postHint(hint, why);
}

function postHint(hint, why) {
  note({ action: hint ? 'hint' : 'none', reason: why });
  return hint ? hookContext('PostToolUse', hint) : {};
}

function handleStop(payload, host, metaPath) {
  const arm = resolveSteerArm();
  if (arm !== 'A3' && arm !== 'A4' && arm !== 'A5') return {};
  if (payload?.stop_hook_active === true) return {};

  const meta = readJson(metaPath, {});
  const repo = meta.repo || findGitRoot(payload.cwd);
  if (!hasEngramIndex(repo)) return {};

  const needReuse = Array.isArray(meta.editedFilesSinceReuse) ? meta.editedFilesSinceReuse : [];
  const needImpact = Array.isArray(meta.editedFilesSinceImpact) ? meta.editedFilesSinceImpact : [];
  if (needReuse.length === 0 && needImpact.length === 0) return {};

  const editSeq = typeof meta.editSeq === 'number' ? meta.editSeq : 0;
  if (meta.lastStopGateEditSeq === editSeq) return {};

  const needMem = Array.isArray(meta.editedFilesSinceMemCheck) ? meta.editedFilesSinceMemCheck : [];
  let remindedKeys = Array.isArray(meta.staleMemRemindedKeys) ? [...meta.staleMemRemindedKeys] : [];
  let reason = buildPostEditHint(host, repo, needReuse, needImpact);
  let nextNeedMem = needMem;
  if (needMem.length > 0 && hasMemoryDb(repo)) {
    const staleCards = queryStaleNotesForFiles(repo, needMem, remindedKeys, 3);
    if (staleCards.length > 0) {
      reason = `${reason}\n\n${buildStaleMemHint(staleCards, 'edited', repo)}`;
      for (const c of staleCards) remindedKeys = pushUniqueCapped(remindedKeys, c.key, MEM_STALE_KEYS_CAP);
    }
    nextNeedMem = [];
  }

  writeJsonAtomic(metaPath, {
    ...meta,
    repo,
    host,
    steerArm: arm,
    editedFilesSinceMemCheck: nextNeedMem,
    staleMemRemindedKeys: remindedKeys,
    lastStopGateEditSeq: editSeq,
    stopGateCount: (typeof meta.stopGateCount === 'number' ? meta.stopGateCount : 0) + 1,
  });
  note({ action: 'stop_gate', reason: 'post_edit' });
  return {
    decision: 'block',
    reason,
  };
}

export function handleHook(payload, host = 'claude', nowMs = Date.now()) {
  if (!payload || typeof payload !== 'object') return {};
  const resolvedHost = host === 'codex' ? 'codex' : 'claude';
  const sessionId = safeId(payload.session_id || payload.conversation_id || 'default');
  const hostDir = join(globalEnDir(), 'hook-state', resolvedHost);
  const sessDir = join(hostDir, sessionId);
  mkdirSync(sessDir, { recursive: true });
  const now = Math.floor(nowMs / 1000);
  const event = payload.hook_event_name;
  tuning = loadTuning();
  const metaPath = join(sessDir, 'meta.json');
  const ledgerPath = join(sessDir, 'ledger.jsonl');
  const repo = readJson(metaPath, {}).repo || findGitRoot(payload.cwd);
  startTrace({ repo, indexed: hasEngramIndex(repo), tuning_rev: tuning.rev });

  if (event === 'SessionStart') {
    pruneOldSessions(hostDir, nowMs);
    return handleSessionStart(payload, resolvedHost, metaPath, now);
  }
  if (event === 'UserPromptSubmit') return handleUserPromptSubmit(payload, resolvedHost, metaPath, now);
  if (event === 'PreToolUse') return handlePreToolUse(payload, resolvedHost, metaPath, ledgerPath, now, nowMs);
  if (event === 'PostToolUse') return handlePostToolUse(payload, resolvedHost, metaPath, ledgerPath, now, nowMs);
  if (event === 'PostToolUseFailure') {
    const failed = { ...payload, error: payload.error || 'failed' };
    const out = handlePostToolUse(failed, resolvedHost, metaPath, ledgerPath, now, nowMs);
    if (out.hookSpecificOutput) out.hookSpecificOutput.hookEventName = event;
    note({ failed: true });
    return out;
  }
  if (event === 'SubagentStart') return handleSubagentStart(payload, metaPath);
  if (event === 'Stop') return handleStop(payload, resolvedHost, metaPath);
  return {};
}

function parseHostArg(argv) {
  const idx = argv.indexOf('--host');
  if (idx >= 0 && argv[idx + 1] === 'codex') return 'codex';
  return 'claude';
}

function main() {
  const host = parseHostArg(process.argv.slice(2));
  let payload = {};
  let out = {};
  startTrace({});
  try {
    const raw = readFileSync(0, 'utf8');
    payload = raw.trim() ? JSON.parse(raw) : {};
    out = handleHook(payload, host);
  } catch (err) {
    // Name and code only: messages can quote user input.
    note({ action: 'error', reason: 'exception', err: [err?.name, err?.code].filter(Boolean).join(':') });
  }
  process.stdout.write(`${JSON.stringify(out)}\n`);
  // `performance.now()` counts from process start, so Node startup is included.
  writeEvent(payload, host, Date.now(), performance.now());
}

function isDirectInvocation() {
  if (!process.argv[1]) return false;
  try {
    return import.meta.url === pathToFileURL(realpathSync(resolve(process.argv[1]))).href;
  } catch {
    return import.meta.url === pathToFileURL(resolve(process.argv[1])).href;
  }
}

if (isDirectInvocation()) {
  main();
}
