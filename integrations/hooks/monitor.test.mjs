import { test } from 'node:test';
import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { chmodSync, cpSync, existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { findSymbolLookup } from './shared/ledger.mjs';

const here = dirname(fileURLToPath(import.meta.url));
const HOOK = join(here, 'steer-hook.mjs');
const DEPLOY = join(here, '..', '..', 'scripts', 'deploy-hooks.mjs');
const readLines = (path) => readFileSync(path, 'utf8').trim().split('\n').map((line) => JSON.parse(line));

function sandbox(t) {
  const root = mkdtempSync(join(tmpdir(), 'eg-monitor-'));
  const repo = join(root, 'repo');
  const global = join(root, 'global');
  mkdirSync(join(repo, '.git'), { recursive: true });
  mkdirSync(join(repo, '.engram'), { recursive: true });
  mkdirSync(global);
  writeFileSync(join(repo, '.engram', 'index.db'), 'fake');
  const eg = join(root, 'eg-stub');
  writeFileSync(eg, '#!/usr/bin/env bash\nterm="${@: -1}"\n[[ "$term" == load_* ]] && echo "src/a.py:3 function a.$term def $term() [2L] [callers=4]"\nexit 0\n');
  chmodSync(eg, 0o755);
  t.after(() => rmSync(root, { recursive: true, force: true }));
  const env = { ...process.env, ENGRAM_GLOBAL_DIR: global, EG_BIN: eg };
  delete env.ENGRAM_STEER_ARM;
  const hook = (payload) => {
    const res = spawnSync(process.execPath, [HOOK, '--host', 'claude'], {
      input: typeof payload === 'string' ? payload : JSON.stringify({ session_id: 's', cwd: repo, ...payload }), encoding: 'utf8', env,
    });
    assert.equal(res.status, 0, res.stderr);
    return JSON.parse(res.stdout);
  };
  const events = () => readLines(join(global, 'monitor', 'events.jsonl'));
  return { root, repo, global, env, hook, events };
}

const bash = (event, command, extra = {}) => ({ hook_event_name: event, tool_name: 'Bash', tool_input: { command }, ...extra });

test('findSymbolLookup accepts repository symbol searches inside chains and pipes', () => {
  const ok = [
    ['ls; rg -n "load_ids|read_ids" scripts/*.py | head', ['load_ids', 'read_ids']],
    ["rg -n 'class CandidateIndex' -A25 src | head", ['CandidateIndex']],
    ["grep -rn 'compute_x\\|get_y' --include=*.py . | grep -v venv", ['compute_x', 'get_y']],
    ['cd /r/sub && git grep -n "notify_all("', ['notify_all']],
    ['rg "Restorer\\(" /r/src', ['Restorer']],
  ];
  for (const [cmd, terms] of ok) assert.deepEqual(findSymbolLookup(cmd, '/r'), { eligible: true, reason: 'ok', terms }, cmd);
});

test('findSymbolLookup rejects text, docs, single files, other repositories, and heredoc bodies', () => {
  const no = [
    ['cargo test', 'no_search'],
    ['rg --files src', 'no_search'],
    ['cat <<EOF\nrg load_ids src\nEOF', 'no_search'],
    ['rg -n "failed to load|retry later" src', 'not_symbol'],
    ['rg -i grok src', 'not_symbol'],
    ['rg "case\\.tsv" src', 'not_symbol'],
    ['rg load_ids docs README.md', 'non_code'],
    ["rg load_ids -g '*.md'", 'non_code'],
    ['rg load_ids src/a.py', 'file_scope'],
    ['rg load_ids /other/src', 'out_of_repo'],
    ['cd /r2 && rg load_ids', 'out_of_repo'],
    ['cd ~/x; rg load_ids src', 'out_of_repo'],
  ];
  for (const [cmd, reason] of no) assert.deepEqual(findSymbolLookup(cmd, '/r'), { eligible: false, reason, terms: [] }, cmd);
});

test('chained search gets index hits once, logs the decision, and never logs command text', (t) => {
  const s = sandbox(t);
  const cmd = 'echo topsecretvalue; rg -n "load_ids" src | head';
  assert.deepEqual(s.hook(bash('PreToolUse', cmd)), {});
  const out = s.hook(bash('PostToolUse', cmd, { tool_response: { stdout: 'topsecretoutput' } }));
  assert.match(out.hookSpecificOutput.additionalContext, /src\/a\.py:3 .*\[callers=4\]/);
  assert.doesNotMatch(JSON.stringify(s.hook(bash('PostToolUse', cmd))), /src\/a\.py:3/);

  const [pre, post] = s.events();
  assert.deepEqual([pre.action, pre.reason, pre.nav_eligible], ['none', 'compound', true]);
  assert.deepEqual([post.action, post.reason, post.indexed, post.tuning_rev], ['hint', 'inline_hits', true, 0]);
  assert.ok(post.hook_ms > 0);
  assert.doesNotMatch(readFileSync(join(s.global, 'monitor', 'events.jsonl'), 'utf8'), /topsecret|load_ids/);
});

test('subagents get their own card and are attributed; failed tools are logged under their own event', (t) => {
  const s = sandbox(t);
  const card = s.hook({ hook_event_name: 'SubagentStart', agent_id: 'a1', agent_type: 'Explore' });
  assert.equal(card.hookSpecificOutput.hookEventName, 'SubagentStart');
  assert.match(card.hookSpecificOutput.additionalContext, /eg search/);
  assert.deepEqual(s.hook({ hook_event_name: 'SubagentStart', agent_id: 'a2', agent_type: 'web-fetch' }), {});
  s.hook(bash('PostToolUseFailure', 'rg load_ids src; false', { agent_id: 'a1', error: 'exit 1' }));
  const last = s.events().at(-1);
  assert.deepEqual([last.event, last.agent_id, last.failed, last.nav_eligible], ['PostToolUseFailure', 'a1', true, true]);
});

test('errors are logged without their message, and an unwritable log never breaks the hook', (t) => {
  const s = sandbox(t);
  assert.deepEqual(s.hook('{ not json topsecret'), {});
  const [e] = s.events();
  assert.deepEqual([e.action, e.err], ['error', 'SyntaxError']);
  assert.doesNotMatch(JSON.stringify(e), /topsecret/);
  rmSync(join(s.global, 'monitor'), { recursive: true });
  writeFileSync(join(s.global, 'monitor'), 'a file, not a directory');
  assert.match(s.hook({ hook_event_name: 'SessionStart' }).hookSpecificOutput.additionalContext, /engram/);
});

test('deploy installs a working bundle, keeps unrelated hooks, and never replaces it with a broken one', (t) => {
  const s = sandbox(t);
  const home = join(s.root, 'home');
  mkdirSync(join(home, '.claude'), { recursive: true });
  const settings = join(home, '.claude', 'settings.json');
  writeFileSync(settings, JSON.stringify({ model: 'keep', hooks: { Stop: [{ matcher: '', hooks: [{ type: 'command', command: 'other' }] }] } }));
  const env = { ...s.env, HOME: home };
  const run = (extra = {}) => spawnSync(process.execPath, [DEPLOY, '--register', 'claude'], { env: { ...env, ...extra }, encoding: 'utf8' });
  const first = run();
  assert.equal(first.status, 0, first.stderr);
  run();
  const cfg = JSON.parse(readFileSync(settings, 'utf8'));
  assert.equal(cfg.model, 'keep');
  assert.equal(cfg.hooks.Stop.length, 2);
  assert.ok(cfg.hooks.SubagentStart && cfg.hooks.PostToolUseFailure);

  const live = join(s.global, 'hooks', 'steer-hook.mjs');
  const good = readFileSync(live, 'utf8');
  for (const [name, breakage] of [['syntax', 'const = ;'], ['runtime', "throw new Error('x');"]]) {
    const broken = join(s.root, name);
    cpSync(here, broken, { recursive: true });
    writeFileSync(join(broken, 'steer-hook.mjs'), `${good}\n${breakage}\n`);
    const res = run({ EG_HOOK_SOURCE: broken });
    assert.equal(res.status, 1, name);
    assert.equal(readFileSync(live, 'utf8'), good);
  }
  assert.ok(existsSync(join(s.global, 'hooks', 'bundle.json')));
});
