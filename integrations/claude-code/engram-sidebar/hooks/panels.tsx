import type { TabId } from './session-view'
import type { Base, PaneProps } from './pane-types'
import type { SvgFn } from './ui'
import { capPct, column, shares, tierOf } from './panel-kit'
import { overviewBlocks, overviewColumns, attention, footer } from './panel-overview'
import { evidenceBlocks } from './panel-evidence'
import { engineBlocks, progressBlock } from './panel-engine'
import { activity, toolRow, toolsFoot, toolsHead } from './panel-tools'
import { TAB_BOX, errorSvg, headerSvg, retrySvg, tabParts, waitingSvg, windowParts } from './panel-chrome'
import type { ViewModel } from './session-view'

// Desktop panes: every card is an Svg drawn on the design's pixel grid; the
// pressable parts (header refresh, tabs, window buttons, tool rows, retry,
// Hide) are plain Buttons that hold an Svg, so a press works anywhere on them.
// No state and no motion. A host without Svg uses pane.tsx's Box and Text.

type Els = Base['els']
const rowOf = (Box: Els['Box'], key: string, ...kids: unknown[]) => <Box key={key} flexDirection="row" gap={0}>{kids}</Box>
const colOf = (Box: Els['Box'], ...kids: unknown[]) => <Box flexDirection="column" gap={0}>{kids}</Box>

function chrome(p: Base, Svg: SvgFn, vm: ViewModel | null, updated: string, tabs: boolean) {
  const { Box, Button } = p.els
  const win = windowParts(updated, p.active)
  return [
    <Button plain key="refresh" label="Refresh" onPress={p.onRefresh}><Svg source={headerSvg(vm?.status ?? null)} alt="engram" /></Button>,
    tabs && vm !== null && rowOf(Box, 'tabs', ...tabParts(vm, p.tab).map((t, i) => (
      <Box key={`tabw-${t.id}`} width={`${shares(TAB_BOX)[i]}%`}>
        <Button plain key={`tab-${t.id}`} label={t.id === 'tools' && vm.tools.length > 0 ? `${t.label} ${vm.tools.length}` : t.label} onPress={() => p.onTab(t.id as TabId)}>
          <Svg source={t.svg} alt={t.label} />
        </Button>
      </Box>
    ))),
    (tabs ? p.tab === 'overview' : true) && rowOf(Box, 'windows',
      <Box key="updated" width={`${shares(win.boxes)[0]}%`}><Svg source={win.leftSvg} alt={updated} /></Box>,
      ...win.pills.map((w, i) => (
        <Box key={`ww-${w.id}`} width={`${shares(win.boxes)[i + 1]}%`}>
          <Button plain key={`w-${w.id}`} label={w.label} onPress={() => p.onWindow(w.id)}><Svg source={w.svg} alt={w.label} /></Button>
        </Box>
      ))),
  ]
}

function toolsBody(p: PaneProps, Svg: SvgFn) {
  const { Button } = p.els
  return [
    <Svg key="activity" source={activity(p.vm)} alt="Activity" />,
    p.vm.tools.length > 0 && <Svg key="tools-head" source={toolsHead()} alt="Tools" />,
    ...p.vm.tools.map((t, i) => (
      <Button plain key={`tb-${t.name}`} label={t.name} onPress={() => p.onTool(t.name)}>
        <Svg source={toolRow(t, i + 1, p.selected === t.name)} alt={t.name} />
      </Button>
    )),
    p.vm.tools.length > 0 && <Svg key="tools-foot" source={toolsFoot()} alt="" />,
  ]
}

function body(p: PaneProps, Svg: SvgFn) {
  if (p.tab === 'evidence') return [<Svg key="evidence" source={column(evidenceBlocks(p.vm), 'Evidence')} alt="Evidence" />]
  if (p.tab === 'engine') return [<Svg key="engine" source={column(engineBlocks(p.vm), 'Engine')} alt="Engine" />]
  if (p.tab === 'tools') return toolsBody(p, Svg)
  return [<Svg key="overview" source={column(overviewBlocks(p.vm, p.error, tierOf(p.columns) === 'compact'), 'Overview')} alt="Overview" />]
}

export function svgReadyPane(p: PaneProps, Svg: SvgFn) {
  const { Box } = p.els
  if (p.vm.kind !== 'ready') {
    const waiting = p.vm.kind === 'waiting'
    return colOf(Box, ...chrome(p, Svg, p.vm, '', false),
      <Svg key="state" source={waitingSvg(waiting)} alt={waiting ? 'Waiting for the first call' : 'No calls in this repo yet'} />,
      <Svg key="rest" source={column([attention(p.vm), footer(p.vm.footer, p.error)], 'engram')} alt="engram" />)
  }
  const strip = progressBlock(p.vm, p.building)
  const head = [
    ...chrome(p, Svg, p.vm, p.vm.updated, true),
    strip !== null && <Svg key="progress" source={column([strip], 'Live progress')} alt="Live progress" />,
  ]
  if (tierOf(p.columns) !== 'wide') return colOf(Box, ...head, ...body(p, Svg))
  // Wide: the 400 px design is capped at one column (440 px) so text keeps its size; the overview adds a second column beside it.
  const cap = (px: number) => `${capPct(px, p.columns)}%`
  const one = (key: string, kids: unknown[]) => <Box key={key} flexDirection="column" width={cap(440)}>{kids}</Box>
  if (p.tab !== 'overview') return colOf(Box, one('wide', [...head, ...body(p, Svg)]))
  const [left, right] = overviewColumns(p.vm, p.error)
  return colOf(Box, one('wide-head', head),
    <Box key="wide-cols" flexDirection="row" width={cap(880)}>
      <Box width="50%"><Svg source={column(left, 'Overview')} alt="Overview" /></Box>
      <Box width="50%"><Svg source={column(right, 'Detail')} alt="Detail" /></Box>
    </Box>)
}

/** Before any document exists: eg missing, too old, or the first poll. */
export function svgErrorPane(p: Base, Svg: SvgFn) {
  const { Box, Button } = p.els
  const failed = p.error !== ''
  return colOf(Box, ...chrome(p, Svg, null, '', false),
    <Svg key="error" source={errorSvg(p.error, failed)} alt={failed ? 'Cannot read engram' : 'Waiting for the first poll'} />,
    failed && <Button plain key="retry" label="retry" onPress={p.onRefresh}><Svg source={retrySvg()} alt="retry" /></Button>)
}
