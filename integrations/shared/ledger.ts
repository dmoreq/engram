// Host-side activity ledger: the one signal only an agent host sees. Each entry is a
// kind and a timestamp; command text is never stored. The view model turns the
// ledger into an honest adoption figure and the "did the loop happen" coverage.

/**
 * One host-side call. `n` is the result length in characters and `ms` the time
 * the call took, both measured by the host; `sym` marks a discovery that looked
 * up code (engram could answer it); `h` marks a discovery that got the reminder.
 */
export type Entry = {
  t: number
  ts_ms?: number
  k: string
  repo?: string
  sub?: boolean
  n?: number
  ms?: number
  sym?: boolean
  h?: boolean
  code?: boolean
  cmd?: string
  err?: string
  ok?: boolean
}

export type VerifyLoop = {
  count: number
  mode: 'same_error' | 'no_progress'
}

/** Native tools that replace an engram graph query. */
const NATIVE_DISCOVERY = new Set(['Grep', 'Glob', 'grep_search', 'find_by_name'])
const NATIVE_READ = new Set(['Read', 'read_file', 'view_file', 'view_file_outline', 'view_code_item'])
const NATIVE_EDIT = new Set([
  'Edit', 'Write', 'MultiEdit', 'NotebookEdit', 'apply_patch',
  'edit_file', 'write_file', 'replace_file_content', 'multi_replace_file_content', 'write_to_file',
])
const ENGRAM_PREFIX = 'mcp__engram__'
/** First word of a pipeline that searches the tree for code. */
const SHELL_DISCOVERY = new Set(['rg', 'grep', 'egrep', 'fgrep', 'fd', 'find', 'ag', 'ack'])
/** First word of a command that prints file content. */
const SHELL_READ = new Set(['cat', 'head', 'tail', 'bat', 'less', 'nl'])
const SHELL_PREFIX = new Set(['sudo', 'time', 'nice', 'command', 'builtin', 'exec'])
const SHELL_EDIT = /^(sed|perl)\b.*\s-(\w*i\w*)(\s|$)/
const ENV_ASSIGN = /^[A-Za-z_][A-Za-z0-9_]*=/

export const LEDGER_KEEP_SECS = 7 * 86400
export const LEDGER_MAX = 2000

/** First stage of every pipeline (`a && b | c; d` gives `a`, `b`, `d`): later stages filter output, they do not search. */
function pipelineHeads(command: string): string[][] {
  return command
    .split(/&&|\|\||;|\n/)
    .map(part => part.split('|')[0] ?? '')
    .map(part => part.trim().split(/\s+/).filter(Boolean))
    .filter(words => words.length > 0)
}

function stripPrefix(words: string[]): string[] {
  let i = 0
  while (i < words.length && (ENV_ASSIGN.test(words[i]!) || SHELL_PREFIX.has(words[i]!))) i++
  return words.slice(i)
}

const EG_SUBCOMMANDS = new Set([
  'build', 'callers', 'callees', 'context', 'impact', 'imports', 'symbols', 'search', 'reuse', 'arch',
  'mem', 'session', 'stats', 'usage', 'doctor', 'unresolved', 'dashboard',
])

/** `eg --root /r mem query x` gives `eg:mem_query`: flag values are skipped by matching known subcommands. */
function egKind(words: string[]): string {
  const at = words.findIndex((w, i) => i > 0 && EG_SUBCOMMANDS.has(w))
  if (at < 0) return 'eg:other'
  const sub = words[at]!
  const next = words[at + 1]
  return sub === 'mem' && next !== undefined ? `eg:mem_${next}` : `eg:${sub}`
}

const NOT_CODE = /\.(md|mdx|jsonl?|log|txt|ya?ml|toml|lock)\b|\\?\.\([^)]*(?:md|jsonl?)[^)]*\)|node_modules|\/tmp\/|\.git\//
const DOCS_ONLY_FIND = /^\s*(?:fd|find)\b.*(?:^|\s)docs(?:\/[^\s]*)?(?:\s|$)/
const CODE_DIR_HINT = /(?:^|\s|\/)(?:src|tests?|lib|app|crates|packages|scripts|integrations)(?:\/|\s|$)/
const NON_CODE_PATH = /\.(md|mdx|json|jsonl|toml|ya?ml|txt|lock|svg|log|csv|env|gitignore)$/i
const NON_CODE_DIR = /(?:^|\/)(?:\.gemini|\.engram|\.git|node_modules|target)\/|\/tmp\//
const OUT_OF_REPO_CMD = /~\/\.(?:gemini|engram)|\/tmp\/|\/\.gemini\/|\/\.engram\//

/** A lookup that targets source code, so engram could answer it; false for docs, logs, config, and vendored trees. */
export function isCodeLookup(command: string | undefined): boolean {
  if (command === undefined) return true
  if (NOT_CODE.test(command)) return false
  if (DOCS_ONLY_FIND.test(command) && !CODE_DIR_HINT.test(command)) return false
  return true
}

/** True when a file path is source code inside a repository rather than docs, config, or tool state. */
export function isCodePath(path: string | undefined, repoRoot?: string): boolean {
  if (!path) return true
  const check = repoRoot && path.startsWith(repoRoot) ? path.slice(repoRoot.length) : path
  return !NON_CODE_PATH.test(check) && !NON_CODE_DIR.test(check)
}

/** Extract deduplicated file paths from a Codex `apply_patch` body. */
export function extractPatchPaths(patchText: string): string[] {
  if (!patchText) return []
  const seen = new Set<string>()
  const out: string[] = []
  const re = /^\*\*\* (?:Update|Add|Delete) File:\s*(.+)$/gm
  let m: RegExpExecArray | null
  while ((m = re.exec(patchText)) !== null) {
    const p = m[1]!.trim()
    if (p && !seen.has(p)) {
      seen.add(p)
      out.push(p)
    }
  }
  return out
}

/** True when a shell discovery command targets the active repository's source code. */
export function isRepoDiscovery(command: string | undefined, repoRoot?: string): boolean {
  if (!command) return true
  if (OUT_OF_REPO_CMD.test(command)) return false
  if (repoRoot) {
    const abs = command.match(/(?:^|\s)(\/[^\s"'|;&]+)/g)
    if (abs && abs.every(m => !m.trim().startsWith(repoRoot))) return false
  }
  return isCodeLookup(command)
}

function isEgBinary(word: string): boolean {
  return /^(?:.*\/)?eg$/.test(word)
}

const SYMBOL_IDENT_RE = /^[A-Za-z_][A-Za-z0-9_.:-]{2,63}$/
const SEARCH_HEADS = new Set(['rg', 'grep', 'egrep', 'fgrep'])
const NON_SYMBOL_FLAGS = new Set([
  '-l', '--files', '--files-with-matches', '-c', '--count', '-g', '--glob', '-v', '--invert-match', '-e', '-f', '--type-list',
])
const VALUE_FLAGS = new Set(['-A', '-B', '-C', '-m', '-t', '-T', '--type', '--max-count', '--context', '--after-context', '--before-context'])
const TRAILING_DISPLAY_PIPE_RE = /(?:\s*\|\s*(?:head|tail|sort|uniq|wc|cut)\b[^;&|\n><`]*)+$/

/**
 * True when a shell command is a clean symbol search (`rg foo src/`, `rg -ni "A|B" src/ | head -20`)
 * that `eg search` can answer directly. Rejects non-display pipes, chains, regex metachars, and file/count/invert flags.
 */
export function isPureSymbolSearch(command: string | undefined): { ok: boolean; term: string } {
  if (!command) return { ok: false, term: '' }
  const cleaned = command.trim().replace(TRAILING_DISPLAY_PIPE_RE, '')
  if (!cleaned || /[;&\n><`]|\$\(/.test(cleaned)) return { ok: false, term: '' }
  if (!isCodeLookup(cleaned)) return { ok: false, term: '' }
  const tokens = stripPrefix(cleaned.split(/\s+/).filter(Boolean))
  if (tokens.length < 2 || !SEARCH_HEADS.has(tokens[0]!)) return { ok: false, term: '' }
  let rawPattern = ''
  let patIdx = -1
  for (let i = 1; i < tokens.length; i++) {
    const tok = tokens[i]!
    if (tok === '|' || tok.includes('|') && !(tok.startsWith('"') || tok.startsWith("'"))) return { ok: false, term: '' }
    if (NON_SYMBOL_FLAGS.has(tok) || tok.startsWith('--glob=') || tok.startsWith('-g=')) return { ok: false, term: '' }
    if (VALUE_FLAGS.has(tok)) { i++; continue }
    if (tok.startsWith('-')) {
      if (tok.length > 2 && !tok.startsWith('--') && /[lcvgef]/.test(tok.slice(1))) return { ok: false, term: '' }
      continue
    }
    rawPattern = tok.replace(/^["']|["']$/g, '')
    patIdx = i
    break
  }
  if (!rawPattern) return { ok: false, term: '' }
  if (tokens.slice(patIdx + 1).some(t => t.includes('|'))) return { ok: false, term: '' }
  const parts = rawPattern.split('|')
  if (parts.length > 6 || parts.some(p => !SYMBOL_IDENT_RE.test(p))) return { ok: false, term: '' }
  return { ok: true, term: parts.join(' ') }
}

const VERIFY_CMD_RE =
  /(?:^|\s|&&|;|\|\|)(?:cargo\s+(?:test|check|clippy|fmt|build)|pytest|python3?\s+-m\s+(?:pytest|unittest)|(?:npm|pnpm|yarn|bun|node)\s+(?:test|run\s+(?:test|lint|check|build)|--test)|ruff\s+check|mypy|pyright|tsc|eslint|biome|pre-commit|git\s+(?:diff|status))(?:\s|$)/

/** True when a shell command runs tests, linters, typechecks, builds, or git diff/status (verification phase). */
export function isVerifyCommand(command: string | undefined): boolean {
  return typeof command === 'string' && VERIFY_CMD_RE.test(command)
}

/** Kind of a Bash command: `eg:<tool>`, `discover`, `edit`, `read`, or null when it is none of them. */
export function classifyShell(command: string): string | null {
  const heads = pipelineHeads(command).map(stripPrefix).filter(words => words.length > 0)
  const eg = heads.find(words => isEgBinary(words[0]!))
  if (eg !== undefined) return egKind(eg)
  if (heads.some(words => SHELL_DISCOVERY.has(words[0]!) || (words[0] === 'git' && words[1] === 'grep'))) return 'discover'
  if (heads.some(words => SHELL_EDIT.test(words.join(' ')))) return 'edit'
  if (heads.some(words => SHELL_READ.has(words[0]!) || (words[0] === 'sed' && words.includes('-n')))) return 'read'
  return null
}

/** Return all unique `eg:*` subcommands in a chained shell command, or fall back to `[classifyShell]`. */
export function classifyShellAll(command: string): string[] {
  const heads = pipelineHeads(command).map(stripPrefix).filter(words => words.length > 0)
  const egKinds = heads.filter(words => isEgBinary(words[0]!)).map(egKind)
  if (egKinds.length > 0) return [...new Set(egKinds)]
  const single = classifyShell(command)
  return single ? [single] : []
}

/** True when every pipeline/chain head in the shell command invokes `eg` directly. */
export function isPureEgShell(command: string): boolean {
  const heads = pipelineHeads(command).map(stripPrefix).filter(words => words.length > 0)
  return heads.length > 0 && heads.every(words => isEgBinary(words[0]!))
}

/** Kind of any tool call the host sees, or null when it does not matter to the ledger. */
export function classifyTool(e: { tool: string; command?: unknown; server?: unknown; toolName?: unknown }): string | null {
  if (NATIVE_DISCOVERY.has(e.tool)) return 'discover'
  if (NATIVE_EDIT.has(e.tool)) return 'edit'
  if (NATIVE_READ.has(e.tool)) return 'read'
  if (e.tool.startsWith(ENGRAM_PREFIX)) return `eg:${e.tool.slice(ENGRAM_PREFIX.length)}`
  if (e.tool === 'call_mcp_tool' && e.server === 'engram' && typeof e.toolName === 'string' && e.toolName !== '') {
    return `eg:${e.toolName}`
  }
  if ((e.tool === 'Bash' || e.tool === 'run_command') && typeof e.command === 'string') return classifyShell(e.command)
  return null
}

/** Append one entry, drop what is older than a week, and keep the newest `LEDGER_MAX`. */
export function record(list: Entry[], kind: string, now: number, extra: Partial<Entry> = {}): Entry[] {
  return [...list.filter(x => x.t > now - LEDGER_KEEP_SECS), { ...extra, t: now, k: kind }].slice(-LEDGER_MAX)
}

/** Add what the host measured after the call returned to the newest entry of that kind. */
export function annotate(list: Entry[], kind: string, patch: Partial<Entry>): Entry[] {
  let at = -1
  for (let i = list.length - 1; i >= 0; i--) if (list[i]!.k === kind && list[i]!.n === undefined) { at = i; break }
  return at < 0 ? list : list.map((x, i) => (i === at ? { ...x, ...patch } : x))
}

/** Calls that started but have no measured result yet (the host annotates `n` when a call returns); older than `ttlSecs` counts as crashed. */
export function inflight(list: Entry[], nowMs: number, ttlSecs = 60): { id: string; k: string; startedMs: number; sub?: boolean }[] {
  return list
    .filter(x => x.n === undefined && nowMs - (x.ts_ms ?? x.t * 1000) < ttlSecs * 1000)
    .map(x => ({ id: `${x.t}-${x.k}`, k: x.k, startedMs: x.ts_ms ?? x.t * 1000, ...(x.sub ? { sub: true } : {}) }))
}

export function discoveryCalls(list: Entry[], since: number): number {
  return list.filter(x => x.k === 'discover' && x.t >= since && x.code !== false).length
}

export type Share = { covered: number; total: number }
export type Coverage = { memory: boolean | null; search: Share; reuse: Share }

const BEFORE_EDIT = new Set(['search', 'context', 'callers', 'callees', 'symbols', 'impact', 'imports'])
const SEARCH_LOOKBACK = 10
const REUSE_LOOKAHEAD = 15

/** An edit burst is a run of consecutive source-code edit entries; it is one unit of work. */
function bursts(list: Entry[]): { start: number; end: number }[] {
  const out: { start: number; end: number }[] = []
  list.forEach((x, i) => {
    if (x.k !== 'edit' || x.code === false) return
    const last = out[out.length - 1]
    if (last !== undefined && last.end === i - 1) last.end = i
    else out.push({ start: i, end: i })
  })
  return out
}

/**
 * Whether the engram loop happened around the edits in this window: memory read
 * before the first edit, a graph or search call before each burst, and a `reuse`
 * after it. A burst with fewer than REUSE_LOOKAHEAD entries after it and no
 * `reuse` yet is pending, so it stays out of the reuse total instead of failing it.
 */
export function workflowCoverage(all: Entry[], since: number): Coverage {
  const list = all.filter(x => x.t >= since)
  const found = bursts(list)
  const kinds = list.map(x => x.k)
  const search: Share = { covered: 0, total: 0 }
  const reuse: Share = { covered: 0, total: 0 }
  for (const b of found) {
    search.total++
    const before = kinds.slice(Math.max(0, b.start - SEARCH_LOOKBACK), b.start)
    if (before.some(k => k.startsWith('eg:') && BEFORE_EDIT.has(k.slice(3)))) search.covered++
    const after = kinds.slice(b.end + 1, b.end + 1 + REUSE_LOOKAHEAD)
    if (after.includes('eg:reuse')) {
      reuse.total++
      reuse.covered++
    } else if (after.length >= REUSE_LOOKAHEAD) reuse.total++
  }
  const first = found[0]
  const memory =
    first === undefined
      ? null
      : kinds.slice(0, first.start).some(k => k === 'eg:mem_query' || k === 'eg:mem_get')
  return { memory, search, reuse }
}

/** Share of edit bursts preceded by `eg:impact` within SEARCH_LOOKBACK calls. */
export function impactCoverage(all: Entry[], since: number): Share {
  const list = all.filter(x => x.t >= since)
  const found = bursts(list)
  const kinds = list.map(x => x.k)
  let covered = 0
  for (const b of found) {
    const before = kinds.slice(Math.max(0, b.start - SEARCH_LOOKBACK), b.start)
    if (before.includes('eg:impact')) covered++
  }
  return { covered, total: found.length }
}

/** Graph navigation commands that inspect structure and reset verify-loop counters. */
export const NAV_EG_RESET = new Set([
  'eg:search', 'eg:callers', 'eg:callees', 'eg:context', 'eg:symbols', 'eg:impact', 'eg:imports',
])

/**
 * Detect unproductive verification thrashing within `windowSecs`.
 * - `same_error`: >= 3 failures of the same hashed command AND hashed error signature (even across edits).
 * - `no_progress`: >= 3 consecutive failures of the same hashed command with zero intervening code edits.
 * Any `NAV_EG_RESET` command or passing verify clears the counters.
 */
export function detectVerifyLoop(
  all: Entry[],
  windowSecs = 300,
  now?: number,
): VerifyLoop | null {
  if (all.length < 3) return null
  const refNow = now ?? all[all.length - 1]!.t
  const recent = all.filter(x => refNow - x.t <= windowSecs)
  if (recent.length < 3) return null

  const sameErrCounts = new Map<string, number>()
  const noEditCounts = new Map<string, number>()
  for (const e of recent) {
    if (NAV_EG_RESET.has(e.k)) {
      sameErrCounts.clear()
      noEditCounts.clear()
      continue
    }
    if (e.k === 'edit' && e.code !== false) {
      noEditCounts.clear()
      continue
    }
    if (e.k !== 'verify' || !e.cmd) continue
    if (e.ok === true) {
      noEditCounts.delete(e.cmd)
      const prefix = `${e.cmd}:`
      for (const key of [...sameErrCounts.keys()]) {
        if (key.startsWith(prefix)) sameErrCounts.delete(key)
      }
      continue
    }
    if (e.ok === false) {
      if (e.err) {
        const prefix = `${e.cmd}:`
        const errKey = `${e.cmd}:${e.err}`
        for (const key of [...sameErrCounts.keys()]) {
          if (key.startsWith(prefix) && key !== errKey) sameErrCounts.delete(key)
        }
        sameErrCounts.set(errKey, (sameErrCounts.get(errKey) ?? 0) + 1)
      }
      noEditCounts.set(e.cmd, (noEditCounts.get(e.cmd) ?? 0) + 1)
    }
  }

  for (const count of sameErrCounts.values()) {
    if (count >= 3) return { count, mode: 'same_error' }
  }
  for (const count of noEditCounts.values()) {
    if (count >= 3) return { count, mode: 'no_progress' }
  }
  return null
}

/** Why a shell command is, or is not, a symbol lookup that the engram index could answer. */
export type SymbolLookup = {
  eligible: boolean
  reason: 'ok' | 'no_search' | 'not_symbol' | 'file_scope' | 'non_code' | 'out_of_repo'
  terms: string[]
}

const HEREDOC_RE = /<<-?\s*(['"]?)(\w+)\1[^\n]*\n[\s\S]*?\n\s*\2(?=\n|$)/g
const LOOKUP_VALUE_FLAGS = new Set([...VALUE_FLAGS, '-g', '--glob', '--include', '--exclude', '--exclude-dir', '--color', '-d', '--max-depth', '-r', '--replace'])
const GREP_VALUE_FLAGS = new Set([...LOOKUP_VALUE_FLAGS].filter(f => f !== '-r' && f !== '-T' && f !== '-t'))
const DECL_PREFIX_RE = /^(?:(?:pub|export|async|static|public|private)(?:\\s[+*]?|\s)+)*(?:def|class|fn|function|struct|enum|trait|impl|interface|type|const|let|var)(?:\\s[+*]?|\s)+/
const SYMBOL_SHAPE_RE = /_|[a-z][A-Z]|^[A-Z][a-z]+[A-Z]|\w\.\w|::/

/** Split on unquoted shell separators; each chunk becomes pipeline stages of unquoted words. */
function shellChunks(command: string): string[][][] {
  const chunks: string[][][] = [[[]]]
  let word = ''
  let inWord = false
  let quote = ''
  const stage = () => chunks[chunks.length - 1]![chunks[chunks.length - 1]!.length - 1]!
  const flush = () => {
    if (inWord) stage().push(word)
    word = ''
    inWord = false
  }
  for (let i = 0; i < command.length; i++) {
    const ch = command[i]!
    if (quote) {
      if (ch === quote) quote = ''
      else if (ch === '\\' && quote === '"' && /["\\$`]/.test(command[i + 1] ?? '')) word += command[++i]!
      else word += ch
    } else if (ch === '"' || ch === "'") {
      quote = ch
      inWord = true
    } else if (ch === '\\' && i + 1 < command.length) {
      word += command[++i]!
      inWord = true
    } else if (ch === ';' || ch === '\n' || ((ch === '&' || ch === '|') && command[i + 1] === ch)) {
      flush()
      if (ch === '&' || ch === '|') i++
      chunks.push([[]])
    } else if (ch === '|') {
      flush()
      chunks[chunks.length - 1]!.push([])
    } else if (/\s/.test(ch)) {
      flush()
    } else {
      word += ch
      inWord = true
    }
  }
  flush()
  return chunks
}

const FILE_NAME_RE = /\.(?:md|mdx|txt|jsonl?|ya?ml|toml|lock|csv|tsv|log|io|com|org|svg|png|parquet|xz|gz|zip|sh|py|rs|tsx?|m?js|html|css)$/i

/**
 * Symbols named by a search pattern: `def foo|Bar\(` gives `foo`, `Bar`.
 * Plain lowercase words, file names, and patterns that are mostly free text give nothing,
 * because an index of definitions cannot answer them.
 */
function patternSymbols(pattern: string): string[] {
  const parts = pattern.replace(/\\\|/g, '|').split('|').filter(Boolean)
  const out: string[] = []
  for (const part of parts) {
    const bare = part.replace(/\\b/g, '').replace(/^[\^(]+/, '')
    const declared = DECL_PREFIX_RE.test(bare)
    const called = /\w\\?\($/.test(bare)
    const name = bare.replace(DECL_PREFIX_RE, '').replace(/(?:\\?[(){:]|\\s\*?|\))+$/, '').replace(/\\\./g, '.')
    if (!SYMBOL_IDENT_RE.test(name) || name.includes('-') || FILE_NAME_RE.test(name)) continue
    if (declared || called || SYMBOL_SHAPE_RE.test(name)) out.push(name)
  }
  return out.length * 2 >= parts.length ? [...new Set(out)] : []
}

/** Pattern, path operands, and glob filters of one `rg`/`grep` stage; null when it lists files or inverts the match. */
function searchOperands(words: string[]): { pattern: string; paths: string[]; globs: string[] } | null {
  const valueFlags = words[0] === 'rg' ? LOOKUP_VALUE_FLAGS : GREP_VALUE_FLAGS
  const operands: string[] = []
  const globs: string[] = []
  let pattern: string | undefined
  for (let i = 1; i < words.length; i++) {
    const w = words[i]!
    if (/^\d?>/.test(w)) {
      if (/>$/.test(w)) i++
    } else if (w === '--files' || w === '-f' || w === '-v' || w === '--invert-match' || w === '--type-list') {
      return null
    } else if (w === '-e' || w === '--regexp') {
      pattern = pattern === undefined ? words[++i] ?? '' : `${pattern}|${words[++i] ?? ''}`
    } else if (/^--(?:glob|include)=/.test(w)) {
      globs.push(w.slice(w.indexOf('=') + 1))
    } else if (valueFlags.has(w)) {
      const value = words[++i] ?? ''
      if (w === '-g' || w === '--glob' || w === '--include') globs.push(value)
    } else if (!w.startsWith('-') || w === '-') {
      operands.push(w)
    }
  }
  if (pattern === undefined) pattern = operands.shift()
  return pattern ? { pattern, paths: operands, globs: globs.filter(g => !g.startsWith('!')) } : null
}

function lookupScope(paths: string[], globs: string[], repoRoot: string): SymbolLookup['reason'] {
  if (globs.length > 0 && globs.every(g => NON_CODE_PATH.test(g.replace(/\}$/, '')))) return 'non_code'
  if (paths.length === 0) return 'ok'
  const inRepo = paths.filter(p => !/^[~$]/.test(p) && !/^\.\.(?:\/|$)/.test(p) && (!p.startsWith('/') || p === repoRoot || p.startsWith(`${repoRoot}/`)))
  if (inRepo.length === 0) return 'out_of_repo'
  const code = inRepo.filter(p => isCodePath(p, repoRoot) && !/(?:^|\/)(?:docs?|logs?|\.tmp|\.venv|dist)(?:\/|$)/.test(p.slice(p.startsWith(repoRoot) ? repoRoot.length : 0)))
  if (code.length === 0) return 'non_code'
  return code.every(p => /\.[A-Za-z]\w{0,5}$/.test(p) && !p.includes('*')) ? 'file_scope' : 'ok'
}

/** `cd` targets that apply when the first `rg`/`grep` of a command runs, in order. */
export function searchDirs(command: string | undefined): string[] {
  const dirs: string[] = []
  for (const stages of shellChunks((command ?? '').replace(HEREDOC_RE, '\n'))) {
    const words = stripPrefix(stages[0] ?? [])
    if (words[0] === 'cd') dirs.push(words[1] ?? '~')
    else if (SEARCH_HEADS.has(words[0] ?? '') || (words[0] === 'git' && words[1] === 'grep')) break
  }
  return dirs
}

/**
 * Files changed by in-place `sed`/`perl`, each as path segments to resolve in order (`cd` targets, then the file).
 * Null when a target cannot be read from the command text.
 */
export function shellEditTargets(command: string | undefined): string[][] | null {
  const dirs: string[] = []
  const out: string[][] = []
  for (const stages of shellChunks((command ?? '').replace(HEREDOC_RE, '\n'))) {
    const words = stripPrefix(stages[0] ?? [])
    if (words[0] === 'cd') dirs.push(words[1] ?? '~')
    if (!/^(?:sed|perl)$/.test(words[0] ?? '') || !words.some(w => /^-\w*i/.test(w))) continue
    let scripted = false
    const operands: string[] = []
    for (let i = 1; i < words.length; i++) {
      const w = words[i]!
      if (w === '-e' || w === '-f' || (words[0] === 'perl' && /^-\w*e$/.test(w))) {
        scripted = true
        i++
      } else if (/^\d?>/.test(w)) {
        if (/>$/.test(w)) i++
      } else if (w && !w.startsWith('-')) {
        operands.push(w)
      }
    }
    const files = scripted ? operands : operands.slice(1)
    if (files.length === 0 || [...dirs, ...files].some(f => /[$`*?{[]/.test(f))) return null
    for (const f of files) out.push([...dirs, f])
  }
  return out.length > 0 ? out : null
}

/**
 * Find repository-wide symbol searches inside any shell command, chained or piped.
 * A search confined to named files is `file_scope`: reading a known file directly is legitimate.
 */
export function findSymbolLookup(command: string | undefined, repoRoot: string): SymbolLookup {
  let reason: SymbolLookup['reason'] = 'no_search'
  const terms: string[] = []
  let dir = ''
  let outside = false
  for (const stages of shellChunks((command ?? '').replace(HEREDOC_RE, '\n'))) {
    let words = stripPrefix(stages[0] ?? [])
    if (words[0] === 'cd') {
      const to = (words[1] ?? '~').replace(/(.)\/+$/, '$1')
      if (/^[/~$]/.test(to)) dir = to
      else if (dir) dir = `${dir}/${to}`
      outside = dir !== '' && dir !== repoRoot && !dir.startsWith(`${repoRoot}/`)
      continue
    }
    if (words[0] === 'git' && words[1] === 'grep') words = words.slice(1)
    if (!SEARCH_HEADS.has(words[0] ?? '')) continue
    const found = searchOperands(words)
    if (!found) continue
    const symbols = patternSymbols(found.pattern)
    let verdict: SymbolLookup['reason'] = symbols.length === 0 ? 'not_symbol' : lookupScope(found.paths, found.globs, repoRoot)
    if (outside && !found.paths.some(p => p.startsWith(`${repoRoot}/`))) verdict = 'out_of_repo'
    if (verdict === 'ok') terms.push(...symbols)
    if (reason !== 'ok') reason = verdict
  }
  return { eligible: terms.length > 0, reason, terms: [...new Set(terms)] }
}
