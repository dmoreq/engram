import type { ViewModel } from './session-view'
import { SURFACE, TONE } from './tokens'
import { bar, bentoTile, card, divider, legend, stack, TEXT_KEY } from './ui'
import type { Els } from './ui'

// Evidence tab: what the host measured, never the savings estimate.

type P = { els: Els; vm: ViewModel }

/** Two headline tiles: tokens per call and latency p50. */
function headline({ els, vm }: P) {
  const { Box } = els
  if (vm.proof === null) return null
  return (
    <Box flexDirection="row" gap={1}>
      {vm.proof.tiles.map(t => bentoTile(els, { label: t.label, value: t.value, unit: t.unit, caption: t.caption, big: true }))}
    </Box>
  )
}

/** Result size per path: tokens per call, longest bar = 100%. */
function sizes({ els, vm }: P) {
  const { Box, Text } = els
  const proof = vm.proof
  if (proof === null) return null
  const max = Math.max(1, ...proof.sizes.map(s => s.avg))
  const rows = proof.sizes.filter(s => s.calls > 0).map(s => (
    <Box flexDirection="column" key={`sz-${s.key}`}>
      <Box flexDirection="row" justifyContent="space-between">
        <Text size="caption" weight="medium">{s.label}</Text>
        <Text size="caption" mono tabular>{s.value}</Text>
      </Box>
      {bar(els, (100 * s.avg) / max, s.hue)}
    </Box>
  ))
  return card(els, { title: 'tokens per call', subheader: 'by where the answer came from' }, rows)
}

/** The comparison in plain words, in a card at about 10% accent. */
function gap({ els, vm }: P) {
  const { Text } = els
  if (vm.proof === null || vm.proof.gap === '') return null
  return card(els, { title: 'gap', fill: SURFACE.tone('accent') }, <Text>{vm.proof.gap}</Text>)
}

function proofRows({ els, vm }: P) {
  const { Box, Text } = els
  const rows = vm.proof?.rows ?? []
  if (rows.length === 0) return null
  return card(
    els,
    { title: 'proof' },
    rows.flatMap((r, i) => [
      ...(i > 0 ? [divider(els)] : []),
      <Box flexDirection="row" justifyContent="space-between" key={`pf-${r.label}`}>
        <Box flexDirection="column" width="70%">
          <Text size="caption" weight="medium">{r.label}</Text>
          <Text dimColor size="caption">{r.caption}</Text>
        </Box>
        <Text mono tabular color={TEXT_KEY[r.level]}>{r.value}</Text>
      </Box>,
    ]),
  )
}

function outcomes({ els, vm }: P) {
  if (vm.outcomes.length === 0) return null
  return card(
    els,
    { title: 'outcomes' },
    stack(els, vm.outcomes.map(o => ({ pct: o.pct, hue: TONE[o.level] }))),
    legend(els, vm.outcomes.map(o => ({ key: o.key, hue: TONE[o.level], label: o.label, value: String(o.count) }))),
  )
}

export function evidenceTab(p: P) {
  const { Text } = p.els
  const none = p.vm.proof === null
  return [
    headline(p), sizes(p), gap(p), proofRows(p),
    none && card(p.els, { title: 'evidence' }, <Text dimColor size="caption" mono>{'> waiting for measured calls_'}</Text>),
    outcomes(p),
    <Text key="ledger-note" dimColor size="caption">Measured by the host: result length / 4 per token; kind, time and size only, never command text.</Text>,
  ]
}
