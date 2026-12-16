import type { ToolRow, ViewModel } from './session-view'
import { bar, card, chips, divider, pill, TEXT_KEY } from './ui'
import type { Els } from './ui'

// Tools tab: activity over time and the ranked tool list. A tap on a row
// opens its p50/p95, misses, errors and stale counts.

type P = { els: Els; vm: ViewModel; selected: string; onTool: (name: string) => Promise<void> }

export function activity({ els, vm }: Pick<P, 'els' | 'vm'>) {
  const { Box, Text } = els
  const a = vm.activity
  return card(
    els,
    { title: 'activity', subheader: [a.rate, `${a.bars.reduce((n, b) => n + b.calls, 0)} calls`].filter(Boolean).join('  ') },
    <Text dimColor size="caption" mono tabular>{a.summary}</Text>,
    a.from !== '' && (
      <Box flexDirection="row" justifyContent="space-between">
        <Text dimColor size="caption" mono tabular>{a.from}</Text>
        <Text dimColor size="caption" mono tabular>{a.peakAt === '' ? `peak ${a.peak}` : `peak ${a.peak} at ${a.peakAt}`}</Text>
        <Text dimColor size="caption" mono tabular>{a.to}</Text>
      </Box>
    ),
  )
}

function toolRow(p: P, t: ToolRow) {
  const { Box, Text, Button } = p.els
  return (
    <Box flexDirection="column" key={`t-${t.name}`} gap={0}>
      <Box flexDirection="row" justifyContent="space-between" alignItems="center">
        <Button plain key={`tb-${t.name}`} label={t.name} onPress={() => p.onTool(t.name)} />
        <Box flexDirection="row" gap={1} alignItems="center">
          <Text size="caption" mono tabular color={TEXT_KEY[t.level]}>{t.saved}</Text>
          {pill(p.els, `${Math.round(t.sharePct)}%`)}
        </Box>
      </Box>
      {bar(p.els, t.sharePct, 'accent')}
      {chips(p.els, t.chips)}
      {p.selected === t.name && t.detail.map(d => (
        <Box flexDirection="row" justifyContent="space-between" paddingLeft={1} key={`d-${d.label}`}>
          <Text dimColor size="caption">{d.label}</Text>
          <Text size="caption" mono tabular>{d.value}</Text>
        </Box>
      ))}
    </Box>
  )
}

export function toolsList(p: P) {
  if (p.vm.tools.length === 0) return null
  const rows = p.vm.tools.flatMap((t, i) => [...(i > 0 ? [divider(p.els)] : []), toolRow(p, t)])
  return card(p.els, { title: 'tools', subheader: 'by saved tokens' }, rows)
}

export const toolsTab = (p: P) => [activity(p), toolsList(p)]
