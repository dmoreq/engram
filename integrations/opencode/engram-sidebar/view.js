// Panel renderer: view model snapshot -> contract 2.0 node tree.
//
// Pure: no host calls. The script reads the snapshot from storage and passes the
// palette of the surface, so colours follow the user's theme. Strings mirror
// `integrations/shared/panel-overview.ts` so both hosts read the same.

import { column, row, span, text } from "opencode:plugin"

const MUTED = "text.muted"
const STRONG = "text.base"
const ACCENT = "accent"

/** First candidate the palette knows, else the documented muted token. */
export function token(palette, ...candidates) {
  const known = palette?.colors ?? {}
  for (const candidate of candidates) {
    if (Object.prototype.hasOwnProperty.call(known, candidate)) return candidate
  }
  return MUTED
}

function headline(label, value, caption, palette, valueToken = STRONG) {
  const children = [text([span(label, { fg: token(palette, MUTED) })]), text([span(value, { fg: token(palette, valueToken) })])]
  const node = row(children, { gap: 1 })
  return caption ? column([node, text([span(caption, { fg: token(palette, MUTED) })])], { gap: 0 }) : node
}

function header(pill, palette) {
  return row(
    [
      text([span("engram", { fg: token(palette, ACCENT, STRONG), bold: true })]),
      text([span(pill, { fg: token(palette, MUTED) })]),
    ],
    { gap: 2 },
  )
}

function deltaText(vm) {
  const delta = vm?.saved?.delta
  if (!delta) return ""
  const arrow = delta.text.startsWith("+") ? "↑ " : delta.text.startsWith("-") ? "↓ " : ""
  return `${arrow}${delta.text.replace(/^[+-]/, "")} ${vm.baseline ?? "vs prev"}`
}

/** The panel body: header, saved hero, tiles, pillars, engine line and tools. */
export function renderPanel(snapshot, palette) {
  if (!snapshot) {
    return column(
      [header("waiting", palette), text([span("reading eg session…", { fg: token(palette, MUTED) })])],
      { gap: 1, padding: [1, 2] },
    )
  }
  if (snapshot.error) {
    return column(
      [
        header("check", palette),
        text([span("eg unavailable", { fg: token(palette, "text.delta", STRONG) })]),
        text([span(snapshot.error, { fg: token(palette, MUTED) })], { truncate: true }),
      ],
      { gap: 1, padding: [1, 2] },
    )
  }
  const vm = snapshot.vm
  if (!vm) {
    return column([header("idle", palette), text([span("no session yet", { fg: token(palette, MUTED) })])], {
      gap: 1,
      padding: [1, 2],
    })
  }

  const blocks = [header(vm.status?.pill ?? "Idle", palette), text([span(vm.updated ?? "", { fg: token(palette, MUTED) })])]

  const saved = `${vm.saved.value}${vm.saved.unit ? ` ${vm.saved.unit}` : ""}`
  blocks.push(headline(vm.saved.label, saved, vm.saved.caption, palette, ACCENT))
  const delta = deltaText(vm)
  if (delta) blocks.push(text([span(delta, { fg: token(palette, MUTED) })]))

  const tiles = (vm.tiles ?? []).slice(0, 4)
  if (tiles.length) {
    blocks.push(
      row(
        tiles.map((tile) => text([span(tile.label, { fg: token(palette, MUTED) }), span(` ${tile.value}${tile.unit ?? ""}`, { fg: token(palette, STRONG) })])),
        { gap: 2 },
      ),
    )
  }

  for (const pillar of vm.pillars ?? []) {
    blocks.push(
      text([
        span(pillar.label, { fg: token(palette, MUTED) }),
        span(` ${pillar.sharePct.toFixed(1)}%`, { fg: token(palette, STRONG) }),
        span(` · ${pillar.saved} saved`, { fg: token(palette, MUTED) }),
      ]),
    )
  }

  const engine = vm.engine
  if (engine?.index) {
    const stale = engine.index.staleFiles ? ` · ${engine.index.staleFiles} stale` : ""
    blocks.push(
      text([
        span("index", { fg: token(palette, MUTED) }),
        span(` ${engine.index.symbols} symbols${stale}`, { fg: token(palette, STRONG) }),
      ]),
    )
  }
  const judge = engine?.judge
  if (judge) {
    blocks.push(
      text([
        span("judge", { fg: token(palette, MUTED) }),
        span(` ${judge.available ? "ready" : "off"} · ${judge.embedded}/${judge.eligible} embedded`, {
          fg: token(palette, STRONG),
        }),
      ]),
    )
  }

  const tools = (vm.tools ?? []).slice(0, 5)
  if (tools.length) {
    blocks.push(text([span("tools", { fg: token(palette, MUTED) })]))
    for (const tool of tools) {
      blocks.push(
        text([
          span(tool.name, { fg: token(palette, STRONG) }),
          span(` ${tool.calls} calls · ${tool.saved} saved`, { fg: token(palette, MUTED) }),
        ]),
      )
    }
  }

  if (vm.footer) blocks.push(text([span(vm.footer, { fg: token(palette, MUTED) })]))
  return column(blocks, { gap: 1, padding: [1, 2] })
}

/** Project the snapshot to what the panel draws, so plugin storage stays small. */
export function compactSnapshot(snapshot) {
  if (!snapshot) return null
  const vm = snapshot.vm
  return {
    writtenAt: snapshot.writtenAt ?? null,
    directory: snapshot.directory ?? null,
    version: snapshot.version ?? null,
    error: snapshot.error ?? null,
    vm: vm
      ? {
          kind: vm.kind,
          status: vm.status,
          updated: vm.updated,
          baseline: vm.baseline,
          saved: {
            label: vm.saved?.label,
            value: vm.saved?.value,
            unit: vm.saved?.unit,
            caption: vm.saved?.caption,
            delta: vm.saved?.delta ?? null,
          },
          adoption: vm.adoption ? { label: vm.adoption.label, value: vm.adoption.value, pct: vm.adoption.pct } : null,
          pillars: (vm.pillars ?? []).map((pillar) => ({
            label: pillar.label,
            sharePct: pillar.sharePct,
            saved: pillar.saved,
          })),
          tiles: (vm.tiles ?? []).map((tile) => ({
            label: tile.label,
            value: tile.value,
            unit: tile.unit,
            caption: tile.caption,
            level: tile.level,
          })),
          engine: vm.engine
            ? {
                index: vm.engine.index ?? null,
                judge: vm.engine.judge
                  ? {
                      available: vm.engine.judge.available,
                      embedded: vm.engine.judge.embedded,
                      eligible: vm.engine.judge.eligible,
                    }
                  : null,
              }
            : null,
          tools: (vm.tools ?? []).slice(0, 5).map((tool) => ({ name: tool.name, calls: tool.calls, saved: tool.saved })),
          footer: vm.footer,
        }
      : null,
  }
}
