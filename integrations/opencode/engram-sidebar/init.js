// engram sidebar for OpenCode (contract 2.0 script plugin).
//
// The server part writes `.engram/opencode-sidebar.json`; this script reads it
// back with `client.file.read`, keeps a compact copy in plugin storage and
// renders the panel from it. Storage writes wake the surface, so the panel
// redraws without a timer of its own.
import { client, click, define, every, show, span, spawn, text } from "opencode:plugin"

import { compactSnapshot, renderPanel } from "./view.js"

const PANEL = "engram"
const SNAPSHOT = ".engram/opencode-sidebar.json"
const REFRESH_MS = 1500

export default define((setup) => {
  setup.storageKey("snapshot")

  setup.command({ name: "engram.sidebar", title: "Engram sidebar", slash: "engram", palette: true }, (host) => {
    host.openPanel({ surface: PANEL })
  })

  setup.command({ name: "engram.refresh", title: "Engram: refresh panel", palette: true }, (host) => refresh(host, true))

  setup.surface({ name: PANEL, place: { type: "panel", name: PANEL } }, (view) =>
    renderPanel(view.read.storageGet("snapshot"), view.input?.palette),
  )

  setup.slot({ path: "sidebar.content", kind: "append" }, () =>
    show(text([span("engram", { fg: "text.muted" })], { on_click: click("engram.sidebar") })),
  )

  setup.onEvent(["session.tool.success", "session.tool.failed", "session.execution.succeeded"], (host) => refresh(host))

  spawn(refresh, setup.host)

  // Open beside the session when the plugin activates, the way an IDE restores
  // its side panel. `autoOpen: false` in the plugin options keeps it closed.
  if (setup.options?.autoOpen !== false) {
    const route = setup.host.route?.()
    if (route?.type === "session") setup.host.openPanel({ surface: PANEL, session: route.sessionID })
  }
  every(REFRESH_MS, (host) => {
    refresh(host)
  })
})

/** Read the snapshot, compact it, and store it only when a new one arrived. */
async function refresh(host, force = false) {
  const raw = await readSnapshot(host)
  if (!raw) {
    if (force) host.toast({ variant: "warning", title: "Engram", message: "no sidebar snapshot yet" })
    return
  }
  let snapshot
  try {
    snapshot = JSON.parse(raw)
  } catch {
    return
  }
  const compact = compactSnapshot(snapshot)
  const previous = host.storageGet("snapshot")
  if (!force && previous?.writtenAt === compact.writtenAt) return
  host.storageSet("snapshot", compact)
}

async function readSnapshot(host) {
  try {
    return await client.file.read({ path: SNAPSHOT })
  } catch {}
  const directory = host.info?.().location?.directory
  if (!directory) return null
  try {
    return await client.file.read({ path: `${directory}/${SNAPSHOT}` })
  } catch {
    return null
  }
}
