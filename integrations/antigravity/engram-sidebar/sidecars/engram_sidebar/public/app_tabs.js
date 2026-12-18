(() => {
  const { esc, formatTok, formatBytes, renderFooter } = window.EngramViews;

  function renderEvidence(vm, meta) {
    const proof = vm.proof;
    const tokTile = proof?.tiles?.[0];
    const latTile = proof?.tiles?.[1];
    const egRow = (proof?.sizes || []).find((s) => s.key === 'engram');
    const shRow = (proof?.sizes || []).find((s) => s.key === 'discover');
    const egTok = egRow && egRow.calls > 0 ? egRow.avg : null;
    const shTok = shRow && shRow.calls > 0 ? shRow.avg : null;
    const breakdown = (proof?.breakdown || []).filter((b) => b.calls > 0);
    const maxTok = Math.max(1, ...breakdown.map((b) => b.avg || 0));

    const outBytes = vm.outBytes || (vm.tools || []).reduce((s, t) => s + (t.avgBytes ? t.avgBytes * t.calls : 0), 0);
    const srcBytes = vm.srcBytes || 0;
    const compRatio = srcBytes > 0 && outBytes > 0 ? `${(srcBytes / outBytes).toFixed(1)}×` : null;

    const totalOut = (vm.outcomes || []).reduce((n, o) => n + o.count, 0);
    const outColors = {
      ok: 'var(--accent)',
      miss: 'var(--warn)',
      ambig: 'var(--a2)',
      blocked: 'var(--sub)',
      err: 'var(--bad)',
      stale: 'var(--warn)',
    };

    const dupCount = vm.dupCount ?? (vm.live?.rows || []).filter((r) => r.dup).length;
    const truncCount = vm.truncCount ?? (vm.outcomes || []).find((o) => o.key === 'trunc')?.count ?? 0;
    const secondLookRow = (proof?.rows || []).find((r) => r.label === 'Needed a second look');
    const secondLookByTool = proof?.secondLookByTool || [];
    const remindersRow = (proof?.rows || []).find((r) => r.label === 'Reminders used');
    const missedRow = (proof?.rows || []).find((r) => r.label === 'Lookups engram could answer');

    return `
      <div class="grid-2">
        <div class="card" style="gap:4px">
          <span class="eb">tokens / call</span>
          <div class="n" style="display:flex;align-items:baseline;gap:5px">
            <span class="hero" style="color:var(--accent)">${esc(tokTile?.value ?? (egTok != null ? String(Math.round(egTok)) : '-'))}</span>
            <span class="sub">${esc(tokTile?.unit ?? 'tok')}</span>
          </div>
          <span class="sub n">${esc(tokTile?.caption || (shTok != null ? `shell search ${Math.round(shTok)} tok` : 'awaiting shell comparison'))}</span>
        </div>
        <div class="card" style="gap:4px">
          <span class="eb">latency p50</span>
          <div class="n" style="display:flex;align-items:baseline;gap:4px">
            <span class="hero">${esc(latTile?.value ?? '-')}</span>
            <span class="sub">${esc(latTile?.unit ?? 'ms')}</span>
          </div>
          <span class="sub n">${esc(latTile?.caption || 'awaiting shell comparison')}</span>
        </div>
      </div>

      ${
        breakdown.length > 0
          ? `<div class="card">
              <div class="row-base"><span class="eb">breakdown by source</span><span class="eb">avg tokens / call</span></div>
              ${breakdown
                .map(
                  (b) => `
                <div class="col-stack" style="gap:5px">
                  <div style="display:flex;align-items:baseline;gap:6px">
                    <span style="font-size:12.5px;font-weight:500">${esc(b.label)}</span>
                    <span class="sub n">${b.calls} calls</span>
                    <span class="mono n" style="margin-left:auto;font-size:12px">${Math.round(b.avg).toLocaleString()}</span>
                  </div>
                  <div class="track"><div style="height:100%;background:${b.hue === 'accent' ? 'var(--accent)' : 'var(--sub)'};width:${Math.max(2, Math.round((100 * b.avg) / maxTok))}%"></div></div>
                </div>
              `,
                )
                .join('')}
              ${proof?.sizeRatio ? `<div class="callout n">${esc(proof.sizeRatio)}</div>` : ''}
              ${proof?.speedup ? `<div class="callout n">${esc(proof.speedup)}</div>` : ''}
            </div>`
          : ''
      }

      ${
        compRatio
          ? `<div class="card">
              <div class="row-base"><span class="eb">context compression</span><span class="eb">vs target source files</span></div>
              <div class="n" style="display:flex;align-items:baseline;gap:6px">
                <span class="hero" style="font-size:36px;color:var(--accent)">${esc(compRatio)}</span>
                <span class="sub">smaller than the files it replaced</span>
              </div>
              <div class="col-stack" style="gap:6px">
                <div class="row-center"><span class="eb" style="width:44px">source</span><div class="track track-lg" style="flex:1"><div style="width:100%;height:100%;background:var(--sub)"></div></div><span class="mono n" style="width:62px;text-align:right;font-size:11.5px">${esc(formatBytes(srcBytes))}</span></div>
                <div class="row-center"><span class="eb" style="width:44px">output</span><div class="track track-lg" style="flex:1"><div style="width:${Math.max(2, Math.min(100, Math.round((100 * outBytes) / srcBytes)))}%;height:100%;background:var(--accent)"></div></div><span class="mono n" style="width:62px;text-align:right;font-size:11.5px">${esc(formatBytes(outBytes))}</span></div>
              </div>
              <span class="sub n">~${formatTok(Math.max(0, Math.round((srcBytes - outBytes) / 4)))} tok avoided</span>
            </div>`
          : ''
      }

      ${
        secondLookRow
          ? `<div class="card">
              <div class="row-base"><span class="eb">needed a second look</span><span class="eb n">${esc(secondLookRow.caption)}</span></div>
              <div class="n" style="display:flex;align-items:baseline;gap:6px">
                <span class="hero" style="font-size:28px">${esc(secondLookRow.value)}</span>
                <span class="sub">followed by rg within 3 steps</span>
              </div>
              ${secondLookByTool
                .map(
                  (s) => `
                <div class="row-center" style="gap:10px">
                  <span class="mono" style="width:70px;font-size:12px">${esc(s.tool)}</span>
                  <div class="track" style="flex:1"><div style="height:100%;background:var(--warn);width:${Math.min(100, s.pct * 3)}%"></div></div>
                  <span class="mono n sub" style="width:64px;text-align:right;font-size:11.5px">${s.pct}%${s.followed ? ` · ${s.followed}` : ''}</span>
                </div>
              `,
                )
                .join('')}
            </div>`
          : ''
      }

      <div class="card" style="gap:0;padding-top:4px;padding-bottom:4px">
        <div class="proof-row">
          <div class="col-stack" style="flex:1;gap:2px"><span style="font-size:12.5px;font-weight:500">Reminders used</span><span class="sub">steering nudges followed by an engram call</span></div>
          <span class="mono n" style="font-size:13px">${esc(remindersRow?.value ?? '0 of 0')}</span>
        </div>
        <div class="proof-row">
          <div class="col-stack" style="flex:1;gap:2px"><span style="font-size:12.5px;font-weight:500">Missed lookups</span><span class="sub">host used rg where engram could answer</span></div>
          <span class="mono n" style="font-size:13px;color:${Number(missedRow?.value || 0) > 0 ? 'var(--warn)' : 'var(--text)'}">${esc(missedRow?.value ?? '0')}</span>
        </div>
        <div class="proof-row">
          <div class="col-stack" style="flex:1;gap:2px"><span style="font-size:12.5px;font-weight:500">Duplicate query waste</span><span class="sub">same query, same index snapshot</span></div>
          <span class="mono n" style="font-size:13px;color:${dupCount > 0 ? 'var(--warn)' : 'var(--text)'}">${dupCount}</span>
        </div>
        <div class="proof-row">
          <div class="col-stack" style="flex:1;gap:2px"><span style="font-size:12.5px;font-weight:500">Budget-capped answers</span><span class="sub">truncated by --limit or --max-bytes</span></div>
          <span class="mono n" style="font-size:13px">${truncCount}</span>
        </div>
      </div>

      <div class="card">
        <div class="row-base"><span class="eb">outcomes</span><span class="eb n">${totalOut} calls</span></div>
        <div class="seg-bar">
          ${(vm.outcomes || [])
            .filter((o) => o.count > 0)
            .map((o) => `<div style="width:${Math.max(2, Math.round(o.pct))}%;background:${outColors[o.key] || 'var(--accent)'}"></div>`)
            .join('')}
        </div>
        <div class="grid-2" style="column-gap:16px;row-gap:7px;font-size:12.5px">
          ${(vm.outcomes || [])
            .map((o) => {
              const boxStyle =
                o.key === 'stale'
                  ? 'box-shadow:inset 0 0 0 1.5px var(--warn)'
                  : `background:${outColors[o.key] || 'var(--sub)'}`;
              return `<div class="row-center" style="gap:7px"><span class="sq" style="${boxStyle}"></span><span style="flex:1">${esc(o.label)}</span><span class="mono n" style="font-size:12px;color:${o.count === 0 ? 'var(--sub)' : 'var(--text)'}">${o.count}</span></div>`;
            })
            .join('')}
        </div>
      </div>

      ${renderFooter(vm, meta, 'ledger keeps kind, time, size and duration only. never command or result text.')}
    `;
  }

  function renderEngine(vm, meta, state) {
    const eng = vm.engine;
    const repo = meta?.repo || '';
    if (!eng) {
      return `
        <div class="card">
          <span class="eb">engine</span>
          <span class="mono sub" style="font-size:12.5px">&gt; engine telemetry unavailable_</span>
          <span class="sub">Run eg build to populate index, judge, and memory status.</span>
        </div>
      `;
    }

    const idx = eng.index;
    const j = eng.judge;
    const m = eng.memory;
    const stale = idx?.stale_files ?? 0;
    const idxChip = !idx || idx.exists === false
      ? '<span class="chip" style="background:var(--warn-s);color:var(--warn)">index absent</span>'
      : idx.corrupt
        ? '<span class="chip" style="background:var(--warn-s);color:var(--bad)">corrupt</span>'
        : stale > 0
          ? `<span class="chip" style="background:var(--warn-s);color:var(--warn)">${stale} stale files</span>`
          : '<span class="chip" style="background:var(--accent-s);color:var(--accent)">fresh</span>';

    const edges = idx?.edges ?? 0;
    const resolved = idx?.resolved_edges ?? 0;
    const resolvedPct = edges > 0 ? ((100 * resolved) / edges).toFixed(1) : '100.0';
    const files = idx?.files ?? 0;
    const parseErrs = idx?.parse_errors ?? 0;
    const parsedPct = files > 0 ? ((100 * Math.max(0, files - parseErrs)) / files).toFixed(1) : '100.0';

    const langs = Object.entries(j?.by_lang || {});
    const kindMix = Object.entries(m?.kind_mix || {});

    return `
      <span class="grp">Code graph index</span>
      <div class="card">
        <div class="row-between">
          ${idxChip}
          <button type="button" class="act" data-act="rebuild-index" ${!repo || state.buildStatus === 'running' ? 'disabled' : ''}>${state.buildStatus === 'running' ? 'Building...' : 'Rebuild Index'}</button>
        </div>
        <div class="grid-3">
          <div class="stat"><span class="eb">files</span><span class="mono n stat-val">${(idx?.files ?? 0).toLocaleString()}</span></div>
          <div class="stat"><span class="eb">symbols</span><span class="mono n stat-val">${(idx?.symbols ?? 0).toLocaleString()}</span></div>
          <div class="stat"><span class="eb">edges</span><span class="mono n stat-val">${edges.toLocaleString()}</span></div>
        </div>
        <div class="col-stack" style="gap:6px">
          <div class="kv"><span style="flex:1">Internal calls resolved</span><span class="mono n" style="font-size:12px">${resolvedPct}%</span></div>
          <div class="track"><div class="track-fill" style="width:${resolvedPct}%"></div></div>
        </div>
        <div class="col-stack" style="gap:6px">
          <div class="kv"><span style="flex:1">Parsed without errors</span><span class="mono n" style="font-size:12px">${parsedPct}%</span><span class="sub">${parseErrs} errors</span></div>
          <div class="track"><div class="track-fill" style="width:${parsedPct}%"></div></div>
        </div>
        ${state.buildMsg ? `<span class="sub" style="color:var(--warn)">${esc(state.buildMsg)}</span>` : ''}
      </div>

      <span class="grp">Semantic judge</span>
      ${
        !j || !j.available
          ? `<div class="card">
              <div class="row-center"><span class="eb">semantic judge</span><span class="chip">not installed</span></div>
              <span class="sub">Optional. Duplicate-code checks run without it. Install eg-judge to enable embeddings.</span>
            </div>`
          : `<div class="card">
              <div class="row-center">
                <span class="chip" style="background:var(--accent-s);color:var(--accent)">${j.registry_ok ? 'ready' : 'no registry'}</span>
                <span class="sub">${j.embed_status?.state === 'running' ? `embedding in progress · ${j.embed_status.lang || ''}` : `${(j.embedded ?? 0).toLocaleString()} / ${(j.eligible ?? 0).toLocaleString()} embedded`}</span>
              </div>
              ${
                langs.length > 0
                  ? `<div class="col-stack" style="gap:10px">
                      <span class="eb">embedding coverage by language</span>
                      ${langs
                        .map(([lang, info]) => {
                          const el = info.eligible || 0;
                          const em = info.embedded || 0;
                          const p = el > 0 ? Math.round((100 * em) / el) : 0;
                          return `
                            <div class="col-stack" style="gap:5px">
                              <div class="kv"><span class="mono" style="font-size:12px;font-weight:500;width:44px">${esc(lang)}</span><span class="mono n" style="font-size:12px">${em.toLocaleString()} / ${el.toLocaleString()}</span><span class="mono n" style="margin-left:auto;font-size:12px">${p}%</span></div>
                              <div class="track"><div style="height:100%;width:${p}%;background:${p >= 90 ? 'var(--accent)' : 'var(--a2)'}"></div></div>
                            </div>
                          `;
                        })
                        .join('')}
                    </div>`
                  : ''
              }
              <div class="grid-2">
                <div class="stat"><span class="eb">cache size</span><span class="mono n stat-val">${Math.round((j.cache_bytes ?? 0) / 1024)} KiB</span></div>
                <div class="stat"><span class="eb">stale</span><span class="mono n stat-val">${j.stale ?? 0}</span></div>
              </div>
            </div>`
      }

      <span class="grp">Project memory</span>
      <div class="card">
        <div class="row-between">
          <span class="eb">memory store</span>
        </div>
        <div class="grid-2">
          <div class="stat"><span class="eb">active notes</span><span class="mono n stat-val">${m?.notes ?? 0}</span></div>
          <div class="stat"><span class="eb">db size</span><span class="mono n stat-val">${Math.round((m?.db_bytes ?? 0) / 1024)} KiB</span></div>
        </div>
        ${
          kindMix.length > 0
            ? `<div style="display:flex;flex-wrap:wrap;gap:6px;align-items:center;border-top:1px solid var(--line);padding-top:10px">
                ${kindMix.map(([k, v]) => `<span class="chip">${esc(k.slice(0, 4))} ${v}</span>`).join('')}
              </div>`
            : ''
        }
      </div>

      ${renderFooter(vm, meta, 'engine reads .engram/ and eg-judge only. nothing leaves this machine.')}
    `;
  }

  window.EngramTabs = { renderEvidence, renderEngine };
})();
