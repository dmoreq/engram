import type { TabId, ViewModel, WindowId } from './session-view'
import type { Els, SvgFn } from './ui'

// Props shared by the two pane renderers: the Svg panels (desktop) and the
// Box and Text fallback (terminal).

export type Base = {
  els: Els
  /** Set where the surface draws Svg (desktop); the terminal leaves it out. */
  svg: SvgFn | undefined
  active: WindowId
  tab: TabId
  error: string
  onWindow: (id: WindowId) => Promise<void>
  onTab: (id: TabId) => Promise<void>
  onRefresh: () => Promise<void>
  onBuild: () => Promise<void>
  building: boolean
  /** Where the host seated the pane: a `widget` gets the compact summary only. */
  placement?: string
  onHide: () => Promise<void>
}
export type PaneProps = Base & {
  vm: ViewModel
  selected: string
  onTool: (name: string) => Promise<void>
}
