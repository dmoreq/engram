import { CUE, TARGET_PCT } from './session-view'
import type { ViewModel } from './session-view'
import { SURFACE, TONE } from './tokens'
import { bar, bentoTile, card, divider, legend, stack, trend, TEXT_KEY } from './ui'
import type { Els } from './ui'

// Overview tab sections: bento, attention, pillars, loop, live feed. Each
// composes the primitives in ui.tsx from the shared view model; no state, no motion.

type P = { els: Els; vm: ViewModel }

/** Saved (big, sparkline, trend) beside Adoption (target tick) and the hit rate and p95 tiles; breaches below. */
export function bento({ els, vm }: P) {
  const { Box } = els
  const { saved, adoption, baseline, tiles } = vm
  const small = (t: (typeof tiles)[number]) => bentoTile(els, { label: t.label, value: t.value, unit: t.unit, caption: t.caption, valueColor: TEXT_KEY[t.level] })
  // Errors at zero stay out of sight; a breach (reliability, stale) or any error shows.
  const extra = tiles.slice(2).filter(t => t.level !== 'idle')
  return (
    <Box flexDirection="column" gap={1}>
      <Box flexDirection="row" gap={1}>
        {bentoTile(els, {
          label: saved.label, value: saved.value, unit: saved.unit, caption: saved.caption || 'estimated', big: true,
          trend: trend(els, saved.delta, baseline),
        })}
        <Box flexDirection="column" gap={1} flexGrow={1} width="50%">
          {bentoTile(els, { label: adoption.label, value: adoption.value, caption: adoption.caption, big: true, pct: adoption.pct })}
          <Box flexDirection="row" gap={1}>{tiles.slice(0, 2).map(small)}</Box>
        </Box>
      </Box>
      {extra.length > 0 && <Box flexDirection="row" gap={1}>{extra.map(small)}</Box>}
    </Box>
  )
}

/** Warn at about 10% fill, a warn eyebrow, the text in the normal colour. */
export function attention({ els, vm }: P) {
  const { Box, Text } = els
  if (vm.attention.length === 0) return null
  const bad = vm.attention.some(a => a.level === 'bad')
  const rows = vm.attention.flatMap((a, i) => [
    ...(i > 0 ? [divider(els)] : []),
    <Box flexDirection="column" key={`a-${i}`}>
      <Text>{`${CUE[a.level]} ${a.signal}`}</Text>
      <Text dimColor size="caption">{a.action}</Text>
    </Box>,
  ])
  return card(els, { title: 'attention', subheader: String(vm.attention.length), fill: SURFACE.tone('warn'), titleColor: TEXT_KEY[bad ? 'bad' : 'warn'] }, rows)
}

/** One stacked bar and three legend rows; the accent at 100%, 60% and 30% keys Graph, Reuse and Memory. */
export function pillars({ els, vm }: P) {
  const ps = vm.pillars
  const calls = ps.reduce((n, x) => n + x.calls, 0)
  if (calls === 0) return null
  return card(
    els,
    { title: 'pillars', subheader: `${calls} calls` },
    stack(els, ps.map(x => ({ pct: x.sharePct, hue: x.hue }))),
    legend(els, ps.map(x => ({ key: x.key, hue: x.hue, label: x.label, value: x.calls === 0 ? '-' : `${x.calls}  ${x.saved}` }))),
  )
}

/** The loop engram asks of an agent, measured around the host's edits; bars carry the 75% target tick. */
export function loop({ els, vm }: P) {
  const { Box, Text } = els
  if (vm.workflow === null) return null
  const rows = vm.workflow.map(step => (
    <Box flexDirection="column" key={`w-${step.label}`}>
      <Box flexDirection="row" justifyContent="space-between">
        <Text size="caption" weight="medium" wrap="truncate">{step.label}</Text>
        <Text size="caption" mono tabular color={TEXT_KEY[step.level]}>{step.value}</Text>
      </Box>
      {bar(els, step.pct ?? 0, TONE[step.level])}
    </Box>
  ))
  return card(els, { title: 'loop', subheader: `target ${TARGET_PCT}%` }, rows)
}

/** Newest engram calls with the host's discovery and edits between them. */
export function live({ els, vm }: P) {
  const { Box, Text } = els
  const rows = vm.live.rows.map(r => (
    <Box flexDirection="row" key={`f-${r.t}-${r.label}-${r.age}`} gap={1}>
      <Box width="10%"><Text dimColor size="caption" mono tabular wrap="truncate">{r.age}</Text></Box>
      <Box width="20%"><Text size="caption" mono wrap="truncate" weight={r.engram ? 'semibold' : undefined} dimColor={!r.engram} color={TEXT_KEY[r.level]}>{r.label}</Text></Box>
      <Box flexGrow={1}><Text dimColor size="caption" mono tabular wrap="truncate">{r.detail}</Text></Box>
    </Box>
  ))
  return card(els, { title: 'live', subheader: vm.live.status.text }, rows.length === 0 ? <Text dimColor size="caption" mono>{'> waiting for calls_'}</Text> : rows)
}
