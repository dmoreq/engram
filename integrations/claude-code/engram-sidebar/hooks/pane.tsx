import { SURFACE } from './tokens'
import { card } from './ui'
import type { Base, PaneProps } from './pane-types'
import { svgErrorPane, svgReadyPane } from './panels'
import { header, tabs, windowSwitch } from './chrome'
import type { ChromeProps } from './chrome'
import { attention, bento, live, loop, pillars } from './pane-overview'
import { evidenceTab } from './pane-evidence'
import { engineTab, progressCard } from './pane-engine'
import { toolsTab } from './pane-tools'
import { capsule } from './band'

// Pane assembly. A host with Svg (desktop) gets the Svg panels from panels.tsx;
// the terminal gets header, tabs and the sections of the active tab as Box and
// Text (pane-overview, pane-evidence, pane-tools). No state, no animation.

const chrome = (p: Base): ChromeProps => p

function footer(p: PaneProps) {
  const { Text } = p.els
  return <Text dimColor size="caption" mono>{p.error === '' ? p.vm.footer : `${p.vm.footer}  |  ${p.error}`}</Text>
}

/** Waiting or elsewhere: a prompt-style line instead of empty charts. */
function emptyPane(p: PaneProps) {
  const { Box, Text } = p.els
  const waiting = p.vm.kind === 'waiting'
  return (
    <Box flexDirection="column" gap={1} paddingX={1}>
      {header(chrome(p), p.vm.status)}
      {windowSwitch(chrome(p), '')}
      {card(
        p.els,
        { title: 'engram' },
        <Text mono size="heading">{waiting ? '> waiting for first call_' : '> no calls in this repo yet_'}</Text>,
        <Text dimColor size="caption">{waiting ? 'Waiting for the first engram call in this window.' : 'Calls from this agent exist in other repositories.'}</Text>,
      )}
      {attention(p)}
      {footer(p)}
    </Box>
  )
}

/** Before any document exists: eg missing, too old, schema skew, or the first poll. */
export function errorPane(p: Base) {
  if (p.svg !== undefined) return svgErrorPane(p, p.svg)
  const { Box, Text, Button } = p.els
  const failed = p.error !== ''
  return (
    <Box flexDirection="column" gap={1} paddingX={1}>
      {header(chrome(p), null)}
      {windowSwitch(chrome(p), '')}
      {card(
        p.els,
        { title: failed ? 'error' : 'engram', ring: failed ? SURFACE.ring('bad') : undefined, titleColor: failed ? 'error' : undefined, fill: undefined },
        <Text italic size="heading">{failed ? 'Cannot read engram' : 'Waiting for the first poll'}</Text>,
        failed && <Text dimColor size="caption" mono>{p.error}</Text>,
        failed && <Button plain key="retry" onPress={p.onRefresh}><Text underline color="error">retry</Text></Button>,
      )}
    </Box>
  )
}

function tabBody(p: PaneProps) {
  const base = { els: p.els, vm: p.vm }
  const progress = progressCard(p)
  const withProgress = (body: unknown[]) => (progress === null ? body : [progress, ...body])
  if (p.tab === 'evidence') return withProgress(evidenceTab(base))
  if (p.tab === 'engine') return withProgress(engineTab({ ...base, building: p.building, onBuild: p.onBuild }))
  if (p.tab === 'tools') return withProgress(toolsTab({ ...base, selected: p.selected, onTool: p.onTool }))
  return [windowSwitch(chrome(p), p.vm.updated), ...withProgress([]), bento(base), attention(base), pillars(base), loop(base), live(base), footer(p)]
}

export function readyPane(p: PaneProps) {
  // A widget seat is small: the capsule summary (adoption, saved tokens, last call, index) instead of the tabbed body.
  if (p.placement === 'widget' && p.vm.kind === 'ready') return capsule(p.els, { svg: p.svg, slots: p.vm.capsule, window: '', onHide: p.onHide })
  if (p.svg !== undefined) return svgReadyPane(p, p.svg)
  if (p.vm.kind !== 'ready') return emptyPane(p)
  const { Box } = p.els
  return (
    <Box flexDirection="column" gap={1} paddingX={1}>
      {header(chrome(p), p.vm.status)}
      {tabs(chrome(p), p.vm.tools.length)}
      {tabBody(p)}
    </Box>
  )
}
