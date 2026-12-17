import { atom, read, update } from 'claude-code'
import type { EngineInterface, Register } from 'claude-code'

// The view model is the shared source (`integrations/shared`, copied by
// `scripts/sync-sidebar-view.sh`); this adapter only polls `eg session --json` and hands the result to pane.tsx.
import { capsule } from './band'
import { svgFor } from './ui'
import { errorPane, readyPane } from './pane'
import { WINDOWS, parseSessionDoc, toViewModel, windowSince } from './session-view'
import type { TabId, WindowId } from './session-view'
import { annotate, classifyTool, inflight, isCodeLookup, record } from './ledger.ts'
import type { Entry } from './ledger.ts'
import { ROUTING, ROUTING_ID, hintAfter, offersEngram, writeHintAfter } from './steer.ts'

const PANE = 'engram'
// While a turn runs the pane re-reads every 2 s; an engram or discovery call also triggers one read (at most one per second).
const POLL_MS = 2000
const CALL_REFRESH_MS = 1000

const doc = atom({ plugin: 'engram-sidebar', key: 'doc' } as const, '', { shape: 'doc-1' })
const error = atom({ plugin: 'engram-sidebar', key: 'error' } as const, '', { shape: 'error-1' })
const ledger = atom({ plugin: 'engram-sidebar', key: 'ledger' } as const, [] as Entry[], { shape: 'ledger-1' })
const lastHint = atom({ plugin: 'engram-sidebar', key: 'lastHint' } as const, 0, { shape: 'hint-1' })
const startedAt = atom({ plugin: 'engram-sidebar', key: 'startedAt' } as const, 0, { shape: 'started-1' })
const egPath = atom({ plugin: 'engram-sidebar', key: 'egPath' } as const, '', { shape: 'egpath-1' })
const win = atom({ plugin: 'engram-sidebar', key: 'win' } as const, 'session', { shape: 'win-1' })
const tab = atom({ plugin: 'engram-sidebar', key: 'tab' } as const, 'overview', { shape: 'tab-1' })
const selTool = atom({ plugin: 'engram-sidebar', key: 'selTool' } as const, '', { shape: 'sel-1' })
const bandHidden = atom({ plugin: 'engram-sidebar', key: 'bandHidden' } as const, false, { shape: 'band-1' })
const cwd = atom({ plugin: 'engram-sidebar', key: 'cwd' } as const, '', { shape: 'cwd-1' })
const directives = atom({ plugin: 'engram-sidebar', key: 'directives' } as const, '', { shape: 'directives-1' })
const building = atom({ plugin: 'engram-sidebar', key: 'building' } as const, false, { shape: 'building-1' })
const lastWriteHint = atom({ plugin: 'engram-sidebar', key: 'lastWriteHint' } as const, 0, { shape: 'writehint-1' })

// A GUI-launched host may lack the shell PATH, so try the usual install
// folders after a bare `eg`. The first candidate that runs is cached.
async function runEg($: EngineInterface, args: string[], root: string) {
  const known = await read($, egPath)
  // Resolve $HOME only while no binary is cached: one process per poll afterwards.
  const home = known === '' ? (await $.process.run(['sh', '-c', 'printf %s "$HOME"'])).stdout : ''
  const candidates = known === '' ? ['eg', `${home}/.cargo/bin/eg`, `${home}/.local/bin/eg`] : [known]
  for (const bin of candidates) {
    const run = await $.process.run([bin, ...args], { cwd: root }).catch(() => null)
    if (run !== null && run.exitCode !== 127) {
      if (known === '') await update($, egPath, () => bin)
      return run
    }
  }
  return null
}

function describeFailure(exitCode: number | null, stderr: string): string {
  if (exitCode === null) return 'eg not found: install it and put it on PATH'
  if (exitCode === 2) return 'eg is too old for `eg session`: run cargo install --path . --locked'
  if (exitCode === 5) return 'eg index schema skew: run eg build'
  return `eg exit ${exitCode}: ${stderr.trim().split('\n')[0] ?? ''}`
}

async function refresh($: EngineInterface) {
  const id = (await read($, win)) as WindowId
  const now = Math.floor(Date.now() / 1000)
  const since = String(windowSince(id, await read($, startedAt), now))
  const root = await read($, cwd)
  const args = ['session', '--json', '--since', since, '--agent', 'claude-code', '--root', root]
  if (id !== 'session') args.push('--compare')
  const run = await runEg($, args, root)
  if (run !== null && run.exitCode === 0) {
    await update($, doc, () => run.stdout)
    await update($, error, () => '')
  } else {
    await update($, error, () => describeFailure(run?.exitCode ?? null, run?.stderr ?? ''))
  }
}

// One `eg build` at a time; `building` drives the BUILD strip until the build returns.
async function rebuild($: EngineInterface) {
  if (await read($, building)) return
  await update($, building, () => true)
  try {
    await runEg($, ['build'], await read($, cwd))
  } finally {
    await update($, building, () => false)
  }
  await refresh($).catch(() => undefined)
}

async function refreshDirectives($: EngineInterface) {
  const root = await read($, cwd)
  const run = await runEg($, ['mem', 'query', '--kind', 'directive', '--compact', '--limit', '20', '--max-bytes', '768'], root)
  if (run === null || run.exitCode !== 0) return
  const text = run.stdout
    .split('\n')
    .filter(
      line =>
        !line.startsWith('eg: memory') &&
        !line.startsWith('[budget capped') &&
        !line.startsWith('showing '),
    )
    .join('\n')
    .trim()
  await update($, directives, () => text)
}

export const register: Register = on => {
  let lastCallRefresh = 0

  on('session.start', async ($, e, next) => {
    // A hot reload re-runs session.start; keep the first start so the Session window does not shrink.
    await update($, startedAt, prev => (prev > 0 ? prev : Math.floor(Date.now() / 1000)))
    await update($, cwd, () => e.cwd)
    await $.command.register({ name: 'engram', description: 'Show the engram session pane' })
    // A hidden band comes back with a new session.
    await update($, bandHidden, () => false)
    void refreshDirectives($).catch(() => undefined)
    void $.ui.open({ id: PANE, title: 'engram' })
    $.clock.every(POLL_MS, async () => {
      if ((await $.session.info()).state === 'idle') return
      await refresh($).catch(err => update($, error, () => String(err)))
    })
    return next(e)
  })

  on('turn.complete', async ($, e, next) => {
    // One last read when a turn ends so the pane shows the turn's final numbers.
    await refresh($).catch(() => undefined)
    return next(e)
  })

  on('command.run', { command: 'engram' }, async $ => {
    await $.ui.open({ id: PANE, title: 'engram' })
    await refresh($).catch(() => undefined)
    return { text: 'engram pane opened.' }
  })

  // One engram server serves every project this app opens, so a call without
  // `root` can land in another repository. Route it to this session's folder;
  // a `root` the agent passed always wins. The same hook fills the ledger (kind
  // and time only) and, after a shell or native discovery call, adds one short
  // reminder to the result. It never blocks a call.
  on('tool.call', async ($, e, next) => {
    const now = Math.floor(Date.now() / 1000)
    const command = (e as { command?: string }).command
    const kind = classifyTool({ tool: e.tool, command })
    const before = await read($, ledger)
    if (kind !== null) {
      const extra = kind === 'discover' ? { sym: isCodeLookup(command) } : {}
      await update($, ledger, list => record(list, kind, now, extra))
    }
    const own = await read($, cwd)
    const given = (e as { root?: string }).root
    const needsRoot = e.tool.startsWith('mcp__engram__') && !given && own !== ''
    const started = Date.now()
    const result = await next(needsRoot ? { ...e, root: own } : e)
    const took = Date.now() - started
    const denied = 'deny' in result
    let hint = kind === 'discover' && !denied ? hintAfter(before, await read($, lastHint), now, command) : null
    let usedWriteHint = false
    if (hint === null && kind === 'eg:reuse' && !denied) {
      const afterList = await read($, ledger)
      const wHint = writeHintAfter(afterList, await read($, lastWriteHint))
      if (wHint !== null) {
        hint = wHint
        usedWriteHint = true
      }
    }
    if (!denied && e.tool === 'mcp__engram__mem_write') {
      void refreshDirectives($).catch(() => undefined)
    }
    // What the host measured: result length (never the text) and duration, for the evidence card.
    const text = denied ? undefined : result.text
    if (kind !== null && (text !== undefined || hint !== null)) {
      const measured = text === undefined ? {} : { n: text.length, ms: took }
      await update($, ledger, list => annotate(list, kind, { ...measured, ...(hint === null ? {} : { h: true }) }))
    }
    // The journal line exists once the call returned, so read it now instead of at the next tick.
    if ((kind?.startsWith('eg:') || kind === 'discover') && Date.now() - lastCallRefresh >= CALL_REFRESH_MS) {
      lastCallRefresh = Date.now()
      void refresh($).catch(() => undefined)
    }
    if (hint === null || denied) return result
    // The scan needs a literal atom reference, so no ternary inside update().
    if (usedWriteHint) await update($, lastWriteHint, () => now)
    else await update($, lastHint, () => now)
    return { ...result, context: [...(result.context ?? []), hint] }
  })

  // The system prompt gains one short section, only when the model can reach engram.
  on('prompt.compose', async ($, e, next) => {
    const out = await next(e)
    if (!offersEngram(e.tools)) return out
    const sections = [...out.sections, { id: ROUTING_ID, text: ROUTING, scope: 'session' as const }]
    const dirText = await read($, directives)
    if (dirText.trim() !== '') {
      sections.push({ id: 'engram-sidebar:directives', text: `Active user directives:\n${dirText}`, scope: 'session' as const })
    }
    return { sections }
  })

  on('ui.render', { component: 'AbovePrompt' }, async ($, e, next) => {
    if (e.props.hasSurvey || (await read($, bandHidden))) return next(e)
    const parsed = parseSessionDoc(await read($, doc))
    if (parsed === null || parsed.calls === 0) return next(e)
    const list = await read($, ledger)
    const vm = toViewModel(parsed, { ledger: list, pending: inflight(list, Date.now()), suppressStaleAttention: true })
    const active = (await read($, win)) as WindowId
    const els = $.ui.resolve(e)
    return capsule(els, {
      svg: svgFor(els, e.surface),
      slots: vm.capsule,
      window: WINDOWS.find(w => w.id === active)?.label ?? '',
      onHide: async () => update($, bandHidden, () => true),
    })
  })

  on('ui.render', { component: 'Pane', requestId: PANE }, async ($, e) => {
    const els = $.ui.resolve(e)
    const active = (await read($, win)) as WindowId
    const base = {
      els, svg: svgFor(els, e.surface), active, error: await read($, error), tab: (await read($, tab)) as TabId,
      onWindow: async (id: WindowId) => {
        await update($, win, () => id)
        await refresh($).catch(() => undefined)
      },
      onTab: async (id: TabId) => update($, tab, () => id),
      onRefresh: async () => refresh($).catch(() => undefined),
      onBuild: async () => rebuild($),
      building: await read($, building),
      placement: (e.props as { placement?: string }).placement,
      onHide: async () => update($, bandHidden, () => true),
    }
    const parsed = parseSessionDoc(await read($, doc))
    if (parsed === null) return errorPane(base)
    const list = await read($, ledger)
    const vm = toViewModel(parsed, { ledger: list, pending: inflight(list, Date.now()), suppressStaleAttention: true })
    const selected = await read($, selTool)
    return readyPane({
      ...base, vm, selected,
      onTool: async name => update($, selTool, cur => (cur === name ? '' : name)),
    })
  })
}
