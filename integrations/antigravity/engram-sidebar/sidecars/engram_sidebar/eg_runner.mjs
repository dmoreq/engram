import { execFile } from 'node:child_process';
import { closeSync, existsSync, fstatSync, openSync, readSync } from 'node:fs';
import { homedir } from 'node:os';
import { join } from 'node:path';
import { promisify } from 'node:util';
import { parseSessionDoc } from '../../shared/session-view.ts';

const execFileAsync = promisify(execFile);

let cachedBin = '';

export function clearEgCache() {
  cachedBin = '';
}

function candidates() {
  const home = homedir();
  return [
    process.env.ENGRAM_BIN,
    'eg',
    join(home, '.cargo', 'bin', 'eg'),
    join(home, '.local', 'bin', 'eg'),
  ].filter((v) => typeof v === 'string' && v.length > 0);
}

export function describeEgFailure(err) {
  if (!err) return 'eg failed';
  if (err.code === 'ENOENT') return 'eg not found on PATH: install it or put it in ~/.local/bin';
  if (err.killed || err.signal === 'SIGTERM') return 'eg session timed out';
  const code = typeof err.code === 'number' ? err.code : null;
  if (code === 2) return 'eg is too old for `eg session`: upgrade engram';
  if (code === 5) return 'eg index schema skew: run eg build';
  const line = String(err.stderr || err.message || '').trim().split('\n')[0] || '';
  return code !== null ? `eg exit ${code}: ${line}` : line || 'eg failed';
}

export async function runEgSession({ root, since, compare = false, agent = 'antigravity' }) {
  if (!root) {
    return { doc: null, error: 'Waiting for workspace path from conversation.' };
  }
  if (!existsSync(root)) {
    return { doc: null, error: 'Workspace directory no longer exists.' };
  }
  const args = ['session', '--json', '--since', String(Math.max(0, Math.floor(since))), '--agent', agent, '--root', root];
  if (compare) args.push('--compare');

  const list = cachedBin ? [cachedBin] : candidates();
  let lastErr = null;
  for (const bin of list) {
    try {
      const { stdout } = await execFileAsync(bin, args, {
        cwd: root,
        timeout: 5000,
        maxBuffer: 2 * 1024 * 1024,
      });
      const doc = parseSessionDoc(stdout);
      if (!doc) {
        return { doc: null, error: 'eg session returned unexpected schema' };
      }
      cachedBin = bin;
      return { doc, error: '' };
    } catch (err) {
      lastErr = err;
      if (err?.code === 'ENOENT') {
        if (bin === cachedBin) cachedBin = '';
        continue;
      }
      return { doc: null, error: describeEgFailure(err) };
    }
  }
  return { doc: null, error: describeEgFailure(lastErr) };
}

/**
 * Fallback repo inference from the tail of `~/.engram/usage.log` when a new
 * conversation has not yet recorded a workspace path in `meta.json` or its
 * transcript. Read-only, capped at 32 KiB.
 */
export function inferLatestRepoFromGlobalLog(logPath = join(homedir(), '.engram', 'usage.log')) {
  let fd = -1;
  try {
    fd = openSync(logPath, 'r');
    const st = fstatSync(fd);
    if (st.size <= 0) return '';
    const cap = 32 * 1024;
    const len = Math.min(st.size, cap);
    const pos = Math.max(0, st.size - len);
    const buf = Buffer.allocUnsafe(len);
    const read = readSync(fd, buf, 0, len, pos);
    const text = buf.subarray(0, read).toString('utf8');
    const lines = text.split('\n');
    for (let i = lines.length - 1; i >= 0; i--) {
      const line = lines[i]?.trim();
      if (!line) continue;
      try {
        const obj = JSON.parse(line);
        if (typeof obj?.repo === 'string' && obj.repo.startsWith('/')) {
          return obj.repo;
        }
      } catch {
        // Ignore partial first line or malformed line.
      }
    }
    return '';
  } catch {
    return '';
  } finally {
    if (fd >= 0) {
      try { closeSync(fd); } catch {}
    }
  }
}
