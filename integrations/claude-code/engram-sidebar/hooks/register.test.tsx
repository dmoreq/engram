import { expect, test } from 'claude-code/testing'

const PANE = {
  plugin: 'engram-sidebar',
  component: 'Pane',
  requestId: 'engram',
  props: {
    title: 'engram',
    isFocused: false,
    bodyColumns: 40,
    placement: 'dock',
    scroll: { offset: 0, bodyRows: 20 },
    view: {},
  },
} as const

const DOC = JSON.stringify({
  schema: 'engram.session/2', calls: 10, errors: 0, misses: 1, stale: 0,
  reliability_pct: 100, miss_rate_pct: 10, stale_rate_pct: 0, p50_ms: 20, p95_ms: 120,
  saved_tokens: 12345, saved_dollars: { low: 0.04, high: 0.12 }, generated_at: 1000,
  scope: { repo: '/w/engram', agent: 'claude-code', since: 0 },
  tools: [{ tool: 'search', calls: 6, errors: 0, misses: 1, saved_tokens: 9000 }],
  pillars: [],
  recent: [{ t: 998, tool: 'search', outcome: 'ok', latency_ms: 1.5, items: 3, saved_tokens: 900, stale: false }],
})

const stub = (stored: Record<string, unknown>) => (_: unknown, e: { key: string }) => ({
  value: { value: stored[e.key], version: 1 },
})

type Node = { type: string; props?: { source?: string; alt?: string }; children?: Node[] }
/** Every Svg the desktop pane drew, as one string of sources: what the person sees on screen. */
const drawn = async (ui: { drawn: () => Promise<unknown> }) => {
  const out: string[] = []
  const walk = (n: Node) => {
    if (n.type === 'Svg') out.push(`${n.props?.alt ?? ''} ${n.props?.source ?? ''}`)
    n.children?.forEach(walk)
  }
  walk((await ui.drawn()) as Node)
  return out.join('\n')
}
const SURFACES = ['terminal', 'desktop'] as const

test('before the first poll the pane says it is waiting', async ($) => {
  const ui = await $.ui.mount({ ...PANE, surface: 'desktop' })
  expect(await drawn(ui)).toMatch(/Waiting for the first poll/)
  expect(await ui.find({ key: 'refresh' })).toBeDefined()
  await ui.unmount()
})

const LEDGER = { shape: 'ledger-1', value: [{ t: 5, k: 'discover' }, { t: 6, k: 'discover' }] }
const tab = (id: string) => ({ shape: 'tab-1', value: id })

test('overview renders the hero, the status pill and the live feed on the terminal', async ($, on) => {
  on('state.get', stub({ doc: { shape: 'doc-1', value: DOC }, ledger: LEDGER }))
  const ui = await $.ui.mount({ ...PANE, surface: 'terminal' })
  expect((await ui.find({ type: 'Text', text: /^12\.3k$/ }))?.text).toBe('12.3k')
  expect((await ui.find({ type: 'Text', text: /^tok$/ }))?.text).toBe('tok')
  expect((await ui.find({ type: 'Text', text: /^83%$/ }))?.text).toBe('83%')
  expect((await ui.find({ type: 'Text', text: /^live$/ }))?.text).toBe('live')
  expect((await ui.find({ type: 'Text', text: /^1\.5 ms/ }))?.text).toMatch(/3 items/)
  expect((await ui.find({ type: 'Text', text: /^Graph/ }))?.text).toMatch(/^Graph/)
  expect((await ui.find({ type: 'Text', text: /^Idle \u00B7 OK$/ }))?.text).toBe('Idle \u00B7 OK')
  expect((await ui.find({ type: 'Text', text: /^hit rate$/ }))?.text).toBe('hit rate')
  expect((await ui.find({ type: 'Text', text: /^updated .* \u00B7 10 calls$/ }))?.text).toMatch(/10 calls/)
  expect(await ui.find({ type: 'Text', text: /^activity$/ })).toBeUndefined()
  // The terminal has no Svg: bars are Box fills and the wordmark is italic text.
  expect(await ui.find({ type: 'Svg' })).toBeUndefined()
  await ui.unmount()
})

test('overview on the desktop is Svg cards on the design grid', async ($, on) => {
  on('state.get', stub({ doc: { shape: 'doc-1', value: DOC }, ledger: LEDGER }))
  const ui = await $.ui.mount({ ...PANE, surface: 'desktop' })
  const svg = await drawn(ui)
  for (const word of ['>12.3k<', '>tok<', '>83%<', '>live<', '>hit rate<', '>pillars<', 'Idle \u00B7 OK', 'updated ', '10 calls']) expect(svg).toContain(word)
  expect(svg).toContain('prefers-color-scheme:dark')
  expect(svg).not.toMatch(/<animate|<set |onclick/)
  expect(await ui.find({ type: 'Text' })).toBeUndefined()
  for (const key of ['refresh', 'tab-overview', 'tab-evidence', 'tab-tools', 'w-session', 'w-1h', 'w-24h', 'w-7d']) expect(await ui.find({ key })).toBeDefined()
  await ui.unmount()
})

for (const id of ['overview', 'evidence', 'tools']) {
  test(`the ${id} tab shows the wordmark only, never the project or branch`, async ($, on) => {
    on('state.get', stub({ doc: { shape: 'doc-1', value: DOC }, ledger: LEDGER, tab: tab(id) }))
    for (const surface of SURFACES) {
      const ui = await $.ui.mount({ ...PANE, surface })
      expect(await ui.find({ type: 'Text', text: /engram \(|\(main\)/ })).toBeUndefined()
      expect(await drawn(ui)).not.toMatch(/engram \(|\(main\)/)
      await ui.unmount()
    }
  })
}

/** Alt text and viewBox height of every Svg drawn, in order. */
const sheets = async (ui: { drawn: () => Promise<unknown> }) => {
  const out: { alt: string; h: number }[] = []
  const walk = (n: Node) => {
    if (n.type === 'Svg') out.push({ alt: n.props?.alt ?? '', h: Number(/viewBox="0 0 [\d.]+ ([\d.]+)/.exec(n.props?.source ?? '')?.[1]) })
    n.children?.forEach(walk)
  }
  walk((await ui.drawn()) as Node)
  return out
}
const overview = async ($: { ui: { mount: (a: unknown) => Promise<{ drawn: () => Promise<unknown>; unmount: () => Promise<void> }> } }, bodyColumns: number) => {
  const ui = await $.ui.mount({ ...PANE, surface: 'desktop', props: { ...PANE.props, bodyColumns } })
  const out = await sheets(ui)
  await ui.unmount()
  return out
}

test('column tiers: compact stacks one column, normal is the 400 px design, wide adds a detail column', async ($, on) => {
  on('state.get', stub({ doc: { shape: 'doc-1', value: DOC }, ledger: LEDGER }))
  const compact = await overview($, 30)
  const normal = await overview($, 58)
  const wide = await overview($, 110)
  // The tab row is an Svg labelled Overview too: the body is the tallest of that name.
  const height = (l: { alt: string; h: number }[]) => Math.max(...l.filter(x => x.alt === 'Overview').map(x => x.h))
  expect(height(compact)).toBeGreaterThan(height(normal))
  expect(normal.some(x => x.alt === 'Detail')).toBe(false)
  expect(compact.some(x => x.alt === 'Detail')).toBe(false)
  expect(wide.map(x => x.alt)).toEqual(expect.arrayContaining(['Overview', 'Detail']))
  expect(height(wide)).toBeLessThan(height(normal))
})

test('column tiers: the other tabs stay one capped column when wide', async ($, on) => {
  on('state.get', stub({ doc: { shape: 'doc-1', value: DOC }, ledger: LEDGER, tab: tab('evidence') }))
  const wide = await overview($, 110)
  expect(wide.some(x => x.alt === 'Detail')).toBe(false)
  expect(wide.some(x => x.alt === 'Evidence' && x.h > 100)).toBe(true)
})

test('the tab row names three tabs and counts the tools', async ($, on) => {
  on('state.get', stub({ doc: { shape: 'doc-1', value: DOC }, ledger: LEDGER }))
  const terminal = await $.ui.mount({ ...PANE, surface: 'terminal' })
  for (const [key, label] of [['tab-overview', 'Overview'], ['tab-evidence', 'Evidence'], ['tab-tools', 'Tools 1']]) {
    expect((await terminal.find({ key }))?.text).toBe(label)
  }
  await terminal.unmount()
  const desktop = await $.ui.mount({ ...PANE, surface: 'desktop' })
  for (const key of ['tab-overview', 'tab-evidence', 'tab-tools']) expect(await desktop.find({ key })).toBeDefined()
  const svg = await drawn(desktop)
  for (const word of ['>Overview<', '>Evidence<', '>Tools<', '>1<']) expect(svg).toContain(word)
  await desktop.unmount()
})

test('the stored tab picks the sections, on every surface', async ($, on) => {
  on('state.get', stub({ doc: { shape: 'doc-1', value: DOC }, ledger: LEDGER, tab: tab('tools') }))
  const terminal = await $.ui.mount({ ...PANE, surface: 'terminal' })
  expect((await terminal.find({ type: 'Text', text: /^activity$/ }))?.text).toBe('activity')
  expect((await terminal.find({ type: 'Text', text: /^tools$/ }))?.text).toBe('tools')
  expect(await terminal.find({ type: 'Text', text: /^live$/ })).toBeUndefined()
  await terminal.unmount()
  const desktop = await $.ui.mount({ ...PANE, surface: 'desktop' })
  const svg = await drawn(desktop)
  expect(svg).toContain('>activity<')
  expect(svg).toContain('>by saved tokens<')
  expect(svg).not.toContain('>live<')
  expect(await desktop.find({ key: 'tb-search' })).toBeDefined()
  await desktop.unmount()
})

test('an empty window with calls elsewhere shows the warning, not charts', async ($, on) => {
  const empty = JSON.stringify({ ...JSON.parse(DOC), calls: 0, elsewhere: { calls: 2, repos: [{ name: 'other', calls: 2 }] } })
  on('state.get', stub({ doc: { shape: 'doc-1', value: empty } }))
  const ui = await $.ui.mount({ ...PANE, surface: 'desktop' })
  expect(await drawn(ui)).toContain('2 calls in other repos: other')
  expect(await drawn(ui)).not.toContain('>live<')
  await ui.unmount()
})

test('a failed poll shows the actionable error with a retry', async ($, on) => {
  on('state.get', stub({ error: { shape: 'error-1', value: 'eg not found: install it and put it on PATH' } }))
  const ui = await $.ui.mount({ ...PANE, surface: 'desktop' })
  const svg = await drawn(ui)
  expect(svg).toContain('eg not found')
  expect(svg).toContain('Cannot read engram')
  expect(svg).toContain('text-decoration="underline"')
  expect((await ui.find({ key: 'retry' }))?.text).toBe('retry')
  await ui.unmount()
})

test('engram MCP calls without root are routed to the session folder', async ($, on) => {
  const seen: unknown[] = []
  on('clock.every', () => ({ value: {} }))
  on('command.register', () => ({ value: { command: 'engram' } }))
  on('ui.open', () => ({ value: { isPlaced: true } }))
  on('session.start', (_, e) => ({ cwd: e.cwd }))
  on('tool.call', (_, e) => {
    seen.push((e as { root?: string }).root)
    return { result: {} }
  })

  await $.session.start({ cwd: '/work/repo', surface: 'desktop', isInteractive: true })
  await $.tool.call({ tool: 'mcp__engram__search', terms: 'x' })
  await $.tool.call({ tool: 'mcp__engram__search', terms: 'x', root: '/other' })
  expect(seen).toEqual(['/work/repo', '/other'])
})

test('a discovery command gets one reminder with its result, then a quiet window', async ($, on) => {
  on('clock.every', () => ({ value: {} }))
  on('command.register', () => ({ value: { command: 'engram' } }))
  on('ui.open', () => ({ value: { isPlaced: true } }))
  on('session.start', (_, e) => ({ cwd: e.cwd }))
  on('tool.call', () => ({ result: {} }))

  await $.session.start({ cwd: '/work/repo', surface: 'desktop', isInteractive: true })
  const first = await $.tool.call({ tool: 'Bash', command: 'rg -n toViewModel src' })
  expect(first.context?.[0]).toMatch(/mcp__engram__search/)
  const again = await $.tool.call({ tool: 'Bash', command: 'rg -n other src' })
  expect(again.context).toBeUndefined()
  const filter = await $.tool.call({ tool: 'Bash', command: 'cargo test | grep FAILED' })
  expect(filter.context).toBeUndefined()
})

test('the evidence card shows measured sizes and the gap once enough calls were timed', async ($, on) => {
  const e = (t: number, k: string, n: number, ms: number) => ({ t, k, n, ms })
  const ledger = [
    e(5, 'eg:search', 400, 10), e(6, 'eg:search', 400, 12), e(7, 'eg:context', 400, 14),
    e(8, 'discover', 1200, 40), e(9, 'discover', 1200, 50), e(10, 'discover', 1200, 60),
  ]
  on('state.get', stub({ doc: { shape: 'doc-1', value: DOC }, ledger: { shape: 'ledger-1', value: ledger }, tab: tab('evidence') }))
  const terminal = await $.ui.mount({ ...PANE, surface: 'terminal' })
  expect((await terminal.find({ type: 'Text', text: /^tokens per call$/ }))?.text).toBe('tokens per call')
  expect((await terminal.find({ type: 'Text', text: /^latency p50$/ }))?.text).toBe('latency p50')
  expect((await terminal.find({ type: 'Text', text: /^100\/call/ }))?.text).toMatch(/100\/call/)
  expect((await terminal.find({ type: 'Text', text: /67% smaller/ }))?.text).toMatch(/67% smaller/)
  await terminal.unmount()
  const desktop = await $.ui.mount({ ...PANE, surface: 'desktop' })
  const svg = await drawn(desktop)
  for (const word of ['>tokens per call<', '>latency p50<', '67% smaller', '>evidence \u00B7 measured<']) expect(svg).toContain(word)
  await desktop.unmount()
})

test('the loop card appears once edits exist and shows what happened around them', async ($, on) => {
  const kinds = ['eg:mem_query', 'eg:search', 'edit', 'eg:reuse']
  on('state.get', stub({
    doc: { shape: 'doc-1', value: DOC },
    ledger: { shape: 'ledger-1', value: kinds.map((k, i) => ({ t: 5 + i, k })) },
  }))
  const ui = await $.ui.mount({ ...PANE, surface: 'desktop' })
  const svg = await drawn(ui)
  expect(svg).toContain('>loop<')
  expect(svg).toContain('>Search before edit<')
  expect(svg).toContain('>mem_query at start<')
  await ui.unmount()
})

test('prompt.compose appends cached directives when engram is offered', async ($, on) => {
  on('state.get', stub({ directives: { shape: 'directives-1', value: 'key=d1 [directive] (always) DO: stay concise' } }))
  on('prompt.compose', () => ({ sections: [] }))

  const withEngram = await $.prompt.compose({ promptModel: 'claude-opus-5-5', outputStyle: null, traits: [], surfaces: [], tools: ['Bash', 'mcp__engram__search'] })
  expect(withEngram.sections.some(s => s.id === 'engram-sidebar:directives' && s.text.includes('Active user directives:\nkey=d1'))).toBe(true)

  const withoutEngram = await $.prompt.compose({ promptModel: 'claude-opus-5-5', outputStyle: null, traits: [], surfaces: [], tools: ['Bash', 'Read'] })
  expect(withoutEngram.sections.some(s => s.id === 'engram-sidebar:directives')).toBe(false)
})

test('session.start and mem_write refresh directives and eg:reuse emits WRITE_HINT once after 3 edits', async ($, on) => {
  const processCalls: string[][] = []
  on('clock.every', () => ({ value: {} }))
  on('session.info', () => ({ value: { state: 'idle' } }))
  on('command.register', () => ({ value: { command: 'engram' } }))
  on('ui.open', () => ({ value: { isPlaced: true } }))
  on('session.start', (_, e) => ({ cwd: e.cwd }))
  on('tool.call', () => ({ result: {} }))
  on('process.run', (_, e: { argv: string[] }) => {
    processCalls.push(e.argv)
    if (e.argv.includes('directive')) {
      return { value: { exitCode: 0, stdout: 'eg: memory caveat\nkey=d1 [directive] (always) DO: stay concise\n', stderr: '' } }
    }
    return { value: { exitCode: 0, stdout: DOC, stderr: '' } }
  })

  await $.session.start({ cwd: '/work/repo', surface: 'desktop', isInteractive: true })
  expect(processCalls.some(argv => argv.includes('--kind') && argv.includes('directive'))).toBe(true)

  const beforeCalls = processCalls.length
  await $.tool.call({ tool: 'mcp__engram__mem_write', key: 'd2', body: 'DO: test', kind: 'directive' })
  expect(processCalls.slice(beforeCalls).some(argv => argv.includes('--kind') && argv.includes('directive'))).toBe(true)

  for (let i = 0; i < 3; i++) await $.tool.call({ tool: 'Edit' })
  const reuse1 = await $.tool.call({ tool: 'mcp__engram__reuse' })
  expect(reuse1.context?.[0]).toMatch(/mem_write/)

  const reuse2 = await $.tool.call({ tool: 'mcp__engram__reuse' })
  expect(reuse2.context).toBeUndefined()
})
