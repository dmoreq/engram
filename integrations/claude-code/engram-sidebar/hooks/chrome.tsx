import type { Els } from './ui'
import { TEXT_KEY, pill } from './ui'
import { TABS, WINDOWS } from './session-view'
import type { TabId, ViewModel, WindowId } from './session-view'

// Pane chrome shared by every tab: header (mark, wordmark, status, refresh),
// the tab row, and the window switch. The header never names the project or
// the branch.

export type ChromeProps = {
  els: Els
  active: WindowId
  tab: TabId
  onWindow: (id: WindowId) => Promise<void>
  onTab: (id: TabId) => Promise<void>
  onRefresh: () => Promise<void>
}

export function header(p: ChromeProps, status: ViewModel['status'] | null) {
  const { Box, Text, Button } = p.els
  return (
    <Box flexDirection="row" justifyContent="space-between" alignItems="center">
      <Text italic size="heading" weight="semibold">engram</Text>
      <Box flexDirection="row" gap={1} alignItems="center">
        {status !== null && status.pill !== '' && pill(p.els, status.pill, TEXT_KEY[status.level])}
        <Button plain dimColor label="Refresh" onPress={p.onRefresh} />
      </Box>
    </Box>
  )
}

/** Overview, Evidence, Tools with its row count. The active tab is the primary button. */
export function tabs(p: ChromeProps, toolCount: number) {
  const { Box, Button } = p.els
  return (
    <Box flexDirection="row" gap={1} flexWrap="wrap">
      {TABS.map(t => (
        <Button
          key={`tab-${t.id}`}
          plain={t.id === p.tab ? undefined : true}
          variant={t.id === p.tab ? 'primary' : undefined}
          label={t.id === 'tools' && toolCount > 0 ? `${t.label} ${toolCount}` : t.label}
          onPress={() => p.onTab(t.id)}
        />
      ))}
    </Box>
  )
}

/** Window switch with the freshness line beside it. */
export function windowSwitch(p: ChromeProps, updated: string) {
  const { Box, Text, Button } = p.els
  return (
    <Box flexDirection="row" justifyContent="space-between" alignItems="center" flexWrap="wrap">
      <Box flexDirection="row" gap={1} flexWrap="wrap">
        {WINDOWS.map(w => (
          <Button
            key={`w-${w.id}`}
            plain={w.id === p.active ? undefined : true}
            variant={w.id === p.active ? 'primary' : undefined}
            label={w.label}
            onPress={() => p.onWindow(w.id)}
          />
        ))}
      </Box>
      {updated !== '' && <Text dimColor size="caption" mono tabular wrap="truncate">{updated}</Text>}
    </Box>
  )
}
