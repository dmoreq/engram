// Server part: read `eg session --json` for the location and publish the view
// model as a snapshot file the GUI script reads back with `client.file.read`.
//
// The GUI script cannot capture process output, so this part owns the spawn.
// Refresh cadence follows the sidecar design: 1.5 s while the panel is open is
// enough for a 30 ms read, and an unchanged payload writes nothing.
import { Plugin } from "@opencode/plugin"
import { join } from "node:path"

import { resolveEg, runSessionJson, snapshotPayload, writeSnapshot } from "./eg.mjs"
import { toViewModel } from "./shared/session-view.ts"

const REFRESH_MS = 1500
const TMP_NOTE = "opencode-sidebar"

type Snapshot = ReturnType<typeof snapshotPayload>

function message(error: unknown): string {
  if (error instanceof Error) return error.message.split("\n")[0]
  return String(error)
}

export default Plugin.define({
  id: "engram-sidebar",
  async setup(ctx: any) {
    const root: string = ctx.location?.directory ?? process.cwd()
    const bin = resolveEg()
    let last = ""

    const publish = (payload: Snapshot) => {
      const body = JSON.stringify(payload)
      if (body === last) return
      last = body
      try {
        writeSnapshot(root, payload)
      } catch (error) {
        console.log(`[${TMP_NOTE}] snapshot write failed: ${message(error)}`)
      }
    }

    const tick = () => {
      try {
        const doc = runSessionJson({ bin, root })
        publish(snapshotPayload({ root, vm: toViewModel(doc), version: doc.engram_version ?? null }))
      } catch (error) {
        publish(snapshotPayload({ root, vm: null, error: message(error) }))
      }
    }

    tick()
    const timer = setInterval(tick, REFRESH_MS)
    timer.unref?.()
    console.log(`[${TMP_NOTE}] watching ${join(root, ".engram")} with ${bin}`)
  },
})
