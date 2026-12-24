import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join, resolve } from 'node:path';
import { test } from 'node:test';
import { fileURLToPath } from 'node:url';
import { handleHook } from './hook.mjs';
import { DIRECTIVE_CAPTURE_HINT } from '../shared/steer.mjs';

// Inside a commit hook these point at the real repository, and `git init` would reconfigure it.
for (const key of Object.keys(process.env)) if (key.startsWith('GIT_')) delete process.env[key];

const HERE = dirname(fileURLToPath(import.meta.url));
const REAL_EG_BIN = resolve(HERE, '../../../../target/release/eg');

function setupEnv() {
  assert.equal(existsSync(REAL_EG_BIN), true, `missing release binary at ${REAL_EG_BIN}`);
  const root = mkdtempSync(join(tmpdir(), 'eg-hook-e2e-'));
  const repo = join(root, 'repo');
  const globalDir = join(root, 'global-engram');
  const art1 = join(root, 'art-1');
  const art2 = join(root, 'art-2');
  mkdirSync(repo, { recursive: true });
  mkdirSync(globalDir, { recursive: true });
  mkdirSync(art1, { recursive: true });
  mkdirSync(art2, { recursive: true });
  // Initialize git repo so `--root` / `eg` treats `repo` as a valid repository root.
  const gitInit = spawnSync('git', ['init', '-q'], { cwd: repo, encoding: 'utf8' });
  assert.equal(gitInit.status, 0, gitInit.stderr);
  return { root, repo, globalDir, art1, art2 };
}

function runEg(repo, globalDir, args) {
  return spawnSync(REAL_EG_BIN, ['--root', repo, '--no-journal', ...args], {
    cwd: repo,
    env: { ...process.env, ENGRAM_GLOBAL_DIR: globalDir },
    encoding: 'utf8',
    timeout: 15000,
  });
}

function withHookEnv(globalDir, fn) {
  const prevBin = process.env.ENGRAM_BIN;
  const prevGlobal = process.env.ENGRAM_GLOBAL_DIR;
  process.env.ENGRAM_BIN = REAL_EG_BIN;
  process.env.ENGRAM_GLOBAL_DIR = globalDir;
  try {
    return fn();
  } finally {
    if (prevBin === undefined) delete process.env.ENGRAM_BIN;
    else process.env.ENGRAM_BIN = prevBin;
    if (prevGlobal === undefined) delete process.env.ENGRAM_GLOBAL_DIR;
    else process.env.ENGRAM_GLOBAL_DIR = prevGlobal;
  }
}

test('S1: Kaggle / .zshrc.secrets full lifecycle from cue hint to real write and cross-session recall', () => {
  const { root, repo, globalDir, art1, art2 } = setupEnv();
  try {
    withHookEnv(globalDir, () => {
      const base1 = {
        conversationId: 'conv-s1-a',
        workspacePaths: [repo],
        artifactDirectoryPath: art1,
        cwd: repo,
      };
      const t0 = 1_700_000_000_000;
      assert.deepEqual(handleHook({ ...base1, hookEventName: 'SessionStart' }, t0), {});

      const pre1 = handleHook(
        {
          ...base1,
          hookEventName: 'PreInvocation',
          invocationNum: 0,
          userPrompt: 'có API_TOKEN trong .zshrc.secrets mà?',
        },
        t0 + 1000,
      );
      const msg1 = pre1.injectSteps?.[0]?.systemMessage?.systemMessage || '';
      assert.equal(msg1.includes(DIRECTIVE_CAPTURE_HINT), true, `expected DIRECTIVE_CAPTURE_HINT in: ${msg1}`);

      const writeRes = runEg(repo, globalDir, [
        'mem',
        'write',
        'kaggle-auth',
        '--global',
        '--kind',
        'gotcha',
        '--tags',
        'kaggle mcp auth',
        '--body',
        'source ~/.zshrc.secrets for KAGGLE_API_TOKEN',
      ]);
      assert.equal(writeRes.status, 0, `${writeRes.stdout}\n${writeRes.stderr}`);

      // New conversation recalls the global gotcha on a Vietnamese Kaggle MCP prompt.
      const base2 = {
        conversationId: 'conv-s1-b',
        workspacePaths: [repo],
        artifactDirectoryPath: art2,
        cwd: repo,
      };
      assert.deepEqual(handleHook({ ...base2, hookEventName: 'SessionStart' }, t0 + 2000), {});
      const pre2 = handleHook(
        {
          ...base2,
          hookEventName: 'PreInvocation',
          invocationNum: 0,
          userPrompt: 'kết nối mcp kaggle tải dataset giúp tôi',
        },
        t0 + 3000,
      );
      const msg2 = pre2.injectSteps?.[0]?.systemMessage?.systemMessage || '';
      assert.match(msg2, /^Relevant memory:\n/);
      assert.equal(msg2.includes('agent-authored notes, candidates only, never proof'), true, msg2);
      assert.equal(msg2.includes('kaggle-auth'), true, `expected kaggle-auth in: ${msg2}`);
      assert.equal(msg2.includes('KAGGLE_API_TOKEN'), true, `expected KAGGLE_API_TOKEN in: ${msg2}`);
    });
  } finally {
    rmSync(root, { recursive: true, force: true });
  }
});

test('S2: Local gotcha + local-shadows-global + -- CLI flag safety', () => {
  const { root, repo, globalDir, art1, art2 } = setupEnv();
  try {
    const gDocker = runEg(repo, globalDir, [
      'mem',
      'write',
      'docker-build',
      '--global',
      '--kind',
      'gotcha',
      '--tags',
      'docker platform',
      '--body',
      'GLOBAL_DOCKER_NOTE_SHOULD_BE_SHADOWED linux amd64',
    ]);
    assert.equal(gDocker.status, 0, gDocker.stderr);

    const lDocker = runEg(repo, globalDir, [
      'mem',
      'write',
      'docker-build',
      '--kind',
      'gotcha',
      '--tags',
      'docker platform',
      '--body',
      'LOCAL_DOCKER_NOTE_APPLE_SILICON use --platform linux/amd64',
    ]);
    assert.equal(lDocker.status, 0, lDocker.stderr);

    const lVpn = runEg(repo, globalDir, [
      'mem',
      'write',
      'staging-vpn',
      '--kind',
      'gotcha',
      '--tags',
      'staging vpn',
      '--body',
      'use sshuttle port 5433',
    ]);
    assert.equal(lVpn.status, 0, lVpn.stderr);

    // Verify `--` stops clap option parsing for `--platform` (exit 0 or 1, never exit 2).
    const cliFlagSafety = runEg(repo, globalDir, [
      'mem',
      'query',
      '--compact',
      '--limit',
      '2',
      '--max-bytes',
      '384',
      '--',
      'linux amd64 docker --platform staging vpn',
    ]);
    assert.notEqual(cliFlagSafety.status, 2, `clap rejected --platform: ${cliFlagSafety.stderr}`);

    withHookEnv(globalDir, () => {
      const t0 = 1_700_000_100_000;
      const base1 = {
        conversationId: 'conv-s2-vpn',
        workspacePaths: [repo],
        artifactDirectoryPath: art1,
        cwd: repo,
      };
      handleHook({ ...base1, hookEventName: 'SessionStart' }, t0);
      const preVpn = handleHook(
        {
          ...base1,
          hookEventName: 'PreInvocation',
          invocationNum: 0,
          userPrompt: 'connect staging vpn',
        },
        t0 + 1000,
      );
      const msgVpn = preVpn.injectSteps?.[0]?.systemMessage?.systemMessage || '';
      assert.equal(msgVpn.includes('staging-vpn'), true, `missing staging-vpn: ${msgVpn}`);
      assert.equal(msgVpn.includes('use sshuttle port 5433'), true, `missing sshuttle body: ${msgVpn}`);

      const base2 = {
        conversationId: 'conv-s2-docker',
        workspacePaths: [repo],
        artifactDirectoryPath: art2,
        cwd: repo,
      };
      handleHook({ ...base2, hookEventName: 'SessionStart' }, t0 + 2000);
      const preDocker = handleHook(
        {
          ...base2,
          hookEventName: 'PreInvocation',
          invocationNum: 0,
          userPrompt: 'docker --platform linux/amd64',
        },
        t0 + 3000,
      );
      const msgDocker = preDocker.injectSteps?.[0]?.systemMessage?.systemMessage || '';
      assert.equal(msgDocker.includes('docker-build'), true, `missing docker-build: ${msgDocker}`);
      assert.equal(msgDocker.includes('LOCAL_DOCKER_NOTE_APPLE_SILICON'), true, `missing local docker-build: ${msgDocker}`);
      assert.equal(msgDocker.includes('GLOBAL_DOCKER_NOTE_SHOULD_BE_SHADOWED'), false, `global shadowed note leaked: ${msgDocker}`);
    });
  } finally {
    rmSync(root, { recursive: true, force: true });
  }
});

test('S3: Zero-noise chitchat returns empty {} with 0 recall injections', () => {
  const { root, repo, globalDir, art1 } = setupEnv();
  try {
    // Seed a note so the DB exists and would be queried if chitchat wasn't filtered.
    const seed = runEg(repo, globalDir, [
      'mem',
      'write',
      'seed-note',
      '--kind',
      'fact',
      '--body',
      'unrelated project fact',
    ]);
    assert.equal(seed.status, 0, seed.stderr);

    withHookEnv(globalDir, () => {
      const base = {
        conversationId: 'conv-s3',
        workspacePaths: [repo],
        artifactDirectoryPath: art1,
        cwd: repo,
      };
      const t0 = 1_700_000_200_000;
      handleHook({ ...base, hookEventName: 'SessionStart' }, t0);
      for (const [idx, prompt] of ['hôm nay thời tiết thế nào', 'cảm ơn bạn rất nhiều'].entries()) {
        const res = handleHook(
          { ...base, hookEventName: 'PreInvocation', invocationNum: 0, userPrompt: prompt },
          t0 + (idx + 1) * 1000,
        );
        assert.deepEqual(res, {}, `chitchat prompt injected unexpected step: ${prompt}`);
      }
    });
  } finally {
    rmSync(root, { recursive: true, force: true });
  }
});

test('S4: Directive + recall co-existence, dedup, rev-2 re-injection, and meta.json privacy', () => {
  const { root, repo, globalDir, art1 } = setupEnv();
  try {
    const dirRes = runEg(repo, globalDir, [
      'mem',
      'write',
      'always-concise',
      '--global',
      '--kind',
      'directive',
      '--tags',
      'always',
      '--body',
      'DO: reply concisely with exact metrics',
    ]);
    assert.equal(dirRes.status, 0, dirRes.stderr);

    const rev1Res = runEg(repo, globalDir, [
      'mem',
      'write',
      'kaggle-auth',
      '--global',
      '--kind',
      'gotcha',
      '--tags',
      'kaggle mcp auth',
      '--body',
      'source ~/.zshrc.secrets for KAGGLE_API_TOKEN v1',
    ]);
    assert.equal(rev1Res.status, 0, rev1Res.stderr);

    withHookEnv(globalDir, () => {
      const base = {
        conversationId: 'conv-s4',
        workspacePaths: [repo],
        artifactDirectoryPath: art1,
        cwd: repo,
      };
      const t0 = 1_700_000_300_000;
      handleHook({ ...base, hookEventName: 'SessionStart' }, t0);

      const prompt = 'kết nối mcp kaggle tải dataset giúp tôi';
      const pre1 = handleHook(
        { ...base, hookEventName: 'PreInvocation', invocationNum: 0, userPrompt: prompt },
        t0 + 1000,
      );
      const msg1 = pre1.injectSteps?.[0]?.systemMessage?.systemMessage || '';
      assert.equal(msg1.includes('Active user directives:'), true, msg1);
      assert.equal(msg1.includes('always-concise'), true, msg1);
      assert.equal(msg1.includes('Relevant memory:'), true, msg1);
      assert.equal(msg1.includes('kaggle-auth'), true, msg1);

      const [, recallSection = ''] = msg1.split('Relevant memory:');
      assert.equal(recallSection.includes('always-concise'), false, `directive duplicated in Relevant memory: ${msg1}`);

      // Repeat turn is deduplicated.
      const pre2 = handleHook(
        { ...base, hookEventName: 'PreInvocation', invocationNum: 0, userPrompt: prompt },
        t0 + 2000,
      );
      assert.deepEqual(pre2, {});

      // Update kaggle-auth to rev 2 -> next turn re-injects updated card.
      const rev2Res = runEg(repo, globalDir, [
        'mem',
        'write',
        'kaggle-auth',
        '--global',
        '--kind',
        'gotcha',
        '--tags',
        'kaggle mcp auth',
        '--body',
        'source ~/.zshrc.secrets for KAGGLE_API_TOKEN v2',
      ]);
      assert.equal(rev2Res.status, 0, rev2Res.stderr);

      const pre3 = handleHook(
        { ...base, hookEventName: 'PreInvocation', invocationNum: 0, userPrompt: prompt },
        t0 + 3000,
      );
      const msg3 = pre3.injectSteps?.[0]?.systemMessage?.systemMessage || '';
      assert.equal(msg3.includes('KAGGLE_API_TOKEN v2'), true, `rev 2 card not re-injected: ${msg3}`);
      assert.equal(msg3.includes('always-concise'), false, `unchanged directive re-injected: ${msg3}`);

      const metaRaw = readFileSync(join(art1, 'scratch', '.engram_sidebar', 'meta.json'), 'utf8');
      for (const word of ['kết nối', 'dataset', 'giúp tôi']) {
        assert.equal(metaRaw.includes(word), false, `raw prompt word "${word}" leaked into meta.json`);
      }
    });
  } finally {
    rmSync(root, { recursive: true, force: true });
  }
});

test('S5: Provider secret rejection (exit 2) vs safe env guidance (exit 0)', () => {
  const { root, repo, globalDir } = setupEnv();
  try {
    // Construct synthetic provider tokens dynamically so no literal secret prefixes appear in source.
    const syntheticSecrets = [
      ['KGAT', '_', 'a1b2c3d4e5f6g7h8i9j0k1l2'].join(''),
      ['AI', 'za', 'SyA1b2C3d4E5f6G7h8I9j0K1l2M3n4O5p6'].join(''),
      ['hf', '_', 'aBcDeFgHiJkLmNoPqRsTuVwXyZ01'].join(''),
      ['glpat', '-', 'aBcDeFgHiJkLmNoPqRsT12'].join(''),
      ['sk', '_live_', '1234567890abcdef1234'].join(''),
      ['npm', '_', 'aBcDeFgHiJkLmNoPqRsTuVwXyZ01'].join(''),
      ['pypi', '-', 'AgEIcHlwaS5vcmcCJDEyMzQ1Njc4'].join(''),
    ];
    for (const [idx, token] of syntheticSecrets.entries()) {
      const res = runEg(repo, globalDir, [
        'mem',
        'write',
        `secret-${idx}`,
        '--kind',
        'gotcha',
        '--body',
        `token=${token}`,
      ]);
      assert.equal(res.status, 2, `expected exit 2 for secret-${idx}, got ${res.status}: ${res.stderr}`);
    }

    const safeGuidance = [
      ['kaggle-env', 'source ~/.zshrc.secrets for KAGGLE_API_TOKEN'],
      ['gemini-env', 'export GEMINI_API_KEY from ~/.zshrc.secrets'],
      ['stripe-env', 'load STRIPE_SECRET_KEY from 1Password vault'],
    ];
    for (const [key, body] of safeGuidance) {
      const res = runEg(repo, globalDir, [
        'mem',
        'write',
        key,
        '--kind',
        'gotcha',
        '--body',
        body,
      ]);
      assert.equal(res.status, 0, `expected exit 0 for ${key}, got ${res.status}: ${res.stderr}`);
    }
  } finally {
    rmSync(root, { recursive: true, force: true });
  }
});
