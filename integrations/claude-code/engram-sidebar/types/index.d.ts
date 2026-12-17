declare module 'claude-code' {
  interface PluginState {
    'engram-sidebar': {
      // Raw `eg session --json` stdout; parsed while drawing.
      doc: Shaped<string>
      // Error line from the last poll; empty when it succeeded.
      error: Shaped<string>
      // Host-only signal: kind and Unix seconds of discovery, read, edit and engram calls (last 7 days), with the measured
      // result length `n`, duration `ms`, and the `sym` and `h` flags; never command or result text.
      ledger: Shaped<{ t: number; ts_ms?: number; k: string; repo?: string; sub?: boolean; n?: number; ms?: number; sym?: boolean; h?: boolean }[]>
      // Unix seconds of the last reminder attached to a discovery result.
      lastHint: Shaped<number>
      // Session start (Unix seconds) and working directory for `eg session`.
      startedAt: Shaped<number>
      cwd: Shaped<string>
      // Selected window id and the tool row opened for detail.
      win: Shaped<string>
      // Active tab: overview, evidence or tools; kept across polls like the window.
      tab: Shaped<string>
      selTool: Shaped<string>
      // True after the person hid the capsule band; cleared at session start.
      bandHidden: Shaped<boolean>
      // The `eg` binary that last ran; empty until one resolves.
      egPath: Shaped<string>
      // Cached compact directive lines for prompt.compose injection.
      directives: Shaped<string>
      // Unix seconds when the post-reuse mem_write hint was last emitted (0 until emitted).
      lastWriteHint: Shaped<number>
      // True while a Rebuild Index `eg build` runs, so a second press is ignored.
      building: Shaped<boolean>
    }
  }
}
