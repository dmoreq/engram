#!/usr/bin/env node
// Install the headless steering hook bundle into <ENGRAM_GLOBAL_DIR || ~/.engram>/hooks.
// The staged copy must pass a smoke test before it goes live; the previous bundle
// is kept under backups/monitor/ and restored when the live copy fails.
//
//   deploy-hooks.mjs [--register claude,codex]

import { spawnSync } from 'node:child_process';
import { copyFileSync, cpSync, existsSync, mkdirSync, mkdtempSync, readFileSync, renameSync, rmSync, writeFileSync } from 'node:fs';
import { homedir, tmpdir } from 'node:os';
import { dirname, join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';

const source = process.env.EG_HOOK_SOURCE || resolve(dirname(fileURLToPath(import.meta.url)), '..', 'integrations', 'hooks');
const { HOOK_FILES, bundleHash, globalEngramDir } = await import(join(resolve(dirname(fileURLToPath(import.meta.url)), '..'), 'integrations', 'hooks', 'telemetry.mjs'));

const TOOL_MATCHER = {
  claude: 'Bash|Grep|Glob|Edit|Write|MultiEdit|NotebookEdit|mcp__engram__.*',
  codex: 'Bash|apply_patch|mcp__engram__.*',
};
const HOST_EVENTS = {
  claude: ['SessionStart', 'UserPromptSubmit', 'SubagentStart', 'PreToolUse', 'PostToolUse', 'PostToolUseFailure', 'Stop'],
  codex: ['SessionStart', 'UserPromptSubmit', 'PreToolUse', 'PostToolUse', 'Stop'],
};
const HOST_CONFIG = {
  claude: join(homedir(), '.claude', 'settings.json'),
  codex: join(homedir(), '.codex', 'hooks.json'),
};

/** Run real payloads through a bundle in a throwaway state dir; return the failure, or '' when healthy. */
function smoke(dir) {
  const state = mkdtempSync(join(tmpdir(), 'eg-hook-smoke-'));
  const repo = join(state, 'repo');
  mkdirSync(join(repo, '.git'), { recursive: true });
  const base = { session_id: 'smoke', cwd: repo };
  const payloads = [
    { ...base, hook_event_name: 'SessionStart' },
    { ...base, hook_event_name: 'SubagentStart', agent_id: 'a1', agent_type: 'general-purpose' },
    { ...base, hook_event_name: 'PreToolUse', tool_name: 'Bash', tool_input: { command: 'rg some_symbol src' } },
    { ...base, hook_event_name: 'PostToolUse', tool_name: 'Bash', tool_input: { command: 'ls; rg some_symbol src' }, tool_response: { stdout: '' } },
    { ...base, hook_event_name: 'PostToolUseFailure', tool_name: 'Bash', tool_input: { command: 'cargo test' }, error: 'exit 1' },
    { ...base, hook_event_name: 'Stop' },
  ];
  try {
    for (const payload of payloads) {
      const res = spawnSync(process.execPath, [join(dir, 'steer-hook.mjs'), '--host', 'claude'], {
        input: JSON.stringify(payload), encoding: 'utf8', timeout: 10_000, env: { ...process.env, ENGRAM_GLOBAL_DIR: state },
      });
      if (res.status !== 0) return `${payload.hook_event_name}: exit ${res.status} ${res.stderr.split('\n').find((l) => /Error/.test(l)) || ''}`;
      JSON.parse(res.stdout);
    }
    const events = readFileSync(join(state, 'monitor', 'events.jsonl'), 'utf8').trim().split('\n').map((l) => JSON.parse(l));
    if (events.length !== payloads.length) return `logged ${events.length} of ${payloads.length} events`;
    const bad = events.find((e) => e.action === 'error');
    return bad ? `${bad.event}: ${bad.err}` : '';
  } catch (err) {
    return err.message;
  } finally {
    rmSync(state, { recursive: true, force: true });
  }
}

function deploy() {
  const global = globalEngramDir();
  const live = join(global, 'hooks');
  const staged = join(global, `hooks.staged.${process.pid}`);
  mkdirSync(join(staged, 'shared'), { recursive: true });
  try {
    for (const file of HOOK_FILES) copyFileSync(join(source, file), join(staged, file));
    const hash = bundleHash(staged);
    writeFileSync(join(staged, 'bundle.json'), `${JSON.stringify({ hash, source, deployed_at: new Date().toISOString() })}\n`);
    const failure = smoke(staged);
    if (failure) throw new Error(`staged bundle failed the smoke test, live hooks unchanged: ${failure}`);

    let backup = '';
    if (existsSync(live)) {
      backup = join(global, 'backups', 'monitor', new Date().toISOString().replace(/[:.]/g, '-'), 'hooks');
      mkdirSync(dirname(backup), { recursive: true });
      renameSync(live, backup);
    }
    renameSync(staged, live);
    const liveFailure = smoke(live);
    if (liveFailure) {
      rmSync(live, { recursive: true, force: true });
      if (backup) cpSync(backup, live, { recursive: true });
      throw new Error(`live bundle failed the smoke test, previous hooks restored: ${liveFailure}`);
    }
    console.log(`deployed hooks ${hash} to ${live}${backup ? ` (backup: ${backup})` : ''}`);
  } finally {
    rmSync(staged, { recursive: true, force: true });
  }
  return join(live, 'steer-hook.mjs');
}

/** Replace only this hook's own entries; every other hook and setting is preserved. */
function register(host, hookPath) {
  const path = HOST_CONFIG[host];
  if (!path || !existsSync(dirname(path))) return;
  const before = existsSync(path) ? readFileSync(path, 'utf8') : '{}';
  const data = JSON.parse(before);
  data.hooks ||= {};
  for (const event of HOST_EVENTS[host]) {
    const others = (Array.isArray(data.hooks[event]) ? data.hooks[event] : []).flatMap((group) => {
      if (!Array.isArray(group?.hooks)) return [group];
      const kept = group.hooks.filter((h) => !String(h?.command ?? '').includes('steer-hook.mjs'));
      return kept.length > 0 ? [{ ...group, hooks: kept }] : [];
    });
    const matcher = /ToolUse/.test(event) ? TOOL_MATCHER[host] : '';
    data.hooks[event] = [...others, { matcher, hooks: [{ type: 'command', command: `node "${hookPath}" --host ${host}`, timeout: 5 }] }];
  }
  if (JSON.stringify(JSON.parse(before)) === JSON.stringify(data)) return;
  if (existsSync(path)) copyFileSync(path, `${path}.bak.${new Date().toISOString().replace(/\D/g, '').slice(0, 14)}`);
  const tmp = `${path}.tmp.${process.pid}`;
  writeFileSync(tmp, `${JSON.stringify(data, null, 2)}\n`);
  renameSync(tmp, path);
  console.log(`registered hooks for ${host} in ${path}`);
}

try {
  const hookPath = deploy();
  const at = process.argv.indexOf('--register');
  for (const host of at < 0 ? [] : (process.argv[at + 1] || '').split(',')) register(host, hookPath);
} catch (err) {
  console.error(`deploy-hooks: ${err.message}`);
  process.exit(1);
}
