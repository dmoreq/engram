// Decision log and tuning for the headless steering hook.
// Every write is confined to <ENGRAM_GLOBAL_DIR || ~/.engram>/monitor/ and fails open.
// Command text, prompts, and tool output are never stored.

import { createHash } from 'node:crypto';
import { appendFileSync, mkdirSync, readFileSync, renameSync, statSync, writeFileSync } from 'node:fs';
import { homedir } from 'node:os';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';

export const EVENTS_MAX_BYTES = 5 * 1024 * 1024;
export const HOOK_FILES = [
  'steer-hook.mjs',
  'telemetry.mjs',
  'monitor.mjs',
  'shared/hook-core.mjs',
  'shared/ledger.mjs',
  'shared/steer.mjs',
];

/** key: [default, min, max]. Out-of-range or non-integer values fall back to the default. */
export const TUNING_SPEC = {
  redirect_max_per_10m: [3, 0, 10],
  redirect_term_quiet_secs: [300, 60, 3600],
  recent_nav_secs: [60, 0, 600],
  discovery_quiet_secs: [60, 30, 1800],
  inline_max_per_10m: [4, 0, 20],
  inline_max_terms: [2, 1, 4],
  post_edit_calls: [2, 1, 10],
  subagent_card: [1, 0, 1],
};

export function globalEngramDir() {
  return process.env.ENGRAM_GLOBAL_DIR || join(homedir(), '.engram');
}

export function monitorDir() {
  return join(globalEngramDir(), 'monitor');
}

export function validTuning(key, value) {
  const spec = TUNING_SPEC[key];
  return Boolean(spec) && Number.isInteger(value) && value >= spec[1] && value <= spec[2];
}

export function loadTuning() {
  const tuning = { rev: 0 };
  for (const [key, spec] of Object.entries(TUNING_SPEC)) tuning[key] = spec[0];
  try {
    const raw = JSON.parse(readFileSync(join(monitorDir(), 'tuning.json'), 'utf8'));
    if (Number.isInteger(raw?.rev) && raw.rev >= 0) tuning.rev = raw.rev;
    for (const key of Object.keys(TUNING_SPEC)) if (validTuning(key, raw?.[key])) tuning[key] = raw[key];
  } catch {}
  return tuning;
}

/** Write a private file atomically inside the monitor directory. */
export function writeMonitorFile(name, text) {
  const dir = monitorDir();
  mkdirSync(dir, { recursive: true, mode: 0o700 });
  const tmp = join(dir, `${name}.tmp.${process.pid}`);
  writeFileSync(tmp, text, { mode: 0o600 });
  renameSync(tmp, join(dir, name));
}

export function appendMonitorLine(name, record) {
  const dir = monitorDir();
  mkdirSync(dir, { recursive: true, mode: 0o700 });
  appendFileSync(join(dir, name), `${JSON.stringify(record)}\n`, { mode: 0o600 });
}

export function bundleHash(dir) {
  const hash = createHash('sha256');
  for (const file of HOOK_FILES) hash.update(`${file}\0`).update(readFileSync(join(dir, file)));
  return hash.digest('hex').slice(0, 12);
}

/** Deployed bundles carry their hash in `bundle.json`; a source checkout reports `dev`. */
function currentBundle() {
  try {
    return JSON.parse(readFileSync(join(dirname(fileURLToPath(import.meta.url)), 'bundle.json'), 'utf8')).hash || 'dev';
  } catch {
    return 'dev';
  }
}

let trace = {};

export function startTrace(fields) {
  trace = { action: 'none', reason: '', ...fields };
}

export function note(fields) {
  Object.assign(trace, fields);
}

function tag(value, max = 96) {
  return typeof value === 'string' ? value.slice(0, max) : '';
}

/** Append the traced decision for one hook invocation. */
export function writeEvent(payload, host, nowMs, hookMs) {
  try {
    const path = join(monitorDir(), 'events.jsonl');
    try {
      if (statSync(path).size > EVENTS_MAX_BYTES) renameSync(path, `${path}.1`);
    } catch {}
    const { action, reason, ...extra } = trace;
    appendMonitorLine('events.jsonl', {
      v: 1,
      ts_ms: nowMs,
      host,
      session: tag(payload?.session_id || payload?.conversation_id),
      agent_id: tag(payload?.agent_id),
      agent_type: tag(payload?.agent_type),
      event: tag(payload?.hook_event_name),
      tool: tag(payload?.tool_name),
      action,
      reason,
      ...extra,
      hook_ms: Math.round(hookMs),
      bundle: currentBundle(),
    });
  } catch {}
}
