import assert from 'node:assert/strict';
import { chmodSync, existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, utimesSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { test } from 'node:test';
import { appendLedger, handleHook } from './hook.mjs';

test('SessionStart, PreToolUse, PostToolUse, and PreInvocation track ledger without command text', () => {
  const tmp = mkdtempSync(join(tmpdir(), 'eg-hook-test-'));
  try {
    const convId = '11111111-2222-3333-4444-555555555555';
    const base = {
      conversationId: convId,
      workspacePaths: ['/tmp/demo-repo'],
      artifactDirectoryPath: tmp,
      cwd: '/tmp/demo-repo',
    };

    const t0 = 1_700_000_000_000;
    assert.deepEqual(handleHook({ ...base, hookEventName: 'SessionStart' }, t0), {});
    const meta = JSON.parse(readFileSync(join(tmp, 'scratch', '.engram_sidebar', 'meta.json'), 'utf8'));
    assert.equal(meta.repo, '/tmp/demo-repo');
    assert.equal(meta.startedAt, 1_700_000_000);

    // PreToolUse + PostToolUse for a shell discovery command -> records entry + sets pendingHint.
    assert.deepEqual(
      handleHook(
        {
          ...base,
          hookEventName: 'PreToolUse',
          toolCall: { id: 'tc-1', name: 'run_command', args: { CommandLine: 'rg secret_token src/' } },
        },
        t0 + 5_000,
      ),
      {},
    );
    assert.equal(existsSync(join(tmp, 'scratch', '.engram_sidebar', 'pending', 'tc-1.json')), true);

    assert.deepEqual(
      handleHook(
        {
          ...base,
          hookEventName: 'PostToolUse',
          toolCall: { id: 'tc-1', name: 'run_command', args: { CommandLine: 'rg secret_token src/' } },
        },
        t0 + 5_042,
      ),
      {},
    );
    assert.equal(existsSync(join(tmp, 'scratch', '.engram_sidebar', 'pending', 'tc-1.json')), false);

    const ledgerRaw = readFileSync(join(tmp, 'scratch', '.engram_sidebar', 'ledger.jsonl'), 'utf8');
    assert.equal(ledgerRaw.includes('secret_token'), false);
    const entries = ledgerRaw.trim().split('\n').map((l) => JSON.parse(l));
    assert.equal(entries.length, 1);
    assert.deepEqual(entries[0], {
      t: 1_700_000_005,
      ts_ms: 1_700_000_005_042,
      k: 'discover',
      repo: '/tmp/demo-repo',
      ms: 42,
      code: true,
      sym: true,
      h: true,
    });

    // PreInvocation injects hint once and clears pendingHint.
    const preInv1 = handleHook({ ...base, hookEventName: 'PreInvocation', invocationNum: 1 }, t0 + 5_050);
    assert.equal(Array.isArray(preInv1.injectSteps), true);
    assert.equal(preInv1.injectSteps.length, 1);
    const preInv2 = handleHook({ ...base, hookEventName: 'PreInvocation', invocationNum: 2 }, t0 + 5_060);
    assert.deepEqual(preInv2, {});
  } finally {
    rmSync(tmp, { recursive: true, force: true });
  }
});

test('hook fails open when artifactDirectoryPath is missing', () => {
  assert.deepEqual(handleHook({ hookEventName: 'PreToolUse', toolCall: { name: 'read_file' } }), {});
});

test('PreToolUse heals startedAt from transcriptPath line 0 when plugin is enabled mid-session', () => {
  const tmp = mkdtempSync(join(tmpdir(), 'eg-hook-heal-'));
  try {
    const tPath = join(tmp, 'transcript.jsonl');
    writeFileSync(tPath, `${JSON.stringify({ step_index: 0, created_at: '2026-12-16T09:43:01Z' })}\n`);
    handleHook(
      {
        conversationId: 'conv-heal',
        workspacePaths: ['/tmp/demo-repo'],
        artifactDirectoryPath: tmp,
        transcriptPath: tPath,
        hookEventName: 'PreToolUse',
        toolCall: { id: 'tc-heal', name: 'read_file', args: { Path: '/tmp/demo-repo/a.ts' } },
      },
      1_797_415_094_000,
    );
    const meta = JSON.parse(readFileSync(join(tmp, 'scratch', '.engram_sidebar', 'meta.json'), 'utf8'));
    assert.equal(meta.startedAt, Math.floor(Date.parse('2026-12-16T09:43:01Z') / 1000));
  } finally {
    rmSync(tmp, { recursive: true, force: true });
  }
});

test('edit_file on source code triggers edit hint while non-code edit and out-of-repo discover do not (A0)', () => {
  const tmp = mkdtempSync(join(tmpdir(), 'eg-hook-code-'));
  const prevArm = process.env.ENGRAM_STEER_ARM;
  try {
    process.env.ENGRAM_STEER_ARM = 'A0';
    const base = {
      conversationId: 'conv-code',
      workspacePaths: ['/workspace/demo-repo'],
      artifactDirectoryPath: tmp,
      cwd: '/workspace/demo-repo',
    };
    const t0 = 1_700_000_000_000;
    handleHook({ ...base, hookEventName: 'SessionStart' }, t0);

    // Out-of-repo discover -> code: false, no hint
    handleHook(
      { ...base, hookEventName: 'PostToolUse', toolCall: { id: 'd1', name: 'run_command', args: { CommandLine: 'rg foo ~/.gemini/config/' } } },
      t0 + 1000,
    );
    assert.deepEqual(handleHook({ ...base, hookEventName: 'PreInvocation', invocationNum: 1 }, t0 + 1100), {});

    // Non-code edit -> code: false, no hint
    handleHook(
      { ...base, hookEventName: 'PostToolUse', toolCall: { id: 'e1', name: 'edit_file', args: { Path: '/workspace/demo-repo/plugin.json' } } },
      t0 + 2000,
    );
    assert.deepEqual(handleHook({ ...base, hookEventName: 'PreInvocation', invocationNum: 2 }, t0 + 2100), {});

    // Source code edit -> code: true, injects edit hint
    handleHook(
      { ...base, hookEventName: 'PostToolUse', toolCall: { id: 'e2', name: 'edit_file', args: { Path: '/workspace/demo-repo/src/lib.rs' } } },
      t0 + 3000,
    );
    const inv = handleHook({ ...base, hookEventName: 'PreInvocation', invocationNum: 3 }, t0 + 3100);
    assert.match(inv.injectSteps?.[0]?.systemMessage?.systemMessage || '', /impact.*reuse/);
  } finally {
    if (prevArm === undefined) delete process.env.ENGRAM_STEER_ARM;
    else process.env.ENGRAM_STEER_ARM = prevArm;
    rmSync(tmp, { recursive: true, force: true });
  }
});

test('appendLedger skips compaction under fresh lock and reclaims stale lock', () => {
  const tmp = mkdtempSync(join(tmpdir(), 'eg-hook-lock-'));
  try {
    const now = 1_700_000_000;
    const ledgerPath = join(tmp, 'ledger.jsonl');
    const lockPath = `${ledgerPath}.compact.lock`;
    const seed = Array.from({ length: 2260 }, (_, i) => JSON.stringify({ t: now - 10 + (i % 5), k: 'read' })).join('\n');
    writeFileSync(ledgerPath, `${seed}\n`);

    // Fresh lock (live PID + recent mtime) prevents compaction while still preserving the appended line.
    writeFileSync(lockPath, `${process.pid} ${Date.now()}\n`);
    appendLedger(ledgerPath, { t: now, k: 'eg:search' }, now);
    const uncompacted = readFileSync(ledgerPath, 'utf8').trim().split('\n');
    assert.equal(uncompacted.length, 2261);
    assert.equal(existsSync(lockPath), true);

    // Stale lock (> 10s) is reclaimed and ledger compacts to exactly LEDGER_MAX (2000) lines.
    const staleDate = new Date(Date.now() - 15_000);
    utimesSync(lockPath, staleDate, staleDate);
    appendLedger(ledgerPath, { t: now + 1, k: 'eg:context' }, now + 1);
    const compacted = readFileSync(ledgerPath, 'utf8').trim().split('\n');
    assert.equal(compacted.length, 2000);
    assert.equal(existsSync(lockPath), false);
  } finally {
    rmSync(tmp, { recursive: true, force: true });
  }
});

test('SessionStart prunes stale pending files older than 1 hour and keeps fresh ones', () => {
  const tmp = mkdtempSync(join(tmpdir(), 'eg-hook-prune-'));
  try {
    const pendingDir = join(tmp, 'scratch', '.engram_sidebar', 'pending');
    mkdirSync(pendingDir, { recursive: true });
    const staleFile = join(pendingDir, 'stale.json');
    const freshFile = join(pendingDir, 'fresh.json');
    writeFileSync(staleFile, '{}');
    writeFileSync(freshFile, '{}');
    const nowMs = Date.now();
    const oldDate = new Date(nowMs - 4_000_000);
    utimesSync(staleFile, oldDate, oldDate);

    handleHook({ conversationId: 'conv-prune', artifactDirectoryPath: tmp, hookEventName: 'SessionStart' }, nowMs);
    assert.equal(existsSync(staleFile), false);
    assert.equal(existsSync(freshFile), true);
  } finally {
    rmSync(tmp, { recursive: true, force: true });
  }
});

test('PreInvocation injects mtime-cached directives and deduplicates cue hints without storing prompt text', () => {
  const tmp = mkdtempSync(join(tmpdir(), 'eg-hook-dir-'));
  const prevGlobal = process.env.ENGRAM_GLOBAL_DIR;
  const prevBin = process.env.ENGRAM_BIN;
  try {
    const repo = join(tmp, 'repo');
    const globalDir = join(tmp, 'global-engram');
    mkdirSync(join(repo, '.engram'), { recursive: true });
    mkdirSync(globalDir, { recursive: true });
    writeFileSync(join(globalDir, 'memory.db'), 'stub');

    const countFile = join(tmp, 'eg-calls.txt');
    const fakeEg = join(tmp, 'fake-eg.sh');
    writeFileSync(
      fakeEg,
      `#!/bin/sh
case "$*" in
  *"--kind directive"*)
    echo call >> "${countFile}"
    printf 'key=dir-always [directive] (always) DO: keep replies concise\\n'
    printf 'key=dir-ui [directive] (ui) DO: use warm palettes\\n'
    printf 'key=dir-sql [directive] (schema) DO: parameterize queries\\n'
    ;;
esac
`,
    );
    chmodSync(fakeEg, 0o755);

    process.env.ENGRAM_GLOBAL_DIR = globalDir;
    process.env.ENGRAM_BIN = fakeEg;

    const base = {
      conversationId: 'conv-dir',
      workspacePaths: [repo],
      artifactDirectoryPath: tmp,
      cwd: repo,
    };
    const t0 = 1_700_000_000_000;
    handleHook({ ...base, hookEventName: 'SessionStart' }, t0);

    // First PreInvocation (invocationNum: 0) queries directives and injects matching always + ui.
    const inv1 = handleHook(
      { ...base, hookEventName: 'PreInvocation', invocationNum: 0, userPrompt: 'Build a dashboard chart' },
      t0 + 1000,
    );
    const msg1 = inv1.injectSteps?.[0]?.systemMessage?.systemMessage || '';
    assert.match(msg1, /\[dir-always\] \(always\)/);
    assert.match(msg1, /\[dir-ui\] \(ui\)/);
    assert.equal(msg1.includes('dir-sql'), false);
    assert.equal(readFileSync(countFile, 'utf8').trim().split('\n').length, 1);

    // Second PreInvocation with unchanged DB mtime uses cache (0 extra eg spawns) and injects newly matched schema.
    const inv2 = handleHook(
      { ...base, hookEventName: 'PreInvocation', invocationNum: 0, userPrompt: 'Check sqlite schema' },
      t0 + 2000,
    );
    const msg2 = inv2.injectSteps?.[0]?.systemMessage?.systemMessage || '';
    assert.match(msg2, /\[dir-sql\] \(schema\)/);
    assert.equal(msg2.includes('dir-always'), false);
    assert.equal(readFileSync(countFile, 'utf8').trim().split('\n').length, 1);

    // Preference cue injects DIRECTIVE_CAPTURE_HINT once per prompt hash and never stores raw prompt text.
    const cuePrompt = 'From now on, always run cargo test before replying.';
    const inv3 = handleHook({ ...base, hookEventName: 'PreInvocation', invocationNum: 1, userPrompt: cuePrompt }, t0 + 3000);
    assert.match(inv3.injectSteps?.[0]?.systemMessage?.systemMessage || '', /kind: "directive"/);

    const metaRaw = readFileSync(join(tmp, 'scratch', '.engram_sidebar', 'meta.json'), 'utf8');
    assert.equal(metaRaw.includes('cargo test'), false);
    assert.equal(metaRaw.includes('From now on'), false);
    assert.match(JSON.parse(metaRaw).lastCueHash, /^[0-9a-f]{16}$/);

    // Same prompt is deduplicated by lastCueHash.
    const inv4 = handleHook({ ...base, hookEventName: 'PreInvocation', invocationNum: 2, userPrompt: cuePrompt }, t0 + 4000);
    assert.deepEqual(inv4, {});

    // TC-C08 & TC-C09: WAL mtime change invalidates cache even when memory.db mtime is unchanged,
    // and an updated directive card (`DO: v2`) is re-injected while unchanged directives are skipped.
    writeFileSync(
      fakeEg,
      `#!/bin/sh
case "$*" in
  *"--kind directive"*)
    echo call >> "${countFile}"
    printf 'key=dir-always [directive] (always) DO: keep replies concise v2\\n'
    printf 'key=dir-ui [directive] (ui) DO: use warm palettes\\n'
    printf 'key=dir-sql [directive] (schema) DO: parameterize queries\\n'
    ;;
esac
`,
    );
    writeFileSync(join(globalDir, 'memory.db-wal'), 'wal-bump');
    const inv5 = handleHook(
      { ...base, hookEventName: 'PreInvocation', invocationNum: 0, userPrompt: 'Check dashboard chart again' },
      t0 + 5000,
    );
    const msg5 = inv5.injectSteps?.[0]?.systemMessage?.systemMessage || '';
    assert.equal(readFileSync(countFile, 'utf8').trim().split('\n').length, 2);
    assert.match(msg5, /concise v2/);
    assert.equal(msg5.includes('dir-ui'), false);
  } finally {
    if (prevGlobal === undefined) delete process.env.ENGRAM_GLOBAL_DIR;
    else process.env.ENGRAM_GLOBAL_DIR = prevGlobal;
    if (prevBin === undefined) delete process.env.ENGRAM_BIN;
    else process.env.ENGRAM_BIN = prevBin;
    rmSync(tmp, { recursive: true, force: true });
  }
});

test('contextual discovery hint includes terms/root without storing command text, and edit burst fires (A0)', () => {
  const tmp = mkdtempSync(join(tmpdir(), 'eg-hook-steer-'));
  const prevArm = process.env.ENGRAM_STEER_ARM;
  try {
    process.env.ENGRAM_STEER_ARM = 'A0';
    const base = {
      conversationId: 'conv-steer',
      workspacePaths: ['/workspace/demo-repo'],
      artifactDirectoryPath: tmp,
      cwd: '/workspace/demo-repo',
    };
    const t0 = 1_700_000_000_000;
    handleHook({ ...base, hookEventName: 'SessionStart' }, t0);

    // 1. rg discovery yields contextual terms= and root= hint without leaking into ledger.jsonl.
    handleHook(
      { ...base, hookEventName: 'PostToolUse', toolCall: { id: 'rg-1', name: 'run_command', args: { CommandLine: 'rg -n AdminValidator src/' } } },
      t0 + 10_000,
    );
    const inv1 = handleHook({ ...base, hookEventName: 'PreInvocation', invocationNum: 1 }, t0 + 10_100);
    const msg1 = inv1.injectSteps?.[0]?.systemMessage?.systemMessage || '';
    assert.match(msg1, /terms="AdminValidator"/);
    assert.match(msg1, /root="\/workspace\/demo-repo"/);
    assert.equal(readFileSync(join(tmp, 'scratch', '.engram_sidebar', 'ledger.jsonl'), 'utf8').includes('AdminValidator'), false);

    // 2. Prior eg:search does not block edit-burst reuse hint after >= 3 code edits and 180s quiet.
    handleHook(
      { ...base, hookEventName: 'PostToolUse', toolCall: { id: 'eg-1', name: 'call_mcp_tool', args: { ServerName: 'engram', ToolName: 'search', Arguments: { terms: 'AdminValidator' } } } },
      t0 + 20_000,
    );
    for (let i = 1; i <= 3; i++) {
      handleHook(
        { ...base, hookEventName: 'PostToolUse', toolCall: { id: `ed-${i}`, name: 'edit_file', args: { Path: `/workspace/demo-repo/src/f${i}.py` } } },
        t0 + (i === 3 ? 250_000 : 25_000 + i * 1000),
      );
    }
    const inv2 = handleHook({ ...base, hookEventName: 'PreInvocation', invocationNum: 2 }, t0 + 250_100);
    assert.match(inv2.injectSteps?.[0]?.systemMessage?.systemMessage || '', /3 source edits since last reuse check/);
  } finally {
    if (prevArm === undefined) delete process.env.ENGRAM_STEER_ARM;
    else process.env.ENGRAM_STEER_ARM = prevArm;
    rmSync(tmp, { recursive: true, force: true });
  }
});

test('PostToolUse triggers WRITE_HINT once after 3 code edits and eg:reuse', () => {
  const tmp = mkdtempSync(join(tmpdir(), 'eg-hook-write-'));
  const prevGlobal = process.env.ENGRAM_GLOBAL_DIR;
  try {
    process.env.ENGRAM_GLOBAL_DIR = join(tmp, 'global-engram');
    const base = {
      conversationId: 'conv-write',
      workspacePaths: ['/workspace/demo-repo'],
      artifactDirectoryPath: tmp,
      cwd: '/workspace/demo-repo',
    };
    const t0 = 1_700_000_000_000;
    handleHook({ ...base, hookEventName: 'SessionStart' }, t0);

    // Precede with eg:search so edits do not trigger EDIT_HINT_TEXT.
    handleHook(
      { ...base, hookEventName: 'PostToolUse', toolCall: { id: 's1', name: 'call_mcp_tool', args: { ServerName: 'engram', ToolName: 'search' } } },
      t0 + 1000,
    );
    for (let i = 1; i <= 3; i++) {
      handleHook(
        { ...base, hookEventName: 'PostToolUse', toolCall: { id: `e${i}`, name: 'edit_file', args: { Path: `/workspace/demo-repo/src/f${i}.ts` } } },
        t0 + 1000 + i * 1000,
      );
    }
    handleHook(
      { ...base, hookEventName: 'PostToolUse', toolCall: { id: 'r1', name: 'call_mcp_tool', args: { ServerName: 'engram', ToolName: 'reuse' } } },
      t0 + 5000,
    );
    const inv1 = handleHook({ ...base, hookEventName: 'PreInvocation', invocationNum: 1 }, t0 + 5100);
    assert.match(inv1.injectSteps?.[0]?.systemMessage?.systemMessage || '', /mem_write/);

    // Second reuse in the same session does not re-emit WRITE_HINT.
    handleHook(
      { ...base, hookEventName: 'PostToolUse', toolCall: { id: 'r2', name: 'call_mcp_tool', args: { ServerName: 'engram', ToolName: 'reuse' } } },
      t0 + 6000,
    );
    const inv2 = handleHook({ ...base, hookEventName: 'PreInvocation', invocationNum: 2 }, t0 + 6100);
    assert.deepEqual(inv2, {});
  } finally {
    if (prevGlobal === undefined) delete process.env.ENGRAM_GLOBAL_DIR;
    else process.env.ENGRAM_GLOBAL_DIR = prevGlobal;
    rmSync(tmp, { recursive: true, force: true });
  }
});

test('PreInvocation injects prompt-matched global recall once without storing prompt text', () => {
  const tmp = mkdtempSync(join(tmpdir(), 'eg-hook-recall-'));
  const prevGlobal = process.env.ENGRAM_GLOBAL_DIR;
  const prevBin = process.env.ENGRAM_BIN;
  try {
    const repo = join(tmp, 'repo');
    const globalDir = join(tmp, 'global-engram');
    mkdirSync(repo, { recursive: true });
    mkdirSync(globalDir, { recursive: true });
    writeFileSync(join(globalDir, 'memory.db'), 'stub');

    const recallLog = join(tmp, 'recall-calls.txt');
    const fakeEg = join(tmp, 'fake-eg-recall.sh');
    writeFileSync(
      fakeEg,
      `#!/bin/sh
echo "$*" >> "${recallLog}"
case "$*" in
  *"--kind directive"*)
    exit 0
    ;;
  *"--compact --limit 2"*)
    printf 'key=kaggle-auth [gotcha] (42B) refs=-: source ~/.zshrc.secrets for KAGGLE_API_TOKEN\\n'
    exit 0
    ;;
esac
`,
    );
    chmodSync(fakeEg, 0o755);

    process.env.ENGRAM_GLOBAL_DIR = globalDir;
    process.env.ENGRAM_BIN = fakeEg;

    const base = {
      conversationId: 'conv-recall',
      workspacePaths: [repo],
      artifactDirectoryPath: tmp,
      cwd: repo,
    };
    const t0 = 1_700_000_000_000;
    handleHook({ ...base, hookEventName: 'SessionStart' }, t0);

    // Stopword-only prompt triggers 0 global recall calls.
    const inv0 = handleHook(
      { ...base, hookEventName: 'PreInvocation', invocationNum: 0, userPrompt: 'fix the test error in this file' },
      t0 + 500,
    );
    assert.deepEqual(inv0, {});

    // Entity prompt triggers 1 recall call and injects Relevant memory once.
    const inv1 = handleHook(
      { ...base, hookEventName: 'PreInvocation', invocationNum: 0, userPrompt: 'kết nối mcp kaggle tải dataset' },
      t0 + 1000,
    );
    const msg1 = inv1.injectSteps?.[0]?.systemMessage?.systemMessage || '';
    assert.match(msg1, /Relevant memory:/);
    assert.match(msg1, /kaggle-auth \[gotcha\]/);
    assert.match(msg1, /KAGGLE_API_TOKEN/);

    // Repeat turn deduplicates same recalled card and never stores raw prompt text in meta.json.
    const inv2 = handleHook(
      { ...base, hookEventName: 'PreInvocation', invocationNum: 0, userPrompt: 'kết nối mcp kaggle tải dataset' },
      t0 + 2000,
    );
    assert.deepEqual(inv2, {});
    const metaRaw = readFileSync(join(tmp, 'scratch', '.engram_sidebar', 'meta.json'), 'utf8');
    assert.equal(metaRaw.includes('kết nối'), false);
    assert.equal(metaRaw.includes('dataset'), false);
  } finally {
    if (prevGlobal === undefined) delete process.env.ENGRAM_GLOBAL_DIR;
    else process.env.ENGRAM_GLOBAL_DIR = prevGlobal;
    if (prevBin === undefined) delete process.env.ENGRAM_BIN;
    else process.env.ENGRAM_BIN = prevBin;
    rmSync(tmp, { recursive: true, force: true });
  }
});

test('Arm A1 injects Turn-0 routing card once when index.db exists', () => {
  const tmp = mkdtempSync(join(tmpdir(), 'eg-hook-a1-'));
  const prevArm = process.env.ENGRAM_STEER_ARM;
  const prevGlobal = process.env.ENGRAM_GLOBAL_DIR;
  try {
    process.env.ENGRAM_STEER_ARM = 'A1';
    process.env.ENGRAM_GLOBAL_DIR = join(tmp, 'global-engram');
    const repo = join(tmp, 'repo');
    mkdirSync(join(repo, '.engram'), { recursive: true });
    writeFileSync(join(repo, '.engram', 'index.db'), 'stub');
    const base = { conversationId: 'conv-a1', workspacePaths: [repo], artifactDirectoryPath: tmp, cwd: repo };
    const t0 = 1_700_000_000_000;

    const s0 = handleHook({ ...base, hookEventName: 'SessionStart' }, t0);
    const msg = s0.injectSteps?.[0]?.systemMessage?.systemMessage || '';
    assert.match(msg, /call_mcp_tool\(ServerName="engram"/);
    assert.match(msg, new RegExp(repo.replace(/[.*+?^${}()|[\]\\]/g, '\\$&')));

    // Subsequent PreInvocation invocationNum=0 does not re-inject routing card.
    const p0 = handleHook({ ...base, hookEventName: 'PreInvocation', invocationNum: 0 }, t0 + 500);
    assert.deepEqual(p0, {});
  } finally {
    if (prevArm === undefined) delete process.env.ENGRAM_STEER_ARM;
    else process.env.ENGRAM_STEER_ARM = prevArm;
    if (prevGlobal === undefined) delete process.env.ENGRAM_GLOBAL_DIR;
    else process.env.ENGRAM_GLOBAL_DIR = prevGlobal;
    rmSync(tmp, { recursive: true, force: true });
  }
});

test('Arm A2 defers post-edit reminder until verification command and tracks edited paths', () => {
  const tmp = mkdtempSync(join(tmpdir(), 'eg-hook-a2-'));
  const prevArm = process.env.ENGRAM_STEER_ARM;
  try {
    process.env.ENGRAM_STEER_ARM = 'A2';
    const repo = join(tmp, 'repo');
    mkdirSync(join(repo, '.engram'), { recursive: true });
    writeFileSync(join(repo, '.engram', 'index.db'), 'stub');
    const base = { conversationId: 'conv-a2', workspacePaths: [repo], artifactDirectoryPath: tmp, cwd: repo };
    const t0 = 1_700_000_000_000;

    handleHook({ ...base, hookEventName: 'SessionStart' }, t0);
    // Mid-edit burst does NOT fire hint immediately.
    handleHook(
      { ...base, hookEventName: 'PostToolUse', toolCall: { id: 'e1', name: 'edit_file', args: { Path: `${repo}/src/a.ts` } } },
      t0 + 1000,
    );
    assert.deepEqual(handleHook({ ...base, hookEventName: 'PreInvocation', invocationNum: 1 }, t0 + 1100), {});

    // Running verification command (`cargo test`) triggers copy-ready post-edit hint with exact file path.
    handleHook(
      { ...base, hookEventName: 'PostToolUse', toolCall: { id: 'v1', name: 'run_command', args: { CommandLine: 'cargo test' } } },
      t0 + 2000,
    );
    const inv = handleHook({ ...base, hookEventName: 'PreInvocation', invocationNum: 2 }, t0 + 2100);
    const msg = inv.injectSteps?.[0]?.systemMessage?.systemMessage || '';
    assert.match(msg, /"src\/a\.ts"/);
    assert.match(msg, /ToolName="reuse"/);
    assert.match(msg, /ToolName="impact"/);
  } finally {
    if (prevArm === undefined) delete process.env.ENGRAM_STEER_ARM;
    else process.env.ENGRAM_STEER_ARM = prevArm;
    rmSync(tmp, { recursive: true, force: true });
  }
});

test('Arm A3 Stop backstop fires once for unverified edits and respects continuationActive and reuse+impact clearance', () => {
  const tmp = mkdtempSync(join(tmpdir(), 'eg-hook-a3-'));
  const prevArm = process.env.ENGRAM_STEER_ARM;
  try {
    process.env.ENGRAM_STEER_ARM = 'A3';
    const repo = join(tmp, 'repo');
    mkdirSync(join(repo, '.engram'), { recursive: true });
    writeFileSync(join(repo, '.engram', 'index.db'), 'stub');
    const base = { conversationId: 'conv-a3', workspacePaths: [repo], artifactDirectoryPath: tmp, cwd: repo };
    const t0 = 1_700_000_000_000;

    handleHook({ ...base, hookEventName: 'SessionStart' }, t0);
    handleHook(
      { ...base, hookEventName: 'PostToolUse', toolCall: { id: 'e1', name: 'edit_file', args: { Path: `${repo}/src/b.py` } } },
      t0 + 1000,
    );

    const s1 = handleHook({ ...base, hookEventName: 'Stop', terminationReason: 'NO_TOOL_CALL', continuationActive: false }, t0 + 2000);
    assert.equal(s1.decision, 'continue');
    assert.match(s1.reason, /src\/b\.py/);

    // Same editSeq does not fire twice; continuationActive also blocks re-trigger.
    assert.deepEqual(
      handleHook({ ...base, hookEventName: 'Stop', terminationReason: 'NO_TOOL_CALL', continuationActive: true }, t0 + 2500),
      {},
    );
    assert.deepEqual(
      handleHook({ ...base, hookEventName: 'Stop', terminationReason: 'NO_TOOL_CALL', continuationActive: false }, t0 + 3000),
      {},
    );

    // New edit followed by reuse + impact clears Stop gate completely.
    handleHook(
      { ...base, hookEventName: 'PostToolUse', toolCall: { id: 'e2', name: 'edit_file', args: { Path: `${repo}/src/c.py` } } },
      t0 + 4000,
    );
    handleHook(
      { ...base, hookEventName: 'PostToolUse', toolCall: { id: 'r1', name: 'call_mcp_tool', args: { ServerName: 'engram', ToolName: 'reuse' } } },
      t0 + 5000,
    );
    handleHook(
      { ...base, hookEventName: 'PostToolUse', toolCall: { id: 'i1', name: 'call_mcp_tool', args: { ServerName: 'engram', ToolName: 'impact' } } },
      t0 + 6000,
    );
    assert.deepEqual(
      handleHook({ ...base, hookEventName: 'Stop', terminationReason: 'NO_TOOL_CALL', continuationActive: false }, t0 + 7000),
      {},
    );
  } finally {
    if (prevArm === undefined) delete process.env.ENGRAM_STEER_ARM;
    else process.env.ENGRAM_STEER_ARM = prevArm;
    rmSync(tmp, { recursive: true, force: true });
  }
});

test('Arm A4 PreToolUse redirects pure symbol rg with hits, allows 0-hit rg, and allows immediate retry', () => {
  const tmp = mkdtempSync(join(tmpdir(), 'eg-hook-a4-'));
  const prevArm = process.env.ENGRAM_STEER_ARM;
  const prevBin = process.env.ENGRAM_BIN;
  try {
    process.env.ENGRAM_STEER_ARM = 'A4';
    const repo = join(tmp, 'repo');
    mkdirSync(join(repo, '.engram'), { recursive: true });
    writeFileSync(join(repo, '.engram', 'index.db'), 'stub');

    const fakeEg = join(tmp, 'fake-eg.sh');
    writeFileSync(
      fakeEg,
      `#!/bin/sh
case "$*" in
  *"KnownSym"*)
    printf 'eg: search 1 hit\\n'
    printf 'src/lib.rs:12 KnownSym [callers=3]\\n'
    ;;
  *"MissingSym"*)
    printf 'eg: no-results\\n'
    ;;
  *"FuzzySym"*)
    printf 'src/lib.rs:8 function lib.FuzzySymExtra [callers=1]\\n'
    printf 'directives (1):\\n  key=FuzzySym\\n'
    ;;
esac
`,
    );
    chmodSync(fakeEg, 0o755);
    process.env.ENGRAM_BIN = fakeEg;

    const base = { conversationId: 'conv-a4', workspacePaths: [repo], artifactDirectoryPath: tmp, cwd: repo };
    const t0 = 1_700_000_000_000;
    handleHook({ ...base, hookEventName: 'SessionStart' }, t0);

    // A repository-wide probe cannot satisfy scoped or partial text searches.
    for (const args of [
      { Query: 'KnownSym', SearchPath: 'tests' },
      { Query: 'KnownSym', Includes: ['*.py'] },
      { Query: 'KnownSym', IsRegex: true },
      { Query: 'FuzzySym' },
    ]) {
      const probe = { name: 'grep_search', id: 'probe', args };
      assert.deepEqual(handleHook({ ...base, hookEventName: 'PreToolUse', toolCall: probe }, t0 + 100), {});
    }

    // Hit -> deny with inline results
    const d1 = handleHook(
      { ...base, hookEventName: 'PreToolUse', toolCall: { id: 'rg1', name: 'run_command', args: { CommandLine: 'rg KnownSym src/' } } },
      t0 + 1000,
    );
    assert.equal(d1.decision, 'deny');
    assert.match(d1.reason, /src\/lib\.rs:12 KnownSym/);

    // Immediate retry of same symbol -> allowed!
    const d1Retry = handleHook(
      { ...base, hookEventName: 'PreToolUse', toolCall: { id: 'rg2', name: 'run_command', args: { CommandLine: 'rg KnownSym src/' } } },
      t0 + 2000,
    );
    assert.deepEqual(d1Retry, {});

    // 0-hit symbol -> allowed immediately!
    const dMiss = handleHook(
      { ...base, hookEventName: 'PreToolUse', toolCall: { id: 'rg3', name: 'run_command', args: { CommandLine: 'rg MissingSym src/' } } },
      t0 + 3000,
    );
    assert.deepEqual(dMiss, {});
  } finally {
    if (prevArm === undefined) delete process.env.ENGRAM_STEER_ARM;
    else process.env.ENGRAM_STEER_ARM = prevArm;
    if (prevBin === undefined) delete process.env.ENGRAM_BIN;
    else process.env.ENGRAM_BIN = prevBin;
    rmSync(tmp, { recursive: true, force: true });
  }
});

test('Chained eg build && eg reuse && eg impact clears Stop gate and logs all eg kinds', () => {
  const tmp = mkdtempSync(join(tmpdir(), 'eg-hook-chain-'));
  const prevArm = process.env.ENGRAM_STEER_ARM;
  try {
    process.env.ENGRAM_STEER_ARM = 'A3';
    const repo = join(tmp, 'repo');
    mkdirSync(join(repo, '.engram'), { recursive: true });
    writeFileSync(join(repo, '.engram', 'index.db'), 'stub');
    const base = { conversationId: 'conv-chain', workspacePaths: [repo], artifactDirectoryPath: tmp, cwd: repo };
    const t0 = 1_700_000_000_000;

    handleHook({ ...base, hookEventName: 'SessionStart' }, t0);
    handleHook(
      { ...base, hookEventName: 'PostToolUse', toolCall: { id: 'e1', name: 'edit_file', args: { Path: `${repo}/src/b.py` } } },
      t0 + 1000,
    );
    handleHook(
      {
        ...base,
        hookEventName: 'PostToolUse',
        toolCall: { id: 'c1', name: 'run_command', args: { CommandLine: './target/release/eg build && ./target/release/eg reuse src/b.py --deep && ./target/release/eg impact --diff' } },
      },
      t0 + 2000,
    );
    assert.deepEqual(
      handleHook({ ...base, hookEventName: 'Stop', terminationReason: 'NO_TOOL_CALL', continuationActive: false }, t0 + 3000),
      {},
    );
    const rows = readFileSync(join(tmp, 'scratch/.engram_sidebar/ledger.jsonl'), 'utf8')
      .trim()
      .split('\n')
      .map((l) => JSON.parse(l));
    assert.deepEqual(
      rows.filter((r) => r.k.startsWith('eg:')).map((r) => r.k),
      ['eg:build', 'eg:reuse', 'eg:impact'],
    );
  } finally {
    if (prevArm === undefined) delete process.env.ENGRAM_STEER_ARM;
    else process.env.ENGRAM_STEER_ARM = prevArm;
    rmSync(tmp, { recursive: true, force: true });
  }
});

test('Default steerArm is A4 when ENGRAM_STEER_ARM and steer_arm file are unset', () => {
  const tmp = mkdtempSync(join(tmpdir(), 'eg-hook-default-arm-'));
  const prevArm = process.env.ENGRAM_STEER_ARM;
  const prevGlobal = process.env.ENGRAM_GLOBAL_DIR;
  try {
    delete process.env.ENGRAM_STEER_ARM;
    process.env.ENGRAM_GLOBAL_DIR = join(tmp, 'global-engram');
    const repo = join(tmp, 'repo');
    mkdirSync(join(repo, '.engram'), { recursive: true });
    writeFileSync(join(repo, '.engram', 'index.db'), 'stub');
    const s0 = handleHook({ conversationId: 'conv-def', workspacePaths: [repo], artifactDirectoryPath: tmp, cwd: repo, hookEventName: 'SessionStart' });
    assert.match(s0.injectSteps?.[0]?.systemMessage?.systemMessage || '', /call_mcp_tool\(ServerName="engram"/);
    const meta = JSON.parse(readFileSync(join(tmp, 'scratch/.engram_sidebar/meta.json'), 'utf8'));
    assert.equal(meta.steerArm, 'A4');
  } finally {
    if (prevArm === undefined) delete process.env.ENGRAM_STEER_ARM;
    else process.env.ENGRAM_STEER_ARM = prevArm;
    if (prevGlobal === undefined) delete process.env.ENGRAM_GLOBAL_DIR;
    else process.env.ENGRAM_GLOBAL_DIR = prevGlobal;
    rmSync(tmp, { recursive: true, force: true });
  }
});

test('Arm A5 catches same-error verify loop, spares progressive TDD, resets on eg:search, and keeps ledger text-free', () => {
  const tmp = mkdtempSync(join(tmpdir(), 'eg-hook-a5-r2-'));
  const prevArm = process.env.ENGRAM_STEER_ARM;
  const prevGlobal = process.env.ENGRAM_GLOBAL_DIR;
  try {
    process.env.ENGRAM_STEER_ARM = 'A5';
    process.env.ENGRAM_GLOBAL_DIR = join(tmp, 'global-engram');
    const repo = join(tmp, 'repo');
    mkdirSync(join(repo, '.engram'), { recursive: true });
    writeFileSync(join(repo, '.engram', 'index.db'), 'stub');
    const base = { conversationId: 'conv-a5-r2', workspacePaths: [repo], artifactDirectoryPath: tmp, cwd: repo };
    const t0 = 1_700_000_000_000;

    handleHook({ ...base, hookEventName: 'SessionStart' }, t0);
    for (let i = 1; i <= 3; i++) {
      handleHook(
        {
          ...base,
          hookEventName: 'PostToolUse',
          error: 'AssertionError: secret_token_xyz mismatch',
          toolCall: { id: `v${i}`, name: 'run_command', args: { CommandLine: 'pytest tests/billing.py' } },
        },
        t0 + i * 10000,
      );
    }
    const inv = handleHook({ ...base, hookEventName: 'PreInvocation', invocationNum: 1 }, t0 + 35000);
    const msg = inv.injectSteps?.[0]?.systemMessage?.systemMessage || '';
    assert.match(msg, /same verification command failed 3x with the same error/i);
    assert.equal(/[0-9a-f]{12}/.test(msg), false);

    // Privacy invariant: zero raw command or error text in ledger.jsonl.
    const ledgerRaw = readFileSync(join(tmp, 'scratch', '.engram_sidebar', 'ledger.jsonl'), 'utf8');
    assert.equal(ledgerRaw.includes('pytest tests/billing.py'), false);
    assert.equal(ledgerRaw.includes('secret_token_xyz'), false);

    // Cooldown suppresses 4th inside 300s.
    handleHook(
      {
        ...base,
        hookEventName: 'PostToolUse',
        error: 'AssertionError: secret_token_xyz mismatch',
        toolCall: { id: 'v4', name: 'run_command', args: { CommandLine: 'pytest tests/billing.py' } },
      },
      t0 + 45000,
    );
    assert.deepEqual(handleHook({ ...base, hookEventName: 'PreInvocation', invocationNum: 2 }, t0 + 46000), {});

    // Progressive TDD (changing error signatures across edits) produces 0 trigger.
    const tddBase = { conversationId: 'conv-a5-tdd', workspacePaths: [repo], artifactDirectoryPath: tmp, cwd: repo };
    handleHook({ ...tddBase, hookEventName: 'SessionStart' }, t0);
    for (const [i, err] of [[1, 'AssertionError: alpha'], [2, 'TypeError: beta'], [3, 'KeyError: gamma']]) {
      handleHook(
        { ...tddBase, hookEventName: 'PostToolUse', error: err, toolCall: { id: `tv${i}`, name: 'run_command', args: { CommandLine: 'pytest tdd.py' } } },
        t0 + i * 10000,
      );
      if (i < 3) {
        handleHook(
          { ...tddBase, hookEventName: 'PostToolUse', toolCall: { id: `te${i}`, name: 'edit_file', args: { Path: `${repo}/tdd.py` } } },
          t0 + i * 10000 + 2000,
        );
      }
    }
    const tddInv = handleHook({ ...tddBase, hookEventName: 'PreInvocation', invocationNum: 1 }, t0 + 35000);
    const tddMsg = tddInv.injectSteps?.[0]?.systemMessage?.systemMessage || '';
    assert.equal(tddMsg.includes('failed 3x'), false);

    // Reset on eg:search clears stuck counter.
    const rstBase = { conversationId: 'conv-a5-rst', workspacePaths: [repo], artifactDirectoryPath: tmp, cwd: repo };
    handleHook({ ...rstBase, hookEventName: 'SessionStart' }, t0);
    for (const i of [1, 2]) {
      handleHook(
        { ...rstBase, hookEventName: 'PostToolUse', error: 'panic: boom', toolCall: { id: `rv${i}`, name: 'run_command', args: { CommandLine: 'cargo test boom' } } },
        t0 + i * 10000,
      );
    }
    handleHook(
      { ...rstBase, hookEventName: 'PostToolUse', toolCall: { id: 'rs1', name: 'call_mcp_tool', args: { ServerName: 'engram', ToolName: 'search', Arguments: { terms: 'boom' } } } },
      t0 + 25000,
    );
    handleHook(
      { ...rstBase, hookEventName: 'PostToolUse', error: 'panic: boom', toolCall: { id: 'rv3', name: 'run_command', args: { CommandLine: 'cargo test boom' } } },
      t0 + 30000,
    );
    assert.deepEqual(handleHook({ ...rstBase, hookEventName: 'PreInvocation', invocationNum: 1 }, t0 + 35000), {});
  } finally {
    if (prevArm === undefined) delete process.env.ENGRAM_STEER_ARM;
    else process.env.ENGRAM_STEER_ARM = prevArm;
    if (prevGlobal === undefined) delete process.env.ENGRAM_GLOBAL_DIR;
    else process.env.ENGRAM_GLOBAL_DIR = prevGlobal;
    rmSync(tmp, { recursive: true, force: true });
  }
});

test('stale-ref self-heal surfaces post-edit stale notes, recall footer, and <=1 broken-ref drain per session', () => {
  const tmp = mkdtempSync(join(tmpdir(), 'eg-hook-stale-'));
  const repo = join(tmp, 'repo');
  const art = join(tmp, 'art');
  const globalDir = join(tmp, 'global');
  const stub = join(tmp, 'eg-stub');
  mkdirSync(join(repo, '.engram'), { recursive: true });
  mkdirSync(art, { recursive: true });
  mkdirSync(globalDir, { recursive: true });
  writeFileSync(join(repo, '.engram', 'index.db'), 'idx');
  writeFileSync(join(repo, '.engram', 'memory.db'), 'mem');
  writeFileSync(
    stub,
    `#!/usr/bin/env bash
args="$*"
if [[ "$args" == *"--kind directive"* ]]; then
  exit 0
elif [[ "$args" == *"--ref src/a.rs"* ]]; then
  echo "key=mod-a [gotcha] [stale-ref] [modified-ref] (42B) refs=src/a.rs: anchor changed"
elif [[ "$args" == *"--stale --compact --limit 5"* ]]; then
  echo "key=broken-one [gotcha] [stale-ref] [broken-ref] (40B) refs=src/gone.rs: file missing"
  echo "key=broken-two [gotcha] [stale-ref] [broken-ref] (40B) refs=src/gone2.rs: file missing"
  echo "key=mod-only [fact] [stale-ref] [modified-ref] (30B) refs=src/m.rs: changed"
elif [[ "$args" == *"mem query --compact --limit 2"* ]]; then
  echo "key=recalled-stale [fact] [stale-ref] [modified-ref] (30B) refs=src/x.rs: recalled note"
fi
`,
  );
  chmodSync(stub, 0o755);

  const prevBin = process.env.ENGRAM_BIN;
  const prevGlobal = process.env.ENGRAM_GLOBAL_DIR;
  const prevArm = process.env.ENGRAM_STEER_ARM;
  process.env.ENGRAM_BIN = stub;
  process.env.ENGRAM_GLOBAL_DIR = globalDir;
  process.env.ENGRAM_STEER_ARM = 'A4';

  try {
    const base = { conversationId: 'conv-stale', workspacePaths: [repo], artifactDirectoryPath: art, cwd: repo };
    const t0 = 1_700_000_000_000;
    handleHook({ ...base, hookEventName: 'SessionStart' }, t0);

    // Turn 0: recall footer + at most 1 broken-ref note drained.
    const inv0 = handleHook(
      { ...base, hookEventName: 'PreInvocation', invocationNum: 0, lastUserInput: 'Check `alpha_widget` parser behavior' },
      t0 + 1000,
    );
    const msg0 = inv0.injectSteps?.[0]?.systemMessage?.systemMessage || '';
    assert.match(msg0, /Verify \[stale-ref\] note\(s\)/);
    assert.match(msg0, /Orphaned memory note with missing ref/);
    assert.match(msg0, /key=broken-one/);
    assert.doesNotMatch(msg0, /key=broken-two/);

    // Subsequent Turn 0 does not re-drain broken notes.
    const inv0b = handleHook(
      { ...base, hookEventName: 'PreInvocation', invocationNum: 0, lastUserInput: 'Another turn' },
      t0 + 2000,
    );
    assert.doesNotMatch(inv0b.injectSteps?.[0]?.systemMessage?.systemMessage || '', /Orphaned memory note/);

    // Edit src/a.rs, verify -> folds mod-a stale note into post-edit reminder.
    handleHook(
      { ...base, hookEventName: 'PostToolUse', toolCall: { id: 'e1', name: 'edit_file', args: { Path: `${repo}/src/a.rs` } } },
      t0 + 3000,
    );
    handleHook(
      { ...base, hookEventName: 'PostToolUse', toolCall: { id: 'v1', name: 'run_command', args: { CommandLine: 'cargo test alpha' } } },
      t0 + 4000,
    );
    const inv1 = handleHook({ ...base, hookEventName: 'PreInvocation', invocationNum: 1 }, t0 + 5000);
    const msg1 = inv1.injectSteps?.[0]?.systemMessage?.systemMessage || '';
    assert.match(msg1, /Stale memory note\(s\) anchored to edited files/);
    assert.match(msg1, /key=mod-a/);

    // Repeat edit on src/a.rs -> mod-a is deduplicated via staleMemRemindedKeys.
    handleHook(
      { ...base, hookEventName: 'PostToolUse', toolCall: { id: 'e2', name: 'edit_file', args: { Path: `${repo}/src/a.rs` } } },
      t0 + 6000,
    );
    handleHook(
      { ...base, hookEventName: 'PostToolUse', toolCall: { id: 'v2', name: 'run_command', args: { CommandLine: 'cargo test alpha' } } },
      t0 + 7000,
    );
    const inv2 = handleHook({ ...base, hookEventName: 'PreInvocation', invocationNum: 1 }, t0 + 8000);
    assert.doesNotMatch(inv2.injectSteps?.[0]?.systemMessage?.systemMessage || '', /key=mod-a/);
  } finally {
    if (prevBin === undefined) delete process.env.ENGRAM_BIN;
    else process.env.ENGRAM_BIN = prevBin;
    if (prevGlobal === undefined) delete process.env.ENGRAM_GLOBAL_DIR;
    else process.env.ENGRAM_GLOBAL_DIR = prevGlobal;
    if (prevArm === undefined) delete process.env.ENGRAM_STEER_ARM;
    else process.env.ENGRAM_STEER_ARM = prevArm;
    rmSync(tmp, { recursive: true, force: true });
  }
});
