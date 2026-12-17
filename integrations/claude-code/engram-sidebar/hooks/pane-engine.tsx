import { bar, card } from './ui'
import { engineRows, progressStrip } from './panel-engine'
import type { PaneProps } from './pane-types'

// Terminal Engine tab and the Live Progress strip, both drawn from the shared
// view-model functions the Svg panels use (panel-engine.ts).

const TEXT_KEY: Record<string, string | undefined> = { warn: 'warning', bad: 'error', accent: 'success' }

/** Running build, embed run or in-flight call; null while nothing runs. */
export function progressCard({ els, vm, building }: Pick<PaneProps, 'els' | 'vm' | 'building'>) {
  const p = progressStrip(vm, building)
  if (p === null) return null
  const { Text } = els
  return card(
    els,
    { title: `live progress · ${p.tag.toLowerCase()}`, subheader: p.right },
    <Text mono size="caption">{p.title}</Text>,
    p.pct !== null && bar(els, p.pct, 'accent'),
    p.meta !== '' && <Text dimColor size="caption" mono>{p.meta}</Text>,
  )
}

export function engineTab({ els, vm, building, onBuild }: Pick<PaneProps, 'els' | 'vm' | 'building' | 'onBuild'>) {
  const { Box, Text, Button } = els
  const missing = vm.engine?.index?.exists === false || vm.engine?.index?.corrupt === true
  return [
    ...engineRows(vm).map(sec => (
      <Box key={sec.title}>
        {card(
          els,
          { title: sec.title },
          sec.rows.map(([label, value, tone]) => (
            <Box key={`${sec.title}-${label}`} flexDirection="row" justifyContent="space-between">
              <Box flexShrink={1}><Text size="caption" dimColor wrap="truncate">{label}</Text></Box>
              <Text size="caption" mono tabular wrap="truncate" color={TEXT_KEY[tone]} dimColor={tone === 'sub' || tone === 'idle'}>{value}</Text>
            </Box>
          )),
        )}
      </Box>
    )),
    <Box key="eng-actions" flexDirection="row" gap={2}>
      <Button plain onPress={onBuild}><Text underline>{building ? 'building...' : 'Rebuild Index'}</Text></Button>
      <Text dimColor size="caption" mono>{`fix: ${missing ? 'eg build' : 'eg doctor'}`}</Text>
    </Box>,
  ]
}
