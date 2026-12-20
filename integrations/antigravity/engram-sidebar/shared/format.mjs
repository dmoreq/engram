// GENERATED from integrations/shared/format.ts by scripts/sync-sidebar-view.sh. Do not edit.
// Number formats shared by the view model and the evidence rows.

export function formatTokens(n        )         {
  if (n >= 1_000_000) return `${(n / 1_000_000).toFixed(1)}M`
  if (n >= 1_000) return `${(n / 1_000).toFixed(1)}k`
  return String(n)
}
