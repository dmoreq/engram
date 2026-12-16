import type { Els } from './ui'
import { TEXT_KEY } from './ui'
import type { SvgFn } from './ui'
import { svgBand } from './panels'
import type { Slot } from './session-view'

// Capsule band above the prompt: the mark, a few slots (label, value) on one
// row, so the answer to "is engram helping" stays visible while chatting.
// Static; the host redraws it when the shared document changes.

export function capsule(els: Els, o: { svg: SvgFn | undefined; slots: Slot[]; window: string; onHide: () => Promise<void> }) {
  if (o.svg !== undefined) return svgBand(els, o.svg, o)
  const { Box, Text, Button } = els
  return (
    <Box flexDirection="row" justifyContent="space-between" alignItems="center" paddingX={1}>
      <Box flexDirection="row" gap={2} alignItems="center">
        <Text italic>engram</Text>
        {o.slots.map(s => (
          <Box key={`slot-${s.label}`} flexDirection="row" gap={1}>
            <Text dimColor size="caption" mono>{s.label}</Text>
            <Text mono tabular color={TEXT_KEY[s.level]}>{s.value}</Text>
          </Box>
        ))}
        <Text dimColor size="caption" mono>{o.window}</Text>
      </Box>
      <Button plain dimColor label="Hide" onPress={o.onHide} />
    </Box>
  )
}
