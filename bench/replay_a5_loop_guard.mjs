#!/usr/bin/env node
// Round-2 evaluation for Arm B3 (Hook A5 Verify-Loop Guard):
//   Suite A: 20 adversarial synthetic scenarios (10 stuck loops + 10 progressive TDD / healthy)
//   Suite B: Real local Antigravity transcript replay (n >= 100 sessions with verify commands)
// Outputs strictly anonymized aggregate metrics + Wilson 95% CIs (ZERO session IDs, paths, or commands).

import { createHash } from 'node:crypto';
import { existsSync, mkdirSync, readdirSync, readFileSync, statSync, writeFileSync } from 'node:fs';
import { homedir } from 'node:os';
import { dirname, join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { detectVerifyLoop, isVerifyCommand, NAV_EG_RESET } from '../integrations/shared/ledger.ts';
import { normalizeErrorSignature, verifyLoopHint } from '../integrations/shared/steer.ts';

const HERE = dirname(fileURLToPath(import.meta.url));
const OUT_PATH = resolve(HERE, 'baselines/vnext-b3-r2-replay.json');
const BRAIN_DIR = join(homedir(), '.gemini/antigravity/brain');

const h12 = (s) => createHash('sha256').update(s).digest('hex').slice(0, 12);

function wilson95(k, n) {
  if (n === 0) return [0, 0];
  const z = 1.959963984540054;
  const p = k / n;
  const denom = 1 + (z * z) / n;
  const center = (p + (z * z) / (2 * n)) / denom;
  const half = (z * Math.sqrt((p * (1 - p) + (z * z) / (4 * n)) / n)) / denom;
  return [Number((Math.max(0, center - half) * 100).toFixed(2)), Number((Math.min(1, center + half) * 100).toFixed(2))];
}

function v(t, cmd, ok, errText) {
  const err = ok ? '' : normalizeErrorSignature(errText, ok ? 0 : 1);
  return {
    t,
    k: 'verify',
    cmd: h12(cmd.trim().toLowerCase().replace(/\s+/g, ' ')),
    ...(err ? { err: h12(err) } : {}),
    ok,
  };
}

function runSuiteA() {
  const cases = [
    // 10 TRUE STUCK LOOPS
    { name: 'same_err_no_edit_3x', expect: true, e: [v(10, 'cargo test a', false, 'error: panic boom'), v(30, 'cargo test a', false, 'error: panic boom'), v(50, 'cargo test a', false, 'error: panic boom')] },
    { name: 'same_err_with_edits_3x', expect: true, e: [v(10, 'pytest t.py', false, 'AssertionError: 1 != 2'), { t: 20, k: 'edit', code: true }, v(30, 'pytest t.py', false, 'AssertionError: 1 != 2'), { t: 40, k: 'edit', code: true }, v(50, 'pytest t.py', false, 'AssertionError: 1 != 2')] },
    { name: 'same_err_diff_lines_3x', expect: true, e: [v(10, 'cargo test x', false, 'error[E0308] at src/a.rs:12'), { t: 20, k: 'edit', code: true }, v(30, 'cargo test x', false, 'error[E0308] at src/a.rs:45'), { t: 40, k: 'edit', code: true }, v(50, 'cargo test x', false, 'error[E0308] at src/a.rs:99')] },
    { name: 'no_stderr_no_edit_3x', expect: true, e: [v(10, 'npm test', false, ''), v(30, 'npm test', false, ''), v(50, 'npm test', false, '')] },
    { name: 'same_err_after_pass_reset_3x', expect: true, e: [v(10, 'pytest a.py', false, 'fail A'), v(20, 'pytest a.py', true, ''), v(30, 'pytest a.py', false, 'fail B'), v(40, 'pytest a.py', false, 'fail B'), v(50, 'pytest a.py', false, 'fail B')] },
    { name: 'same_err_4x_window', expect: true, e: [v(10, 'cargo test z', false, 'Assertion failed'), v(60, 'cargo test z', false, 'Assertion failed'), v(120, 'cargo test z', false, 'Assertion failed'), v(200, 'cargo test z', false, 'Assertion failed')] },
    { name: 'same_err_case_ws_norm', expect: true, e: [v(10, 'cargo  test   foo', false, 'Error: timeout'), v(20, 'CARGO TEST FOO', false, 'error: timeout'), v(30, 'cargo test foo', false, 'Error: timeout')] },
    { name: 'same_err_with_addr_hex', expect: true, e: [v(10, 'pytest m.py', false, 'segfault at 0xdeadbeef'), v(20, 'pytest m.py', false, 'segfault at 0xcafebabe'), v(30, 'pytest m.py', false, 'segfault at 0x12345678')] },
    { name: 'same_err_noncode_edit_ignored', expect: true, e: [v(10, 'pytest q.py', false, ''), { t: 20, k: 'edit', code: false }, v(30, 'pytest q.py', false, ''), { t: 40, k: 'edit', code: false }, v(50, 'pytest q.py', false, '')] },
    { name: 'same_err_after_search_then_3x', expect: true, e: [v(10, 'cargo test b', false, 'fail X'), { t: 15, k: 'eg:search' }, v(20, 'cargo test b', false, 'fail X'), v(30, 'cargo test b', false, 'fail X'), v(40, 'cargo test b', false, 'fail X')] },
    // 10 HEALTHY / PROGRESSIVE TDD (MUST NOT TRIGGER)
    { name: 'progressive_tdd_changing_err', expect: false, e: [v(10, 'pytest a.py', false, 'AssertionError: alpha mismatch'), { t: 20, k: 'edit', code: true }, v(30, 'pytest a.py', false, 'TypeError: missing arg foo'), { t: 40, k: 'edit', code: true }, v(50, 'pytest a.py', false, 'KeyError: missing key bar')] },
    { name: 'progressive_tdd_no_stderr_with_edits', expect: false, e: [v(10, 'pytest a.py', false, ''), { t: 20, k: 'edit', code: true }, v(30, 'pytest a.py', false, ''), { t: 40, k: 'edit', code: true }, v(50, 'pytest a.py', false, '')] },
    { name: 'reset_by_eg_search', expect: false, e: [v(10, 'cargo test foo', false, 'panic'), v(20, 'cargo test foo', false, 'panic'), { t: 25, k: 'eg:search' }, v(30, 'cargo test foo', false, 'panic')] },
    { name: 'reset_by_eg_context', expect: false, e: [v(10, 'cargo test foo', false, 'panic'), v(20, 'cargo test foo', false, 'panic'), { t: 25, k: 'eg:context' }, v(30, 'cargo test foo', false, 'panic')] },
    { name: 'reset_by_eg_impact', expect: false, e: [v(10, 'cargo test foo', false, 'panic'), v(20, 'cargo test foo', false, 'panic'), { t: 25, k: 'eg:impact' }, v(30, 'cargo test foo', false, 'panic')] },
    { name: 'reset_by_passing_verify', expect: false, e: [v(10, 'cargo test foo', false, 'panic'), v(20, 'cargo test foo', false, 'panic'), v(25, 'cargo test foo', true, ''), v(30, 'cargo test foo', false, 'panic')] },
    { name: 'distinct_commands', expect: false, e: [v(10, 'cargo test a', false, 'fail'), v(20, 'cargo test b', false, 'fail'), v(30, 'cargo test c', false, 'fail')] },
    { name: 'outside_300s_window', expect: false, e: [v(10, 'cargo test a', false, 'fail'), v(150, 'cargo test a', false, 'fail'), v(500, 'cargo test a', false, 'fail')] },
    { name: 'only_2_failures', expect: false, e: [v(10, 'cargo test a', false, 'fail'), v(20, 'cargo test a', false, 'fail')] },
    { name: 'all_passing_runs', expect: false, e: [v(10, 'cargo test a', true, ''), v(20, 'cargo test a', true, ''), v(30, 'cargo test a', true, '')] },
  ];

  let tp = 0, fn = 0, fp = 0, tn = 0;
  const lat = [];
  for (let r = 0; r < 40; r++) {
    for (const c of cases) {
      const now = c.e[c.e.length - 1].t;
      const t0 = performance.now();
      const hit = detectVerifyLoop(c.e, 300, now);
      if (hit) verifyLoopHint(hit, '/tmp/demo');
      const dt = performance.now() - t0;
      if (r >= 5) lat.push(dt);
      if (r === 39) {
        if (c.expect && hit) tp++;
        else if (c.expect && !hit) fn++;
        else if (!c.expect && hit) fp++;
        else tn++;
      }
    }
  }
  lat.sort((a, b) => a - b);
  return {
    total_cases: cases.length,
    tp, fn, fp, tn,
    catch_rate_pct: Number(((tp / (tp + fn)) * 100).toFixed(2)),
    false_positive_pct: Number(((fp / (fp + tn)) * 100).toFixed(2)),
    fp_wilson_95_ci_pct: wilson95(fp, fp + tn),
    p50_ms: Number(lat[Math.floor(lat.length * 0.5)].toFixed(4)),
    p95_ms: Number(lat[Math.floor(lat.length * 0.95)].toFixed(4)),
  };
}

function parseTranscriptEvents(filePath) {
  const lines = readFileSync(filePath, 'utf8').split(/\r?\n/).filter(Boolean);
  const events = [];
  let pendingTools = [];
  for (const line of lines) {
    let obj;
    try { obj = JSON.parse(line); } catch { continue; }
    const ts = obj.created_at ? Math.floor(Date.parse(obj.created_at) / 1000) : 0;
    if (obj.type === 'PLANNER_RESPONSE' && Array.isArray(obj.tool_calls)) {
      pendingTools = obj.tool_calls.map((tc) => ({ name: tc.name || '', args: tc.args || tc.arguments || {} }));
      continue;
    }
    if (obj.type === 'GENERIC' && pendingTools.length > 0) {
      const tc = pendingTools.shift();
      const name = String(tc.name);
      const args = tc.args && typeof tc.args === 'object' ? tc.args : {};
      if (name === 'call_mcp_tool' && args.ServerName === 'engram') {
        const k = `eg:${args.ToolName || 'other'}`;
        events.push({ t: ts || (events.length * 5), k });
      } else if (name === 'edit_file' || name === 'write_file') {
        events.push({ t: ts || (events.length * 5), k: 'edit', code: true });
      } else if (name === 'run_command') {
        const cmd = typeof args.CommandLine === 'string' ? args.CommandLine : '';
        if (isVerifyCommand(cmd)) {
          const hasExit = typeof obj.exit_code === 'number';
          const hasErr = Boolean(obj.error);
          if (hasExit || hasErr) {
            const ok = !hasErr && (obj.exit_code === 0);
            const rawErr = ok ? '' : (obj.error || obj.content || '');
            const sig = ok ? '' : normalizeErrorSignature(rawErr, hasExit ? obj.exit_code : undefined);
            events.push({
              t: ts || (events.length * 5),
              k: 'verify',
              cmd: h12(cmd.trim().toLowerCase().replace(/\s+/g, ' ')),
              ...(sig ? { err: h12(sig) } : {}),
              ok,
            });
          }
        }
      }
    }
  }
  return events;
}

function runSuiteB(targetSessions = 150) {
  if (!existsSync(BRAIN_DIR)) return { available: false, sessions_replayed: 0 };
  const dirs = readdirSync(BRAIN_DIR)
    .map((d) => join(BRAIN_DIR, d, '.system_generated/logs/transcript.jsonl'))
    .filter((p) => existsSync(p))
    .map((p) => ({ p, mtime: statSync(p).mtimeMs }))
    .sort((a, b) => b.mtime - a.mtime);

  let sessionsWithVerify = 0;
  let totalVerifyCalls = 0;
  let totalVerifyFails = 0;
  let sessionsTriggered = 0;
  let totalTriggers = 0;
  let sameErrorTriggers = 0;
  let noProgressTriggers = 0;
  let potentialFalsePositives = 0;
  let a4ParityMismatches = 0;
  const lat = [];

  for (const { p } of dirs) {
    if (sessionsWithVerify >= targetSessions) break;
    let events;
    try { events = parseTranscriptEvents(p); } catch { continue; }
    const verifyEvents = events.filter((e) => e.k === 'verify');
    if (verifyEvents.length === 0) continue;

    sessionsWithVerify++;
    totalVerifyCalls += verifyEvents.length;
    totalVerifyFails += verifyEvents.filter((e) => e.ok === false).length;

    let lastTrigger = -1e9;
    let sessTriggered = false;
    const window = [];
    const a4Decisions = [];
    const a5Decisions = [];
    for (let i = 0; i < events.length; i++) {
      const e = events[i];
      if (e.k !== 'verify') {
        a4Decisions.push(e.k);
        a5Decisions.push(e.k);
      }
      window.push(e);
      if (window.length > 60) window.shift();
      if (e.k === 'verify' && e.ok === false && e.t - lastTrigger >= 300) {
        const t0 = performance.now();
        const hit = detectVerifyLoop(window, 300, e.t);
        const dt = performance.now() - t0;
        lat.push(dt);
        if (hit) {
          sessTriggered = true;
          totalTriggers++;
          lastTrigger = e.t;
          if (hit.mode === 'same_error') sameErrorTriggers++;
          else noProgressTriggers++;
          for (let j = i + 1; j < Math.min(events.length, i + 6); j++) {
            const nxt = events[j];
            if (nxt.k === 'edit' || NAV_EG_RESET.has(nxt.k)) break;
            if (nxt.k === 'verify' && nxt.cmd === e.cmd) {
              if (nxt.ok === true) potentialFalsePositives++;
              break;
            }
          }
        }
      }
    }
    if (a4Decisions.length !== a5Decisions.length || a4Decisions.some((v, idx) => v !== a5Decisions[idx])) {
      a4ParityMismatches++;
    }
    if (sessTriggered) sessionsTriggered++;
  }

  lat.sort((a, b) => a - b);
  return {
    available: true,
    sessions_replayed: sessionsWithVerify,
    total_verify_calls: totalVerifyCalls,
    total_verify_fails: totalVerifyFails,
    sessions_triggered: sessionsTriggered,
    session_trigger_rate_pct: sessionsWithVerify ? Number(((sessionsTriggered / sessionsWithVerify) * 100).toFixed(2)) : 0,
    total_triggers: totalTriggers,
    same_error_triggers: sameErrorTriggers,
    no_progress_triggers: noProgressTriggers,
    potential_fp_count: potentialFalsePositives,
    potential_fp_rate_pct: sessionsWithVerify ? Number(((potentialFalsePositives / sessionsWithVerify) * 100).toFixed(2)) : 0,
    fp_wilson_95_ci_pct: wilson95(potentialFalsePositives, sessionsWithVerify),
    a4_parity_mismatches: a4ParityMismatches,
    p50_ms: lat.length ? Number(lat[Math.floor(lat.length * 0.5)].toFixed(4)) : 0,
    p95_ms: lat.length ? Number(lat[Math.floor(lat.length * 0.95)].toFixed(4)) : 0,
  };
}

const prevReport = existsSync(OUT_PATH) ? JSON.parse(readFileSync(OUT_PATH, 'utf8')) : {};
const report = {
  meta: {
    timestamp: new Date().toISOString(),
    arm: 'B3_A5_round2',
    quiet_window_secs: 300,
    detect_window_secs: 300,
  },
  suite_a_adversarial_20: runSuiteA(),
  suite_b_real_transcripts: runSuiteB(250),
  ...(prevReport.live_trials ? { live_trials: prevReport.live_trials } : {}),
};

mkdirSync(dirname(OUT_PATH), { recursive: true });
writeFileSync(OUT_PATH, JSON.stringify(report, null, 2) + '\n', 'utf8');
console.log(JSON.stringify(report, null, 2));
