import { test } from 'node:test';
import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { chmodSync, cpSync, existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { buildReport, navTarget, readLines } from './monitor.mjs';
import { findSymbolLookup, shellEditTargets } from './shared/ledger.mjs';

const here = dirname(fileURLToPath(import.meta.url));
const HOOK = join(here, 'steer-hook.mjs');
const MONITOR = join(here, 'monitor.mjs');
const DEPLOY = join(here, '..', '..', 'scripts', 'deploy-hooks.mjs');

function sandbox(t) {
  const root = mkdtempSync(join(tmpdir(), 'eg-monitor-'));
  const repo = join(root, 'repo');
  const global = join(root, 'global');
  mkdirSync(join(repo, '.git'), { recursive: true });
  mkdirSync(join(repo, '.engram'), { recursive: true });
  mkdirSync(global);
  writeFileSync(join(repo, '.engram', 'index.db'), 'fake');
  const eg = join(root, 'eg-stub');
  writeFileSync(eg, '#!/usr/bin/env bash\nterm="${@: -1}"\nline=3; [[ "$2" == */wt ]] && line=9\n[[ "$term" == load_* ]] && echo "src/a.py:$line function a.$term def $term() [2L] [callers=4]"\nexit 0\n');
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
    ['cd /r2; cd sub && rg load_ids', 'out_of_repo'],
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

test('a search inside a nested worktree is answered from that worktree, never from the session repository', (t) => {
  const s = sandbox(t);
  const wt = join(s.repo, '.tmp', 'wt');
  mkdirSync(join(s.global, 'monitor'));
  writeFileSync(join(s.global, 'monitor', 'tuning.json'), '{"rev":1,"inline_max_per_10m":20}');
  mkdirSync(join(wt, '.engram'), { recursive: true });
  writeFileSync(join(wt, '.git'), 'gitdir: elsewhere');
  const run = (command, extra) => s.hook(bash('PostToolUse', command, extra)).hookSpecificOutput?.additionalContext || '';

  const unindexed = run(`cd ${wt} && ls; rg -n load_none src`);
  assert.doesNotMatch(unindexed, /src\/a\.py/);
  assert.deepEqual([s.events().at(-1).repo, s.events().at(-1).indexed], [wt, false]);

  writeFileSync(join(wt, '.engram', 'index.db'), 'fake');
  assert.match(run(`cd ${wt} && cat run.log; rg -n load_abs ${wt}/src`), /src\/a\.py:9 /);
  assert.match(run('cd .tmp && cd wt; rg -n load_rel src'), /src\/a\.py:9 /);
  assert.match(run(`cd ${s.repo}/; ls; cd .tmp/wt && rg -n load_two src`), /src\/a\.py:9 /);
  assert.match(run('ls; rg -n load_cwd src', { cwd: wt }), /src\/a\.py:9 /);
  assert.match(run('ls; rg -n load_top src; cd .tmp/wt'), /src\/a\.py:3 /);
  assert.ok(s.events().every((e) => e.nav_eligible));
});

test('shellEditTargets reads in-place sed and perl targets, and gives up on unclear ones', () => {
  const cases = [
    ["sed -i '' 's/a/b/' x.py", [['x.py']]],
    ["cd d && sed -i.bak -e 's/a/b/' -e 's/c/d/' x.py y.py; ls", [['d', 'x.py'], ['d', 'y.py']]],
    ["perl -0pi -e 's/a/b/' src/x.rs 2>/dev/null", [['src/x.rs']]],
    ["sed -i '' 's/a/b/' $F", null],
    ["sed -i '' 's/a/b/' src/*.rs", null],
    ["sed -n '1,5p' x.py", null],
  ];
  for (const [cmd, want] of cases) assert.deepEqual(shellEditTargets(cmd), want, cmd);
});

test('edits that Git ignores never ask for post-edit checks; tracked, new, and unclear edits still do', (t) => {
  const s = sandbox(t);
  for (const key of Object.keys(s.env)) if (key.startsWith('GIT_')) delete s.env[key];
  rmSync(join(s.repo, '.git'), { recursive: true });
  assert.equal(spawnSync('git', ['init', '-q', s.repo], { env: s.env }).status, 0);
  writeFileSync(join(s.repo, '.gitignore'), '.tmp/\n');
  mkdirSync(join(s.repo, '.tmp'));
  for (const f of ['.tmp/probe.py', 'app.py']) writeFileSync(join(s.repo, f), 'x = 1\n');
  writeFileSync(join(s.root, 'outside.py'), 'x = 1\n');
  const blocked = (session_id, tool) => {
    s.hook({ hook_event_name: 'PostToolUse', session_id, ...tool });
    return s.hook({ hook_event_name: 'Stop', session_id }).decision === 'block';
  };
  const write = (file_path) => ({ tool_name: 'Write', tool_input: { file_path } });
  const shell = (command, cwd = s.repo) => ({ tool_name: 'Bash', tool_input: { command }, cwd });
  assert.equal(blocked('a', write(join(s.repo, '.tmp/probe.py'))), false);
  assert.equal(blocked('b', write(join(s.root, 'outside.py'))), false);
  assert.equal(blocked('c', shell("sed -i '' 's/1/2/' .tmp/probe.py")), false);
  assert.equal(blocked('d', shell("cd .tmp && sed -i '' 's/1/2/' probe.py", join(s.repo, '.tmp'))), false);
  assert.equal(blocked('e', write(join(s.repo, 'app.py'))), true);
  assert.equal(blocked('f', shell("sed -i '' 's/1/2/' .tmp/probe.py app.py")), true);
  assert.equal(blocked('g', shell("sed -i '' 's/1/2/' $FILE")), true);
});

test('every session that recorded a cycle stays out of later reports', (t) => {
  const s = sandbox(t);
  const now = Date.now();
  mkdirSync(join(s.global, 'monitor'));
  writeFileSync(join(s.global, 'monitor', 'events.jsonl'), ['old', 'new', 'user']
    .map((session) => JSON.stringify({ ts_ms: now, host: 'claude', session, event: 'PostToolUse', indexed: true, nav_eligible: true })).join('\n'));
  const report = (id, ...args) => JSON.parse(spawnSync(process.execPath, [MONITOR, 'report', '--json', ...args], {
    encoding: 'utf8', env: { ...s.env, CLAUDE_CODE_SESSION_ID: id },
  }).stdout);
  assert.equal(report('old', '--record').kpi.nav.shell, 2);
  assert.equal(report('new').kpi.nav.shell, 1);
  assert.equal(report('new', '--include-self').kpi.nav.shell, 3);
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

test('tuning changes hook behavior, is range-checked, and ignores a corrupt file', (t) => {
  const s = sandbox(t);
  const tune = (...args) => spawnSync(process.execPath, [MONITOR, 'tune', ...args], { env: s.env, encoding: 'utf8' });
  assert.equal(tune('inline_max_per_10m=99', '--why', 'x').status, 1);
  assert.equal(tune('inline_max_per_10m=0').status, 1);
  assert.equal(tune('inline_max_per_10m=0', '--why', 'too noisy').status, 0);
  const cmd = 'ls; rg load_ids src';
  assert.doesNotMatch(JSON.stringify(s.hook(bash('PostToolUse', cmd))), /src\/a\.py:3/);
  assert.equal(s.events()[0].tuning_rev, 1);
  assert.equal(readLines(join(s.global, 'monitor', 'decisions.jsonl'))[0].rollback, 'inline_max_per_10m=4');
  writeFileSync(join(s.global, 'monitor', 'tuning.json'), '{broken');
  assert.match(JSON.stringify(s.hook(bash('PostToolUse', cmd, { session_id: 's2' }))), /src\/a\.py:3/);
});

const NOW = 1_000_000;
const ev = (over) => ({ host: 'claude', session: 'a', agent_id: '', event: 'PostToolUse', indexed: true, action: 'none', reason: '', hook_ms: 50, bundle: 'b', ts_ms: (NOW - 60) * 1000, ...over });
const many = (n, over) => Array.from({ length: n }, () => ev(over));

test('buildReport computes adoption, excludes the monitoring session, and flags violations', () => {
  const events = [
    ...many(18, { nav_eligible: true, kind: 'discover' }),
    ...many(2, { kind: 'eg:search' }),
    ...many(50, { session: 'monitor', kind: 'eg:search' }),
    ...many(9, { indexed: false, nav_eligible: true }),
    ev({ action: 'error' }),
  ];
  const usage = [{ ts: NOW - 5, agent: 'claude-code', tool: 'search', exit_code: 6, latency_us: 1000, session: 'a' }];
  const r = buildReport({ events, usage, now: NOW, excludeSessions: ['monitor'] });
  assert.deepEqual(r.kpi.nav, { eg: 2, shell: 18, rate: 0.1 });
  assert.equal(r.unindexed_eligible, 9);
  assert.deepEqual(r.violations.map((v) => v.id), ['hook_errors', 'engine_errors:search', 'nav_adoption']);
});

test('buildReport widens the window and withholds judgement on thin data', () => {
  const old = many(25, { nav_eligible: true, ts_ms: (NOW - 5 * 3600) * 1000 });
  const wide = buildReport({ events: old, usage: [], now: NOW });
  assert.deepEqual([wide.window_secs, wide.sufficient, wide.fresh_opportunities], [21600, true, 0]);
  const thin = buildReport({ events: old.slice(0, 5), usage: [], now: NOW });
  assert.deepEqual([thin.window_secs, thin.sufficient, thin.violations], [86400, false, []]);
});

test('edit loop counts only finished sessions that ran reuse and impact after editing', () => {
  const edit = (session) => ev({ session, kind: 'edit', code: true });
  const events = [
    edit('a'), ev({ session: 'a', kind: 'eg:reuse', kinds: ['eg:reuse', 'eg:impact'] }), ev({ session: 'a', event: 'Stop' }),
    ev({ session: 'b', kind: 'eg:reuse' }), edit('b'), ev({ session: 'b', kind: 'eg:impact' }), ev({ session: 'b', event: 'Stop' }),
    edit('c'),
  ];
  assert.deepEqual(buildReport({ events, usage: [], now: NOW }).kpi.edit_loop, { done: 1, sessions: 2, rate: 0.5 });
});

test('navTarget rises after 24 consecutive fresh cycles that met stage one', () => {
  const met = { sufficient: true, fresh_opportunities: 3, target_nav: 0.15, kpi: { nav: { rate: 0.2 } } };
  assert.equal(navTarget(Array(23).fill(met)), 0.15);
  assert.equal(navTarget([...Array(12).fill(met), { ...met, fresh_opportunities: 0 }, ...Array(12).fill(met)]), 0.3);
  assert.equal(navTarget([...Array(23).fill(met), { ...met, kpi: { nav: { rate: 0.1 } } }, met]), 0.15);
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
