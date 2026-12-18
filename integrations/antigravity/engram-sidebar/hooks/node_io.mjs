// I/O helpers shared by the hook (hooks/) and the sidecar (sidecars/engram_sidebar/).
// The plugin directory is installed whole, so both sides resolve this file by relative path.
import { spawnSync } from 'node:child_process';
import { closeSync, fstatSync, openSync, readFileSync, readSync } from 'node:fs';
import { homedir } from 'node:os';
import { join } from 'node:path';
import { LEDGER_MAX } from '../shared/ledger.ts';

export function readJson(path, fallback) {
  try {
    return JSON.parse(readFileSync(path, 'utf8'));
  } catch {
    return fallback;
  }
}

/** Parse the hook ledger JSONL, keeping valid rows newer than `cutoffSec`, capped at LEDGER_MAX. */
export function readLedgerRows(path, cutoffSec) {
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
      } catch {
        // Ignore torn trailing line.
      }
    }
    return rows.slice(-LEDGER_MAX);
  } catch {
    return [];
  }
}

/** Read at most `maxBytes` from the tail of the hook ledger JSONL (skips partial leading line). */
export function readLedgerTail(path, cutoffSec, maxBytes = 32768) {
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
      } catch {
        // Ignore torn line.
      }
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

/** Epoch seconds of the first transcript step, read from an open fd; 0 when unavailable. */
export function readFirstTranscriptTs(fd) {
  try {
    const buf = Buffer.allocUnsafe(512);
    const read = readSync(fd, buf, 0, buf.length, 0);
    const firstLine = buf.subarray(0, read).toString('utf8').split('\n')[0];
    if (!firstLine) return 0;
    const step = JSON.parse(firstLine);
    const ts = step?.created_at ? Math.floor(Date.parse(step.created_at) / 1000) : 0;
    return Number.isFinite(ts) && ts > 0 ? ts : 0;
  } catch {
    return 0;
  }
}

export function firstTranscriptTs(transcriptPath) {
  if (typeof transcriptPath !== 'string' || !transcriptPath) return 0;
  let fd = -1;
  try {
    fd = openSync(transcriptPath, 'r');
    return readFirstTranscriptTs(fd);
  } catch {
    return 0;
  } finally {
    if (fd >= 0) {
      try { closeSync(fd); } catch {}
    }
  }
}

/**
 * Index of the closest unused item within `maxDiff` seconds that satisfies `accept`, else -1.
 * `target` may be a timestamp or `{ start, end }` execution window; ties go to the later index.
 */
export function nearestUnusedIndex(items, used, target, getT, accept, maxDiff = 20) {
  const end = typeof target === 'object' && target !== null ? target.end : target;
  const start = typeof target === 'object' && target !== null ? target.start : target;
  let bestIdx = -1;
  let bestDiff = maxDiff;
  for (let i = 0; i < items.length; i++) {
    if (used.has(i) || !accept(items[i])) continue;
    const itemT = getT(items[i]);
    const diff = itemT < start ? start - itemT : itemT > end ? itemT - end : 0;
    if (diff <= bestDiff) {
      bestDiff = diff;
      bestIdx = i;
      if (diff <= 1) break;
    }
  }
  return bestIdx;
}

/** Run `eg` synchronously; returns stdout, or null when no binary exists or it exits non-zero. */
export function runEgSync(args, timeout, env) {
  const candidates = process.env.ENGRAM_BIN
    ? [process.env.ENGRAM_BIN]
    : ['eg', join(homedir(), '.cargo/bin/eg'), join(homedir(), '.local/bin/eg')];
  for (const bin of candidates) {
    const res = spawnSync(bin, args, { timeout, encoding: 'utf8', env });
    if (res.error?.code === 'ENOENT') continue;
    return res.status === 0 ? String(res.stdout || '') : null;
  }
  return null;
}
