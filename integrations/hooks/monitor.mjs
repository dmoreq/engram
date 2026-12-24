#!/usr/bin/env node
// Live view and periodic report of how Claude Code uses engram.
// Reads events.jsonl (hook decisions) and usage.log (eg results); zero network.
//
//   monitor.mjs follow
//   monitor.mjs report [--window 60m] [--json] [--record] [--include-self]
//   monitor.mjs tune <key>=<value> --why "<hypothesis>"
//   monitor.mjs decide '<json>'

import { spawnSync } from 'node:child_process';
import { closeSync, existsSync, openSync, readFileSync, readSync, realpathSync, statSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath, pathToFileURL } from 'node:url';
import {
  TUNING_SPEC,
  appendMonitorLine,
  bundleHash,
  globalEngramDir,
  loadTuning,
  monitorDir,
  validTuning,
  writeMonitorFile,
} from './telemetry.mjs';

const NAV_KINDS = new Set(['eg:search', 'eg:callers', 'eg:callees', 'eg:context', 'eg:symbols', 'eg:imports']);
const WINDOWS = [3600, 6 * 3600, 24 * 3600];
export const MIN_OPPORTUNITIES = 20;
const MIN_TOOL_CALLS = 10;
const STAGE_CYCLES = 24;
const ENGINE_EXITS = new Set([3, 5, 6]);
const TARGET = { stage1: 0.15, stage2: 0.3, loop: 0.9, usageErrors: 0.05, hookP95: 300, retry: 0.3 };

export function readLines(path) {
  let raw = '';
  try {
    raw = readFileSync(path, 'utf8');
  } catch {
    return [];
  }
  const rows = [];
  for (const line of raw.split('\n')) {
    if (!line) continue;
    try {
      rows.push(JSON.parse(line));
    } catch {}
  }
  return rows;
}

function countBy(rows, key) {
  const out = {};
  for (const row of rows) {
    const k = key(row);
    if (k) out[k] = (out[k] || 0) + 1;
  }
  return Object.fromEntries(Object.entries(out).sort((a, b) => b[1] - a[1]));
}

function p95(values) {
  if (values.length === 0) return null;
  const sorted = [...values].sort((a, b) => a - b);
  return sorted[Math.min(sorted.length - 1, Math.ceil(sorted.length * 0.95) - 1)];
}

const ratio = (num, den) => (den === 0 ? null : Math.round((num / den) * 1000) / 1000);
const isPost = (e) => e.event === 'PostToolUse' || e.event === 'PostToolUseFailure';
const egKinds = (e) => e.kinds || (e.kind?.startsWith('eg:') ? [e.kind] : []);
const isNav = (e) => egKinds(e).some((k) => NAV_KINDS.has(k));

/** Share of answerable symbol lookups that went to engram. A command that used both counts as engram. */
function adoption(events) {
  const post = events.filter((e) => isPost(e) && e.indexed);
  const eg = post.filter(isNav).length;
  const shell = post.filter((e) => e.nav_eligible && !isNav(e)).length;
  return { eg, shell, rate: ratio(eg, eg + shell) };
}

/** Finished edit sessions (a Stop after the last code edit) that ran both reuse and impact after the first edit. */
function editLoop(events) {
  const sessions = new Map();
  for (const e of events) {
    if (!e.indexed) continue;
    const s = sessions.get(e.session) || { edits: 0, reuse: false, impact: false, stopped: false };
    if (e.event === 'PostToolUse' && e.kind === 'edit' && e.code) {
      s.edits += 1;
      s.stopped = false;
    } else if (s.edits > 0) {
      if (e.event === 'PostToolUse' && egKinds(e).includes('eg:reuse')) s.reuse = true;
      if (e.event === 'PostToolUse' && egKinds(e).includes('eg:impact')) s.impact = true;
      if (e.event === 'Stop') s.stopped = true;
    }
    sessions.set(e.session, s);
  }
  const finished = [...sessions.values()].filter((s) => s.edits > 0 && s.stopped);
  const done = finished.filter((s) => s.reuse && s.impact).length;
  return { done, sessions: finished.length, rate: ratio(done, finished.length) };
}

function toolHealth(usage) {
  const tools = {};
  for (const u of usage) {
    const t = (tools[u.tool] ||= { calls: 0, engine_errors: 0, usage_errors: 0, latency: [] });
    t.calls += 1;
    if (ENGINE_EXITS.has(u.exit_code)) t.engine_errors += 1;
    if (u.exit_code === 2) t.usage_errors += 1;
    if (typeof u.latency_us === 'number') t.latency.push(u.latency_us / 1000);
  }
  for (const t of Object.values(tools)) {
    t.p95_ms = t.latency.length ? Math.round(p95(t.latency)) : null;
    delete t.latency;
  }
  return tools;
}

/** The target rises once enough consecutive cycles with fresh data met the first stage. */
export function navTarget(cycles) {
  let streak = 0;
  for (const c of cycles) {
    if (c.target_nav === TARGET.stage2) return TARGET.stage2;
    if (!c.sufficient || !c.fresh_opportunities) continue;
    streak = c.kpi?.nav?.rate >= TARGET.stage1 ? streak + 1 : 0;
    if (streak >= STAGE_CYCLES) return TARGET.stage2;
  }
  return TARGET.stage1;
}

function findViolations(kpi, tools, target, sufficient) {
  const out = [];
  const add = (severity, id, value, limit) => out.push({ severity, id, value, limit });
  if (kpi.hook_errors > 0) add(1, 'hook_errors', kpi.hook_errors, 0);
  for (const [name, t] of Object.entries(tools)) {
    if (t.engine_errors > 0) add(1, `engine_errors:${name}`, t.engine_errors, 0);
    const rate = ratio(t.usage_errors, t.calls);
    if (t.calls >= MIN_TOOL_CALLS && rate > TARGET.usageErrors) add(3, `usage_errors:${name}`, rate, TARGET.usageErrors);
  }
  if (kpi.hook_p95_ms > TARGET.hookP95) add(2, 'hook_latency', kpi.hook_p95_ms, TARGET.hookP95);
  if (kpi.redirects >= 5 && kpi.redirect_retry_rate > TARGET.retry) add(2, 'redirect_retry', kpi.redirect_retry_rate, TARGET.retry);
  if (sufficient && kpi.nav.rate < target) add(2, 'nav_adoption', kpi.nav.rate, target);
  if (kpi.nav_subagent.eg + kpi.nav_subagent.shell >= MIN_OPPORTUNITIES && kpi.nav_subagent.rate < target) {
    add(2, 'nav_adoption_subagent', kpi.nav_subagent.rate, target);
  }
  if (kpi.edit_loop.sessions >= 3 && kpi.edit_loop.rate < TARGET.loop) add(2, 'edit_loop', kpi.edit_loop.rate, TARGET.loop);
  return out.sort((a, b) => a.severity - b.severity);
}

/** Pure report over already-loaded rows. The window widens until it holds enough lookups to judge. */
export function buildReport({ events, usage, cycles = [], now, windowSecs = WINDOWS[0], excludeSessions = [] }) {
  const excluded = new Set(excludeSessions);
  const own = events.filter((e) => e.host === 'claude' && !excluded.has(e.session));
  const since = (secs) => own.filter((e) => e.ts_ms >= (now - secs) * 1000);
  const candidates = [windowSecs, ...WINDOWS.filter((w) => w > windowSecs)];
  let used = windowSecs;
  let rows = [];
  for (used of candidates) {
    rows = since(used);
    const { eg, shell } = adoption(rows);
    if (eg + shell >= MIN_OPPORTUNITIES) break;
  }
  const nav = adoption(rows);
  const sufficient = nav.eg + nav.shell >= MIN_OPPORTUNITIES;
  const fresh = adoption(since(windowSecs));
  const redirects = rows.filter((e) => e.action === 'redirect').length;
  const retries = rows.filter((e) => e.event === 'PreToolUse' && e.reason === 'retry').length;
  const inWindow = usage.filter((u) => u.ts >= now - used);
  const tools = toolHealth(inWindow.filter((u) => u.agent === 'claude-code' && !excluded.has(u.session)));
  const kpi = {
    nav,
    nav_main: adoption(rows.filter((e) => !e.agent_id)),
    nav_subagent: adoption(rows.filter((e) => e.agent_id)),
    edit_loop: editLoop(rows),
    hook_errors: rows.filter((e) => e.action === 'error').length,
    hook_p95_ms: p95(rows.map((e) => e.hook_ms).filter(Number.isFinite)),
    redirects,
    redirect_retry_rate: ratio(retries, redirects),
  };
  const target = navTarget(cycles);
  const variants = {};
  for (const e of rows) (variants[`${e.bundle}/r${e.tuning_rev ?? 0}`] ||= []).push(e);
  return {
    v: 1,
    ts: now,
    window_secs: used,
    sufficient,
    fresh_opportunities: fresh.eg + fresh.shell,
    sessions: new Set(rows.map((e) => e.session)).size,
    events: rows.length,
    target_nav: target,
    kpi,
    violations: findViolations(kpi, tools, target, sufficient),
    actions: countBy(rows, (e) => (e.action === 'none' ? '' : `${e.action}:${e.reason || e.event}`)),
    skipped_eligible: countBy(rows.filter((e) => e.event === 'PreToolUse' && e.nav_eligible && e.action === 'none'), (e) => e.reason),
    unindexed_eligible: rows.filter((e) => isPost(e) && !e.indexed && e.nav_eligible).length,
    variants: Object.fromEntries(Object.entries(variants).map(([k, v]) => [k, adoption(v)])),
    tools,
    engine_errors_all_agents: countBy(inWindow.filter((u) => ENGINE_EXITS.has(u.exit_code)), (u) => `${u.agent}:${u.tool}:${u.exit_code}`),
  };
}

/** Compare the deployed hook bundle and `eg` binary with the checkout they came from. */
function deployDrift() {
  const here = dirname(realpathSync(fileURLToPath(import.meta.url)));
  let deployed = {};
  try {
    deployed = JSON.parse(readFileSync(join(globalEngramDir(), 'hooks', 'bundle.json'), 'utf8'));
  } catch {}
  const source = existsSync(join(here, 'bundle.json')) ? deployed.source : here;
  const out = { deployed_hash: deployed.hash || null, source_hash: null, eg_version: null, source_version: null };
  try {
    out.source_hash = bundleHash(source);
    out.source_version = readFileSync(join(source, '..', '..', 'Cargo.toml'), 'utf8').match(/^version = "([^"]+)"/m)?.[1] ?? null;
  } catch {}
  const eg = spawnSync(process.env.EG_BIN || 'eg', ['--version'], { encoding: 'utf8', timeout: 3000 });
  out.eg_version = eg.stdout?.trim().split(/\s+/)[1] ?? null;
  out.hook_drift = out.source_hash !== null && out.deployed_hash !== out.source_hash;
  out.eg_drift = out.source_version !== null && out.eg_version !== out.source_version;
  return out;
}

function loadAll() {
  const dir = monitorDir();
  return {
    events: [...readLines(join(dir, 'events.jsonl.1')), ...readLines(join(dir, 'events.jsonl'))],
    usage: readLines(join(globalEngramDir(), 'usage.log')),
    cycles: readLines(join(dir, 'cycles.jsonl')),
    decisions: readLines(join(dir, 'decisions.jsonl')),
  };
}

function parseWindow(text) {
  const m = /^(\d+)([mh])$/.exec(text || '60m');
  if (!m) throw new Error(`invalid --window: ${text} (use 60m or 6h)`);
  return Number(m[1]) * (m[2] === 'h' ? 3600 : 60);
}

function flagValue(argv, name) {
  const at = argv.indexOf(name);
  return at < 0 ? undefined : argv[at + 1];
}

function renderText(r) {
  const pct = (x) => (x === null ? 'n/a' : `${Math.round(x * 100)}%`);
  const line = (label, k) => `${label}: ${pct(k.rate)} (engram ${k.eg}, rg/grep ${k.shell})`;
  return [
    `window ${r.window_secs / 60}m | sessions ${r.sessions} | events ${r.events} | ${r.sufficient ? 'enough data' : 'insufficient data'}`,
    `${line('navigation', r.kpi.nav)} | target ${pct(r.target_nav)}`,
    line('  main', r.kpi.nav_main),
    line('  subagent', r.kpi.nav_subagent),
    `edit loop: ${pct(r.kpi.edit_loop.rate)} (${r.kpi.edit_loop.done}/${r.kpi.edit_loop.sessions} sessions)`,
    `hook: errors ${r.kpi.hook_errors}, p95 ${r.kpi.hook_p95_ms ?? 'n/a'}ms | redirects ${r.kpi.redirects}, retried ${pct(r.kpi.redirect_retry_rate)}`,
    `actions: ${JSON.stringify(r.actions)}`,
    `eligible but not redirected: ${JSON.stringify(r.skipped_eligible)}`,
    `drift: ${JSON.stringify(r.drift)}`,
    `violations: ${r.violations.map((v) => `${v.id}=${v.value} (limit ${v.limit})`).join('; ') || 'none'}`,
    `pending decisions: ${r.pending.map((d) => d.id).join(', ') || 'none'}`,
  ].join('\n');
}

function report(argv) {
  const now = Math.floor(Date.now() / 1000);
  const { decisions, ...rows } = loadAll();
  const self = process.env.CLAUDE_CODE_SESSION_ID || '';
  // A resumed monitoring session gets a new id, so every session that recorded a cycle is excluded.
  const monitors = [self, ...rows.cycles.map((c) => c.monitor_session)].filter(Boolean);
  const excludeSessions = argv.includes('--include-self') ? [] : monitors;
  const r = buildReport({ ...rows, now, windowSecs: parseWindow(flagValue(argv, '--window')), excludeSessions });
  r.monitor_session = self;
  r.drift = deployDrift();
  const closed = new Set(decisions.filter((d) => d.verdict).map((d) => d.id));
  r.pending = decisions.filter((d) => !d.verdict && !closed.has(d.id));
  if (argv.includes('--record')) appendMonitorLine('cycles.jsonl', r);
  process.stdout.write(`${argv.includes('--json') ? JSON.stringify(r, null, 1) : renderText(r)}\n`);
}

function tune(argv) {
  const [key, text] = (argv[0] || '').split('=');
  const value = Number(text);
  if (!text || !validTuning(key, value)) throw new Error(`invalid tuning; allowed [default, min, max]: ${JSON.stringify(TUNING_SPEC)}`);
  const why = flagValue(argv, '--why');
  if (!why) throw new Error('tune needs --why "<hypothesis>"');
  const before = loadTuning();
  const next = { ...before, rev: before.rev + 1, [key]: value };
  writeMonitorFile('tuning.json', `${JSON.stringify(next, null, 1)}\n`);
  const decision = { id: `tune-r${next.rev}`, ts: Math.floor(Date.now() / 1000), change: `${key}: ${before[key]} -> ${value}`, why, rollback: `${key}=${before[key]}` };
  appendMonitorLine('decisions.jsonl', decision);
  process.stdout.write(`${JSON.stringify(decision)}\n`);
}

function decide(argv) {
  const d = JSON.parse(argv[0] || '{}');
  if (!d.id || !(d.verdict || (d.change && d.why && d.rollback))) {
    throw new Error('decide needs {"id","change","why","rollback"} or {"id","verdict":"keep|rollback|inconclusive"}');
  }
  appendMonitorLine('decisions.jsonl', { ts: Math.floor(Date.now() / 1000), ...d });
}

function formatLive(row) {
  const time = new Date(row.ts_ms ?? row.ts * 1000).toTimeString().slice(0, 8);
  const repo = (row.repo || '').split('/').pop();
  if (row.surface) return `${time} eg    ${repo} ${row.tool} exit=${row.exit_code} shown=${row.shown} ${Math.round(row.latency_us / 1000)}ms`;
  const who = row.agent_id ? `${row.session.slice(0, 8)}/${row.agent_type || 'sub'}` : row.session.slice(0, 8);
  const flags = [row.nav_eligible && 'eligible', row.err].filter(Boolean).join(' ');
  return `${time} hook  ${repo} ${who} ${row.event} ${row.tool} ${row.kind || ''} -> ${row.action}${row.reason ? `:${row.reason}` : ''} ${flags} ${row.hook_ms}ms`;
}

/** Read only bytes appended since the last call; restart at 0 after rotation. */
function tailer(path) {
  let at = existsSync(path) ? statSync(path).size : 0;
  let rest = '';
  return () => {
    if (!existsSync(path)) return [];
    const { size } = statSync(path);
    if (size < at) {
      at = 0;
      rest = '';
    }
    if (size === at) return [];
    const buf = Buffer.alloc(size - at);
    const fd = openSync(path, 'r');
    at += readSync(fd, buf, 0, buf.length, at);
    closeSync(fd);
    const lines = (rest + buf.toString('utf8')).split('\n');
    rest = lines.pop();
    return lines.filter(Boolean).flatMap((l) => {
      try {
        return [JSON.parse(l)];
      } catch {
        return [];
      }
    });
  };
}

function follow() {
  const events = tailer(join(monitorDir(), 'events.jsonl'));
  const usage = tailer(join(globalEngramDir(), 'usage.log'));
  process.stdout.write('following hook decisions and Claude Code eg calls (Ctrl-C to stop)\n');
  setInterval(() => {
    for (const row of [...events(), ...usage().filter((u) => u.agent === 'claude-code')]) process.stdout.write(`${formatLive(row)}\n`);
  }, 500);
}

function main() {
  const [command, ...argv] = process.argv.slice(2);
  const commands = { report, follow, tune, decide };
  if (!Object.hasOwn(commands, command || '')) {
    process.stderr.write('usage: monitor.mjs follow | report [--window 60m] [--json] [--record] [--include-self] | tune key=value --why "..." | decide \'<json>\'\n');
    process.exit(2);
  }
  try {
    commands[command](argv);
  } catch (err) {
    process.stderr.write(`monitor: ${err.message}\n`);
    process.exit(1);
  }
}

if (process.argv[1] && import.meta.url === pathToFileURL(realpathSync(process.argv[1])).href) main();
