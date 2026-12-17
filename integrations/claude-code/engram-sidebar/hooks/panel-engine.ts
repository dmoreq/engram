// GENERATED from integrations/shared/panel-engine.ts by scripts/sync-sidebar-view.sh. Do not edit.
// Engine tab as Svg blocks: Index, Judge, Memory. Pure ViewModel -> Svg.

import type { ViewModel } from './session-view.ts'
import { CW, X, card, clip, eyebrow, rect, text, track } from './panel-kit.ts'
import type { Block, Tone } from './panel-kit.ts'

const PAD = 14

function kvRow(y: number, label: string, value: string, tone: Tone = 'text'): string {
  return text(X + PAD, y, clip(label, 160, 11.5), { size: 11.5, fill: 'sub' }) +
    text(X + CW - PAD, y, clip(value, 180, 12, 'mono'), { size: 12, font: 'mono', fill: tone, anchor: 'end' })
}

export type EngineRow = [label: string, value: string, tone: Tone]
export type EngineSection = { group: string; title: string; rows: EngineRow[] }

const pct = (num: number, den: number): string => (den > 0 ? `${((100 * num) / den).toFixed(1)}%` : '100.0%')
const kib = (bytes: number | undefined): string => `${Math.round((bytes ?? 0) / 1024)} KiB`

/** Index, judge and memory as label/value rows; the Svg blocks and the terminal tab both render these. */
export function engineRows(vm: ViewModel): EngineSection[] {
  const idx = vm.engine?.index
  const j = vm.engine?.judge
  const m = vm.engine?.memory
  const stale = idx?.stale_files ?? 0
  const index: EngineRow[] = !idx || idx.exists === false
    ? [['Status', 'index absent (run eg build)', 'warn']]
    : idx.corrupt
      ? [['Status', 'corrupt index (run eg build)', 'bad']]
      : [
          ['Status', idx.building ? 'building...' : stale > 0 ? `${stale} stale` : 'fresh', idx.building ? 'accent' : stale > 0 ? 'warn' : 'ok'],
          ['Files / Symbols', `${idx.files ?? 0} / ${idx.symbols ?? 0}`, 'text'],
          ['Edges (resolved)', `${idx.edges ?? 0} (${pct(idx.resolved_edges ?? 0, idx.edges ?? 0)})`, 'text'],
          ['Parsed without errors', pct(Math.max(0, (idx.files ?? 0) - (idx.parse_errors ?? 0)), idx.files ?? 0), (idx.parse_errors ?? 0) > 0 ? 'warn' : 'text'],
          ['DB Size', `${kib(idx.db_bytes)} (v${idx.schema_version ?? '?'})`, 'sub'],
        ]
  const judge: EngineRow[] = !j || !j.available
    ? [['Status', 'judge absent (optional)', 'idle']]
    : [
        ['Registry', j.registry_ok ? 'ok' : 'missing', j.registry_ok ? 'ok' : 'warn'],
        ['Embeddings', `${j.embedded ?? 0} / ${j.eligible ?? 0}`, 'text'],
        ...Object.entries(j.by_lang ?? {}).map(([lang, v]): EngineRow => [lang, `${v.embedded} / ${v.eligible} (${pct(v.embedded, v.eligible)})`, 'sub']),
        ['Cache Size', kib(j.cache_bytes), 'sub'],
        ...(j.embed_status ? [[
          'Worker',
          `${j.embed_status.state ?? 'idle'} (${j.embed_status.done ?? 0}/${j.embed_status.total ?? 0})`,
          j.embed_status.state === 'failed' || j.embed_status.state === 'stale_crash' ? 'bad' as Tone : 'accent' as Tone,
        ] as EngineRow] : []),
      ]
  const mix = Object.entries(m?.kind_mix ?? {}).map(([k, v]) => `${k.slice(0, 4)} ${v}`).join('  ')
  const memory: EngineRow[] = !m || m.exists === false
    ? [['Status', 'memory absent', 'idle']]
    : m.corrupt
      ? [['Status', 'corrupt memory.db', 'bad']]
      : [
          ['Current Notes', String(m.notes ?? 0), 'ok'],
          ...(mix === '' ? [] : [['Kinds', mix, 'sub'] as EngineRow]),
          ['DB Size', kib(m.db_bytes), 'sub'],
        ]
  return [
    { group: 'Code graph index', title: 'engine · index', rows: index },
    { group: 'Semantic judge', title: 'engine · judge', rows: judge },
    { group: 'Project memory', title: 'engine · memory', rows: memory },
  ]
}

export type Progress = { tag: 'BUILD' | 'EMBED' | 'ACTIVE'; title: string; right: string; pct: number | null; meta: string }

/** The one running thing to show above every tab: an index build, an embed run, or the newest in-flight call. */
export function progressStrip(vm: ViewModel, building = false, now = Date.now()): Progress | null {
  const emb = vm.engine?.judge?.embed_status
  const pending = vm.pending ?? []
  if (building || vm.engine?.index?.building) return { tag: 'BUILD', title: 'eg build · indexing', right: 'running', pct: null, meta: '' }
  if (emb?.state === 'running') {
    const done = emb.done ?? 0
    const total = emb.total ?? 0
    const p = total > 0 ? Math.round((100 * done) / total) : 0
    const rate = emb.sym_per_sec ?? 0
    const left = rate > 0 && total > done ? ` · ${((total - done) / rate).toFixed(1)}s left` : ''
    return { tag: 'EMBED', title: `${emb.lang || 'symbols'} ${done} / ${total}`, right: `${p}%`, pct: p, meta: rate > 0 ? `${Math.round(rate)} sym/s${left}` : '' }
  }
  const top = pending[pending.length - 1]
  if (top === undefined) return null
  return {
    tag: 'ACTIVE', title: `${top.k}${top.sub ? ' (sub)' : ''}`, right: `${Math.max(0, (now - top.startedMs) / 1000).toFixed(1)}s`,
    pct: null, meta: pending.length > 1 ? `${pending.length} active calls` : '',
  }
}

/** Live Progress strip as one Svg block; null while nothing runs. */
export function progressBlock(vm: ViewModel, building = false): Block | null {
  const p = progressStrip(vm, building)
  if (p === null) return null
  const h = PAD + 13 + 12 + 22 + (p.pct !== null ? 10 : 0) + (p.meta !== '' ? 18 : 0) + PAD
  return {
    h,
    draw: y => card(y, h) + eyebrow(X + PAD, y + PAD + 10, `live progress · ${p.tag.toLowerCase()}`) +
      kvRow(y + PAD + 28, p.title, p.right, 'accent') +
      (p.pct !== null ? track(X + PAD, y + PAD + 40, CW - 2 * PAD, p.pct, 'accent') : '') +
      (p.meta !== '' ? text(X + PAD, y + h - PAD - 2, p.meta, { size: 11, font: 'mono', fill: 'sub' }) : ''),
  }
}

const sectionBlock = (s: EngineSection): Block => {
  const h = PAD + 13 + 12 + s.rows.length * 22 + PAD
  return {
    h,
    draw: y => card(y, h) + eyebrow(X + PAD, y + PAD + 10, s.title) +
      s.rows.map(([l, v, t], i) => kvRow(y + PAD + 28 + i * 22, l, v, t)).join(''),
  }
}

const groupTitle = (label: string): Block => ({
  h: 26,
  draw: y => text(X + 4, y + 22, label, { size: 20, font: 'serif', italic: true }),
})

export const engineBlocks = (vm: ViewModel): (Block | null)[] => [
  ...engineRows(vm).flatMap(sec => [groupTitle(sec.group), sectionBlock(sec)]),
  { h: 20, draw: y => rect(X + PAD, y + 8, CW - 2 * PAD, 1, 'line') },
]
