import { test } from 'node:test';
import assert from 'node:assert/strict';
import { chmodSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { handleHook } from './steer-hook.mjs';

function makeEnv(stubScript) {
  const root = mkdtempSync(join(tmpdir(), 'eg-steer-test-'));
  const repo = join(root, 'repo');
  const globalDir = join(root, 'global');
  mkdirSync(join(repo, '.git'), { recursive: true });
  mkdirSync(join(repo, '.engram'), { recursive: true });
  writeFileSync(join(repo, '.engram', 'index.db'), 'fake');
  mkdirSync(globalDir, { recursive: true });

  const binPath = join(root, 'eg-stub');
  writeFileSync(binPath, stubScript || '#!/usr/bin/env bash\nexit 0\n');
  chmodSync(binPath, 0o755);

  const prev = {
    ENGRAM_GLOBAL_DIR: process.env.ENGRAM_GLOBAL_DIR,
    EG_BIN: process.env.EG_BIN,
    ENGRAM_STEER_ARM: process.env.ENGRAM_STEER_ARM,
  };
  process.env.ENGRAM_GLOBAL_DIR = globalDir;
  process.env.EG_BIN = binPath;
  delete process.env.ENGRAM_STEER_ARM;

  const cleanup = () => {
    for (const [k, v] of Object.entries(prev)) {
      if (v === undefined) delete process.env[k];
      else process.env[k] = v;
    }
    rmSync(root, { recursive: true, force: true });
  };
  return { root, repo, globalDir, cleanup };
}

test('SessionStart injects ToolSearch card for Claude and Code-Mode card for Codex, skips unindexed repos', () => {
  const env = makeEnv('#!/usr/bin/env bash\nexit 0\n');
  try {
    const claudeOut = handleHook({ session_id: 's1', cwd: env.repo, hook_event_name: 'SessionStart' }, 'claude', 1_000_000);
    assert.equal(claudeOut.hookSpecificOutput.hookEventName, 'SessionStart');
    assert.match(claudeOut.hookSpecificOutput.additionalContext, /ToolSearch/);

    const codexOut = handleHook({ session_id: 's2', cwd: env.repo, hook_event_name: 'SessionStart' }, 'codex', 1_000_000);
    assert.equal(codexOut.hookSpecificOutput.hookEventName, 'SessionStart');
    assert.match(codexOut.hookSpecificOutput.additionalContext, /tools\.mcp__engram__/);

    const unindexed = join(env.root, 'plain');
    mkdirSync(unindexed, { recursive: true });
    assert.deepEqual(handleHook({ session_id: 's3', cwd: unindexed, hook_event_name: 'SessionStart' }, 'claude', 1_000_000), {});
  } finally {
    env.cleanup();
  }
});

test('SessionStart auto-repairs schema skew (exit 5) with eg build', () => {
  const marker = mkdtempSync(join(tmpdir(), 'eg-skew-'));
  const buildFlag = join(marker, 'built');
  const stub = [
    '#!/usr/bin/env bash',
    'if [[ "$*" == *"search"* ]]; then exit 5; fi',
    `if [[ "$*" == *"build"* ]]; then touch "${buildFlag}"; exit 0; fi`,
    'exit 0',
  ].join('\n') + '\n';
  const env = makeEnv(stub);
  try {
    handleHook({ session_id: 'skew', cwd: env.repo, hook_event_name: 'SessionStart' }, 'claude', 1_000_000);
    assert.equal(readFileSync(buildFlag, 'utf8'), '');
  } finally {
    env.cleanup();
    rmSync(marker, { recursive: true, force: true });
  }
});

test('PreToolUse redirects pure symbol search with inline hits, allows retry, skips misses/regex/pipes, caps at 3/10m', () => {
  const stub = [
    '#!/usr/bin/env bash',
    'term="${@: -1}"',
    'if [[ "$term" == "alpha" || "$term" == "beta" || "$term" == "gamma" || "$term" == "delta" ]]; then',
    '  echo "src/lib.rs:12 fn $term [callers=3]"',
    '  exit 0',
    'fi',
    'exit 0',
  ].join('\n') + '\n';
  const env = makeEnv(stub);
  try {
    const hit = handleHook(
      { session_id: 'p1', cwd: env.repo, hook_event_name: 'PreToolUse', tool_name: 'Bash', tool_input: { command: 'rg alpha src/' } },
      'claude',
      1_000_000,
    );
    assert.equal(hit.hookSpecificOutput.permissionDecision, 'deny');
    assert.match(hit.hookSpecificOutput.permissionDecisionReason, /src\/lib\.rs:12 fn alpha \[callers=3\]/);

    // Immediate retry for the same term must pass through.
    const retry = handleHook(
      { session_id: 'p1', cwd: env.repo, hook_event_name: 'PreToolUse', tool_name: 'Bash', tool_input: { command: 'rg alpha src/' } },
      'claude',
      1_005_000,
    );
    assert.deepEqual(retry, {});

    // Non-symbol / regex / piped / miss never block.
    for (const cmd of ['rg "alpha.*beta" src/', 'rg -l alpha src/', 'rg alpha README.md', 'rg missing_sym src/']) {
      assert.deepEqual(
        handleHook({ session_id: 'p1', cwd: env.repo, hook_event_name: 'PreToolUse', tool_name: 'Bash', tool_input: { command: cmd } }, 'claude', 1_010_000),
        {},
      );
    }

    // Claude Grep pure symbol redirects, then rate-limits after 3 total redirects in 10m.
    const g1 = handleHook(
      { session_id: 'p1', cwd: env.repo, hook_event_name: 'PreToolUse', tool_name: 'Grep', tool_input: { pattern: 'beta', path: 'src' } },
      'claude',
      1_020_000,
    );
    assert.equal(g1.hookSpecificOutput.permissionDecision, 'deny');
    const g2 = handleHook(
      { session_id: 'p1', cwd: env.repo, hook_event_name: 'PreToolUse', tool_name: 'Grep', tool_input: { pattern: 'gamma' } },
      'claude',
      1_030_000,
    );
    assert.equal(g2.hookSpecificOutput.permissionDecision, 'deny');
    const capped = handleHook(
      { session_id: 'p1', cwd: env.repo, hook_event_name: 'PreToolUse', tool_name: 'Grep', tool_input: { pattern: 'delta' } },
      'claude',
      1_040_000,
    );
    assert.deepEqual(capped, {});
  } finally {
    env.cleanup();
  }
});

test('PostToolUse tracks edits and apply_patch, reminds on verify, clears on reuse+impact, Stop is 1-shot guarded', () => {
  const env = makeEnv('#!/usr/bin/env bash\nexit 0\n');
  try {
    // Codex apply_patch edit -> verify command emits post-edit reminder.
    handleHook(
      {
        session_id: 'e1',
        cwd: env.repo,
        hook_event_name: 'PostToolUse',
        tool_name: 'apply_patch',
        tool_input: { input: '*** Begin Patch\n*** Update File: src/app.rs\n@@\n*** End Patch' },
      },
      'codex',
      2_000_000,
    );
    const verify = handleHook(
      { session_id: 'e1', cwd: env.repo, hook_event_name: 'PostToolUse', tool_name: 'Bash', tool_input: { command: 'cargo test' } },
      'codex',
      2_005_000,
    );
    assert.match(verify.hookSpecificOutput.additionalContext, /src\/app\.rs/);

    // Stop blocks once, then suppresses on stop_hook_active and repeated Stop.
    const stop1 = handleHook({ session_id: 'e1', cwd: env.repo, hook_event_name: 'Stop' }, 'codex', 2_010_000);
    assert.equal(stop1.decision, 'block');
    assert.deepEqual(handleHook({ session_id: 'e1', cwd: env.repo, hook_event_name: 'Stop', stop_hook_active: true }, 'codex', 2_011_000), {});
    assert.deepEqual(handleHook({ session_id: 'e1', cwd: env.repo, hook_event_name: 'Stop' }, 'codex', 2_012_000), {});

    // Chained CLI clears both reuse and impact flags.
    handleHook(
      { session_id: 'e1', cwd: env.repo, hook_event_name: 'PostToolUse', tool_name: 'Bash', tool_input: { command: 'eg build && eg reuse src/app.rs && eg impact --diff' } },
      'codex',
      2_015_000,
    );
    // New edit followed by MCP reuse+impact also clears cleanly.
    handleHook(
      { session_id: 'e1', cwd: env.repo, hook_event_name: 'PostToolUse', tool_name: 'Edit', tool_input: { file_path: join(env.repo, 'src/b.rs') } },
      'claude',
      2_020_000,
    );
    handleHook(
      { session_id: 'e1', cwd: env.repo, hook_event_name: 'PostToolUse', tool_name: 'mcp__engram__reuse', tool_input: {} },
      'claude',
      2_021_000,
    );
    handleHook(
      { session_id: 'e1', cwd: env.repo, hook_event_name: 'PostToolUse', tool_name: 'mcp__engram__impact', tool_input: {} },
      'claude',
      2_022_000,
    );
    assert.deepEqual(handleHook({ session_id: 'e1', cwd: env.repo, hook_event_name: 'Stop' }, 'claude', 2_025_000), {});
  } finally {
    env.cleanup();
  }
});

test('ENGRAM_STEER_ARM=A0 disables Turn-0 card, PreToolUse redirects, and Stop gate', () => {
  const env = makeEnv('#!/usr/bin/env bash\necho "src/a.rs:1 fn foo [callers=2]"\n');
  try {
    process.env.ENGRAM_STEER_ARM = 'A0';
    assert.deepEqual(handleHook({ session_id: 'a0', cwd: env.repo, hook_event_name: 'SessionStart' }, 'claude', 3_000_000), {});
    assert.deepEqual(
      handleHook({ session_id: 'a0', cwd: env.repo, hook_event_name: 'PreToolUse', tool_name: 'Bash', tool_input: { command: 'rg foo src/' } }, 'claude', 3_001_000),
      {},
    );
    handleHook(
      { session_id: 'a0', cwd: env.repo, hook_event_name: 'PostToolUse', tool_name: 'Edit', tool_input: { file_path: 'src/a.rs' } },
      'claude',
      3_002_000,
    );
    assert.deepEqual(handleHook({ session_id: 'a0', cwd: env.repo, hook_event_name: 'Stop' }, 'claude', 3_003_000), {});
  } finally {
    env.cleanup();
  }
});

test('UserPromptSubmit injects fallback Turn-0 on resumed session and dedupes preference capture hint', () => {
  const env = makeEnv('#!/usr/bin/env bash\nexit 0\n');
  try {
    const prompt = 'From now on always use uv run instead of pip install.';
    const first = handleHook({ session_id: 'u1', cwd: env.repo, hook_event_name: 'UserPromptSubmit', prompt }, 'claude', 4_000_000);
    assert.match(first.hookSpecificOutput.additionalContext, /ToolSearch/);
    assert.match(first.hookSpecificOutput.additionalContext, /mem_write/);
    const second = handleHook({ session_id: 'u1', cwd: env.repo, hook_event_name: 'UserPromptSubmit', prompt }, 'claude', 4_001_000);
    assert.deepEqual(second, {});
  } finally {
    env.cleanup();
  }
});

test('Arm A5 verify-loop guard catches same-error and zero-edit loops, spares progressive TDD, resets on eg:search, and hashes ledger', () => {
  const env = makeEnv('#!/usr/bin/env bash\nexit 0\n');
  const prevArm = process.env.ENGRAM_STEER_ARM;
  try {
    process.env.ENGRAM_STEER_ARM = 'A5';
    const verify = (sid, ts, cmd, exit_code, stderr) =>
      handleHook(
        {
          session_id: sid,
          cwd: env.repo,
          hook_event_name: 'PostToolUse',
          tool_name: 'Bash',
          tool_input: { command: cmd },
          tool_response: stderr !== undefined ? { exit_code, stderr } : { exit_code },
        },
        'claude',
        ts,
      );
    const edit = (sid, ts) =>
      handleHook(
        {
          session_id: sid,
          cwd: env.repo,
          hook_event_name: 'PostToolUse',
          tool_name: 'Edit',
          tool_input: { file_path: `${env.repo}/src/a.rs` },
        },
        'claude',
        ts,
      );

    // 1. Same error across edits triggers; 4th inside 300s is suppressed; no hash leaked in hint.
    assert.deepEqual(verify('a5-same', 5_000_000, 'cargo test foo', 101, 'assertion failed: expected 1 got 2'), {});
    edit('a5-same', 5_005_000);
    const second = verify('a5-same', 5_010_000, 'cargo test foo', 101, 'assertion failed: expected 1 got 2');
    assert.equal(second.hookSpecificOutput?.additionalContext?.includes('failed 3x') ?? false, false);
    edit('a5-same', 5_015_000);
    const hit = verify('a5-same', 5_020_000, 'cargo test foo', 101, 'assertion failed: expected 1 got 2');
    const msg = hit.hookSpecificOutput.additionalContext;
    assert.match(msg, /same verification command failed 3x with the same error/i);
    assert.equal(/[0-9a-f]{12}/.test(msg), false);
    assert.deepEqual(verify('a5-same', 5_030_000, 'cargo test foo', 101, 'assertion failed: expected 1 got 2'), {});

    // 2. Progressive TDD (changing errors across edits) produces ZERO triggers.
    verify('a5-tdd', 6_000_000, 'pytest tests/a.py', 1, 'AssertionError: 12 failures remaining');
    edit('a5-tdd', 6_005_000);
    verify('a5-tdd', 6_010_000, 'pytest tests/a.py', 1, 'TypeError: missing keyword argument foo');
    edit('a5-tdd', 6_015_000);
    const tdd3 = verify('a5-tdd', 6_020_000, 'pytest tests/a.py', 1, 'KeyError: missing key bar');
    assert.equal(tdd3.hookSpecificOutput?.additionalContext?.includes('failed 3x') ?? false, false);

    // 3. Zero-edit fallback triggers without stderr.
    assert.deepEqual(verify('a5-noedit', 7_000_000, 'cargo test bar', 101), {});
    assert.deepEqual(verify('a5-noedit', 7_010_000, 'cargo test bar', 101), {});
    const noEditHit = verify('a5-noedit', 7_020_000, 'cargo test bar', 101);
    assert.match(noEditHit.hookSpecificOutput.additionalContext, /with no intervening edits/i);

    // 4. Reset on eg:search clears counter.
    verify('a5-reset', 8_000_000, 'cargo test baz', 101, 'panic: boom');
    verify('a5-reset', 8_010_000, 'cargo test baz', 101, 'panic: boom');
    handleHook(
      { session_id: 'a5-reset', cwd: env.repo, hook_event_name: 'PostToolUse', tool_name: 'mcp__engram__search', tool_input: { terms: 'baz' } },
      'claude',
      8_015_000,
    );
    assert.deepEqual(verify('a5-reset', 8_020_000, 'cargo test baz', 101, 'panic: boom'), {});

    // 5. Fail-open when neither exit_code nor is_error is provided.
    for (let i = 1; i <= 3; i++) {
      assert.deepEqual(
        handleHook(
          { session_id: 'a5-open', cwd: env.repo, hook_event_name: 'PostToolUse', tool_name: 'Bash', tool_input: { command: 'cargo test qux' }, tool_response: {} },
          'claude',
          9_000_000 + i * 1000,
        ),
        {},
      );
    }
  } finally {
    if (prevArm === undefined) delete process.env.ENGRAM_STEER_ARM;
    else process.env.ENGRAM_STEER_ARM = prevArm;
    env.cleanup();
  }
});

test('stale-ref self-heal surfaces post-edit stale notes, recall footer, and <=1 broken-ref drain per session', () => {
  const stub = `#!/usr/bin/env bash
args="$*"
if [[ "$args" == *"--kind directive"* ]]; then
  exit 0
elif [[ "$args" == *"--ref src/a.rs"* ]]; then
  echo "key=mod-a [gotcha] [stale-ref] [modified-ref] (42B) refs=src/a.rs: anchor changed"
elif [[ "$args" == *"--stale --compact --limit 5"* ]]; then
  echo "key=broken-one [gotcha] [stale-ref] [broken-ref] (40B) refs=src/gone.rs: file missing"
  echo "key=broken-two [gotcha] [stale-ref] [broken-ref] (40B) refs=src/gone2.rs: file missing"
elif [[ "$args" == *"mem query --compact --limit 2"* ]]; then
  echo "key=recalled-stale [fact] [stale-ref] [modified-ref] (30B) refs=src/x.rs: recalled note"
fi
`;
  const env = makeEnv(stub);
  try {
    writeFileSync(join(env.repo, '.engram', 'memory.db'), 'mem');

    const p0 = handleHook(
      { session_id: 'stale-s1', cwd: env.repo, hook_event_name: 'UserPromptSubmit', prompt: 'Check `alpha_widget` parser behavior' },
      'claude',
      1_000_000,
    );
    const ctx0 = p0.hookSpecificOutput?.additionalContext || '';
    assert.match(ctx0, /Verify \[stale-ref\] note\(s\)/);
    assert.match(ctx0, /Orphaned memory note with missing ref/);
    assert.match(ctx0, /key=broken-one/);
    assert.doesNotMatch(ctx0, /key=broken-two/);

    const p1 = handleHook(
      { session_id: 'stale-s1', cwd: env.repo, hook_event_name: 'UserPromptSubmit', prompt: 'Follow up question' },
      'claude',
      1_002_000,
    );
    assert.doesNotMatch(p1.hookSpecificOutput?.additionalContext || '', /Orphaned memory note/);

    // Edit src/a.rs then verify -> folds stale note into post-edit reminder.
    handleHook(
      { session_id: 'stale-s1', cwd: env.repo, hook_event_name: 'PostToolUse', tool_name: 'Edit', tool_input: { file_path: join(env.repo, 'src/a.rs') } },
      'claude',
      1_003_000,
    );
    const v1 = handleHook(
      { session_id: 'stale-s1', cwd: env.repo, hook_event_name: 'PostToolUse', tool_name: 'Bash', tool_input: { command: 'cargo test alpha' }, tool_response: { exit_code: 0 } },
      'claude',
      1_004_000,
    );
    assert.match(v1.hookSpecificOutput?.additionalContext || '', /key=mod-a/);

    // Clearing via eg:mem_touch prevents stale check on subsequent verify.
    handleHook(
      { session_id: 'stale-s1', cwd: env.repo, hook_event_name: 'PostToolUse', tool_name: 'Edit', tool_input: { file_path: join(env.repo, 'src/a.rs') } },
      'claude',
      1_005_000,
    );
    handleHook(
      { session_id: 'stale-s1', cwd: env.repo, hook_event_name: 'PostToolUse', tool_name: 'mcp__engram__mem_touch', tool_input: { key: 'mod-a' } },
      'claude',
      1_006_000,
    );
    const meta = JSON.parse(readFileSync(join(env.globalDir, 'hook-state', 'claude', 'stale-s1', 'meta.json'), 'utf8'));
    assert.deepEqual(meta.editedFilesSinceMemCheck, []);
  } finally {
    env.cleanup();
  }
});
