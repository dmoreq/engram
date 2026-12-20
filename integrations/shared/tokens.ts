// Design tokens for the engram sidebar ("Soft One": One Light / One Dark Pro).
// Pure data only; CSS custom properties in `styles.css` mirror these values.
// Static only: colour, never motion.

export type Level = 'ok' | 'warn' | 'bad' | 'idle'
/** Semantic hue roles used across view-model structures. */
export type Hue = 'accent' | 'accent60' | 'accent30' | 'warn' | 'bad' | 'neutral'

export type SoftOneTokens = {
  bg: string
  surface: string
  'surface-sunken': string
  border: string
  ink: string
  'ink-muted': string
  'ink-subtle': string
  'on-ink': string
  gemini: string
  'gemini-ink': string
  'gemini-tint': string
  claude: string
  'claude-ink': string
  'claude-tint': string
  ok: string
  'ok-ink': string
  'ok-tint': string
  warn: string
  'warn-ink': string
  'warn-tint': string
  danger: string
  'danger-ink': string
  'danger-tint': string
  accent: string
  'accent-tint': string
  'accent-soft': string
}

export const SOFT_ONE_LIGHT: SoftOneTokens = {
  bg: '#F2F2F3',
  surface: '#FFFFFF',
  'surface-sunken': '#E5E5E6',
  border: '#DBDBDC',
  ink: '#383A42',
  'ink-muted': '#696C77',
  'ink-subtle': '#676A74',
  'on-ink': '#FFFFFF',
  gemini: '#4078F2',
  'gemini-ink': '#2F5FC4',
  'gemini-tint': '#E4ECFD',
  claude: '#D7893A',
  'claude-ink': '#9A5B0A',
  'claude-tint': '#F7E9D9',
  ok: '#50A14F',
  'ok-ink': '#3B7D3A',
  'ok-tint': '#E3F1E2',
  warn: '#C18401',
  'warn-ink': '#8A5F00',
  'warn-tint': '#F8EED3',
  danger: '#E45649',
  'danger-ink': '#C0392B',
  'danger-tint': '#FBE4E1',
  accent: '#A626A4',
  'accent-tint': '#F3E3F3',
  'accent-soft': '#E8CCE8',
}

export const SOFT_ONE_DARK: SoftOneTokens = {
  bg: '#21252B',
  surface: '#282C34',
  'surface-sunken': '#2C313A',
  border: '#333842',
  ink: '#D7DAE0',
  'ink-muted': '#8B929E',
  'ink-subtle': '#7F848E',
  'on-ink': '#282C34',
  gemini: '#61AFEF',
  'gemini-ink': '#61AFEF',
  'gemini-tint': '#25344A',
  claude: '#D19A66',
  'claude-ink': '#D19A66',
  'claude-tint': '#3C3029',
  ok: '#98C379',
  'ok-ink': '#98C379',
  'ok-tint': '#2E3A2C',
  warn: '#E5C07B',
  'warn-ink': '#E5C07B',
  'warn-tint': '#3A3527',
  danger: '#E06C75',
  'danger-ink': '#E06C75',
  'danger-tint': '#3C2A2E',
  accent: '#C678DD',
  'accent-tint': '#342C42',
  'accent-soft': '#4A3D5C',
}
