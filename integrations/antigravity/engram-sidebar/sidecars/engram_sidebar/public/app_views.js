(() => {
  const esc = (s) =>
    String(s ?? '').replace(/[&<>"']/g, (c) => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;' }[c]));

  function formatTok(n) {
    if (n < 1000) return String(Math.round(n));
    if (n < 100_000) return `${(n / 1000).toFixed(1)}k`;
    return `${Math.round(n / 1000)}k`;
  }

  function formatTightNum(s) {
    const str = String(s ?? '0');
    const dot = str.indexOf('.');
    if (dot < 0) return esc(str);
    return `${esc(str.slice(0, dot))}<span style="margin:0 -0.2em">.</span>${esc(str.slice(dot + 1))}`;
  }

  function formatBytes(b) {
    if (typeof b !== 'number' || b <= 0) return '0 B';
    if (b < 1024) return `${b} B`;
    if (b < 1024 * 1024) return `${(b / 1024).toFixed(1)} KB`;
    return `${(b / (1024 * 1024)).toFixed(1)} MB`;
  }

  function formatAgeLine(generatedAt, calls, scopeLabel) {
    const scopePart = scopeLabel ? ` · ${scopeLabel}` : '';
    if (typeof generatedAt !== 'number') return `${calls} calls${scopePart}`;
    const secs = Math.max(0, Math.floor(Date.now() / 1000) - generatedAt);
    const age = secs < 90 ? `${secs}s ago` : `${Math.round(secs / 60)}m ago`;
    return `updated ${age} · ${calls} calls${scopePart}`;
  }

  function logoSvg(w = 22, h = 24) {
    return `<svg class="logo-mark" width="${w}" height="${h}" viewBox="9 7 46 50" fill="none" role="img" aria-label="engram"><g transform="translate(8 8)" stroke="currentColor" stroke-width="3.4" stroke-linecap="round" stroke-linejoin="round"><path d="M 41.32 14 L 24 4 L 6.68 14 L 6.68 34 L 24 44 L 41.32 34"></path><line x1="41.32" y1="14" x2="24" y2="24"></line></g><g fill="currentColor" transform="translate(8 8)"><circle cx="24" cy="4" r="3.6"></circle><circle cx="41.32" cy="14" r="3.6"></circle><circle cx="41.32" cy="34" r="3.6"></circle><circle cx="24" cy="44" r="3.6"></circle><circle cx="6.68" cy="34" r="3.6"></circle><circle cx="6.68" cy="14" r="3.6"></circle><circle cx="24" cy="24" r="3.8"></circle></g></svg>`;
  }

  function capsuleIconSvg() {
    return `<svg width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" aria-hidden="true"><rect x="3" y="8" width="18" height="8" rx="4"></rect><path d="M9 12h6"></path></svg>`;
  }

  function refreshIconSvg() {
    return `<svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" aria-hidden="true"><path d="M21 12a9 9 0 1 1-3-6.7L21 8"></path><path d="M21 3v5h-5"></path></svg>`;
  }

  function sparklineSvg(series) {
    const vals = Array.isArray(series) && series.length > 1 ? series : [0, 0];
    const max = Math.max(1, ...vals);
    const w = 120;
    const h = 70;
    const pad = 4;
    const pts = vals.map((v, i) => {
      const x = (i / (vals.length - 1)) * w;
      const y = h - pad - (v / max) * (h - pad * 2);
      return [Math.round(x * 10) / 10, Math.round(y * 10) / 10];
    });
    const d = pts.map(([x, y], i) => `${i === 0 ? 'M' : 'L'}${x} ${y}`).join(' ');
    const [lx, ly] = pts[pts.length - 1];
    return `<svg class="sparkline-svg" viewBox="0 0 120 70" width="120" height="70" aria-hidden="true"><path d="${d}" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linejoin="round"></path><circle cx="${lx}" cy="${ly}" r="2.8" fill="currentColor"></circle></svg>`;
  }

  function ringSvg(pct, tone = 'var(--accent)', label = '') {
    const clamped = Math.max(0, Math.min(100, Number(pct) || 0));
    const dash = Math.round((clamped / 100) * 44);
    return `<svg width="18" height="18" viewBox="0 0 20 20" role="img" aria-label="${esc(label)}"><circle cx="10" cy="10" r="7" fill="none" stroke="var(--track)" stroke-width="3"></circle><circle cx="10" cy="10" r="7" fill="none" stroke="${tone}" stroke-width="3" stroke-linecap="round" stroke-dasharray="${dash} 44" transform="rotate(-90 10 10)"></circle></svg>`;
  }

  function renderHeader(vm, state) {
    const pill = vm?.status?.pill || 'Idle · OK';
    const level = vm?.status?.level || 'idle';
    const capActive = state.capsule !== 'hidden';
    return `
      <header class="card header-card">
        ${logoSvg(22, 24)}
        <span class="wordmark" aria-label="engram">ngram</span>
        <span class="status-pill ${esc(level)}"><span class="dot ${esc(level)}" aria-hidden="true"></span>${esc(pill)}</span>
        <button type="button" class="icon-btn ${capActive ? 'active' : ''}" data-act="toggle-capsule" title="Capsule mode" aria-label="Capsule mode">${capsuleIconSvg()}</button>
        <button type="button" class="icon-btn" data-act="refresh" title="Refresh" aria-label="Refresh">${refreshIconSvg()}</button>
      </header>
    `;
  }

  function renderLiveStrip(vm, state) {
    const pending = Array.isArray(vm?.pending) ? vm.pending : [];
    const idxBuilding = Boolean(vm?.engine?.index?.building) || state.buildStatus === 'running';
    const emb = vm?.engine?.judge?.embed_status;
    const embRunning = emb?.state === 'running';
    if (!idxBuilding && !embRunning && pending.length === 0) return '';

    let tag = 'ACTIVE';
    let title = '';
    let right = '';
    let pct = null;
    let meta = '';

    if (idxBuilding) {
      tag = 'BUILD';
      title = 'eg build · indexing';
      right = 'running';
    } else if (embRunning) {
      tag = 'EMBED';
      const done = emb.done ?? 0;
      const total = emb.total ?? 0;
      pct = total > 0 ? Math.round((done / total) * 100) : 0;
      title = `${emb.lang || 'symbols'} ${done.toLocaleString()} / ${total.toLocaleString()}`;
      right = `${pct}%`;
      if (emb.sym_per_sec) {
        const left = total > done && emb.sym_per_sec > 0 ? ` · ${((total - done) / emb.sym_per_sec).toFixed(1)}s left` : '';
        meta = `${Math.round(emb.sym_per_sec)} sym/s${left}`;
      }
    } else {
      const top = pending[pending.length - 1];
      const secs = Math.max(0, (Date.now() - (top.startedMs || Date.now())) / 1000).toFixed(1);
      title = `${top.k}${top.sub ? ' (sub)' : ''}`;
      right = `${secs}s`;
      if (pending.length > 1) meta = `${pending.length} active calls`;
    }

    return `
      <div class="card strip-card">
        <div class="row-center">
          <span class="mono strip-tag">${tag}</span>
          <span class="mono trunc" style="font-size:12px;font-weight:500">${esc(title)}</span>
          <span class="mono n" style="font-size:12px;color:var(--accent)">${esc(right)}</span>
        </div>
        ${pct !== null ? `<div class="strip-track"><div class="track-fill" style="width:${Math.max(2, Math.min(100, pct))}%"></div></div>` : ''}
        ${meta ? `<span class="mono n sub" style="font-size:11px">${esc(meta)}</span>` : ''}
      </div>
    `;
  }

  function renderCapsule(vm, state) {
    if (state.capsule === 'hidden' || !vm) return '';
    const adVal = vm.capsule?.find((s) => s.label === 'engram')?.value || `${Math.round(vm.adoption?.pct ?? 0)}%`;
    const savedVal = vm.capsule?.find((s) => s.label === 'saved')?.value || vm.saved?.value || '0';
    const lastVal = vm.capsule?.find((s) => s.label === 'last')?.value || '-';
    const idxVal = vm.capsule?.find((s) => s.label === 'idx')?.value || 'ok';

    if (state.capsule === 'rings') {
      const adPct = vm.adoption?.pct ?? 0;
      const hitTile = vm.tiles?.find((t) => t.label === 'Hit rate');
      const hitPct = parseFloat(hitTile?.value || '0') || 0;
      return `
        <div class="card capsule-bar rings" data-act="cycle-capsule" title="Click to switch capsule view">
          <span class="ring-slot n">${ringSvg(adPct, 'var(--accent)', `Adoption ${Math.round(adPct)}%`)}<span class="mono" style="color:var(--accent)">${Math.round(adPct)}%</span></span>
          <span class="ring-slot n capsule-hide-compact">${ringSvg(hitPct, 'var(--a2)', `First-try hit ${Math.round(hitPct)}%`)}<span class="mono">${esc(hitTile?.value || '-')}</span></span>
          <span class="mono n">${esc(savedVal)}</span>
          <span class="n capsule-hide-compact"><span class="sub">last</span> <span class="mono">${esc(lastVal)}</span></span>
        </div>
      `;
    }

    const idxColor = idxVal === 'ok' ? 'var(--sub)' : 'var(--warn)';
    return `
      <div class="card capsule-bar" data-act="cycle-capsule" title="Click to switch capsule view">
        <span class="mono n" style="color:var(--accent);font-weight:500">${esc(adVal)}</span>
        <span class="capsule-sep"></span>
        <span class="mono n">${esc(savedVal)}</span>
        <span class="capsule-sep capsule-hide-compact"></span>
        <span class="n capsule-hide-compact"><span class="sub">last</span> <span class="mono">${esc(lastVal)}</span></span>
        <span class="capsule-sep"></span>
        <span class="mono" style="color:${idxColor}">${esc(idxVal === 'ok' ? 'idx ok' : idxVal)}</span>
      </div>
    `;
  }

  function renderTabs(vm, state) {
    const toolsCount = vm?.tools?.length ?? 0;
    const defs = [
      ['overview', 'Overview', ''],
      ['evidence', 'Evidence', ''],
      ['engine', 'Engine', ''],
      ['tools', 'Tools', toolsCount > 0 ? `<span class="mono n tab-count">${toolsCount}</span>` : ''],
    ];
    return `
      <nav class="tabs" role="tablist" aria-label="Engram views">
        ${defs
          .map(
            ([id, label, countHtml]) =>
              `<button type="button" role="tab" aria-selected="${state.tab === id}" class="tab ${state.tab === id ? 'active' : ''}" data-tab="${id}">${label}${countHtml}</button>`,
          )
          .join('')}
      </nav>
    `;
  }

  function renderMetaAndWindow(vm, meta, state) {
    const wins = ['session', '1h', '24h', '7d', '30d'];
    const line = meta?.generatedAt
      ? formatAgeLine(meta.generatedAt, meta.totalCalls ?? 0, meta.scopeLabel)
      : vm?.updated || '0 calls';
    const subCount = vm?.subagentCount ?? 0;
    const subBtn =
      subCount > 0
        ? `<button type="button" class="mono sub-pill ${state.subagents === 'parent' ? 'off' : ''}" data-act="toggle-subagents">${state.subagents === 'parent' ? 'parent only' : `+${subCount} sub`}</button>`
        : '';
    return `
      <div class="meta-row">
        <span class="eb n" data-age>${esc(line)}</span>
        ${subBtn}
      </div>
      <div class="win-bar">
        ${wins
          .map((id) => `<button type="button" class="win-btn ${state.win === id ? 'active' : ''}" data-win="${id}">${id}</button>`)
          .join('')}
      </div>
    `;
  }

  function renderFooter(vm, meta, customText) {
    if (customText) return `<div class="eb footer-line">${esc(customText)}</div>`;
    const idx = vm.index;
    if (idx) {
      const ver = meta?.version ? `engram ${meta.version}` : 'engram';
      const idxText =
        idx.staleFiles === 0
          ? 'index fresh'
          : idx.staleFiles !== null
            ? `${idx.staleFiles} stale files`
            : 'index ok';
      return `<div class="eb n footer-line">${esc(`${ver} · ${idxText} · ${idx.symbols.toLocaleString()} symbols`)}</div>`;
    }
    return `<div class="eb n footer-line">${esc(vm.footer)}</div>`;
  }

  function renderOverview(vm, meta, state) {
    const netVal = typeof vm.netSavedTokens === 'number' ? formatTok(vm.netSavedTokens) : vm.saved.value;
    const saved = vm.saved;
    const ad = vm.adoption;
    const hitTile = vm.tiles.find((t) => t.label === 'Hit rate') || { value: '-', caption: '' };
    const p95Tile = vm.tiles.find((t) => t.label === 'p95') || { value: '-', unit: '', caption: '' };
    const errTile = vm.tiles.find((t) => t.label === 'Errors');
    const relTile = vm.tiles.find((t) => t.label === 'Reliability');
    const autoCalls = (vm.live?.rows || []).filter((r) => r.tool === 'autobuild' || r.detail?.includes('autobuild'));

    const deltaHtml = saved.delta
      ? `<span class="n" style="font-size:12px;font-weight:600;color:${saved.delta.level === 'warn' ? 'var(--warn)' : 'var(--accent)'}">${saved.delta.level === 'ok' ? '↑ ' : saved.delta.level === 'warn' ? '↓ ' : ''}${esc(saved.delta.text)} vs prev ${esc(state.win)}</span>`
      : '';

    const pillarColors = { accent: 'var(--accent)', accent60: 'var(--a2)', accent30: 'var(--a3)' };
    const totalSaved = vm.pillars.reduce((n, p) => n + p.savedTokens, 0);
    const totalCalls = vm.pillars.reduce((n, p) => n + p.calls, 0);

    const wfSteps = [];
    if (vm.workflow) {
      const mem = vm.workflow.find((s) => s.label.toLowerCase().includes('memory'));
      const rest = vm.workflow.filter((s) => s !== mem);
      if (vm.impactStep) rest.splice(1, 0, vm.impactStep);
      wfSteps.push({ mem, rest });
    }

    const feedRows = vm.live?.rows || [];
    const lastAge = feedRows.find((r) => r.source === 'engram')?.age || '-';

    return `
      <div class="card" style="flex-direction:row;align-items:stretch;gap:12px">
        <div style="flex:1;min-width:0;display:flex;flex-direction:column;gap:5px">
          <span class="eb">net saved</span>
          <div class="n" style="display:flex;align-items:baseline;gap:5px">
            <span class="mono hero hero-lg">${formatTightNum(netVal)}</span>
            <span class="sub">tok</span>
          </div>
          <span class="sub n">${esc(saved.caption)}${typeof vm.netSavedTokens === 'number' ? ' · net of answer size' : ''}</span>
          ${deltaHtml}
        </div>
        ${sparklineSvg(vm.activity?.saved)}
      </div>

      <div class="grid-3">
        <div class="card" style="padding:12px;gap:5px">
          <span class="eb">adoption</span>
          <span class="mono n tile-num">${esc(ad.value)}</span>
          <div class="track"><div class="track-fill" style="width:${Math.max(0, Math.min(100, ad.pct))}%"></div><div class="tick"></div></div>
          <span class="sub n" style="font-size:11px;line-height:1.35">${esc(ad.caption)} · target 75%</span>
        </div>
        <div class="card" style="padding:12px;gap:5px">
          <span class="eb">first-try hit</span>
          <span class="mono n tile-num">${esc(hitTile.value)}</span>
          <div class="track"><div class="track-fill" style="width:${Math.max(0, Math.min(100, parseFloat(hitTile.value) || 0))}%"></div></div>
          <span class="sub n" style="font-size:11px;line-height:1.35">${esc(hitTile.caption)}</span>
        </div>
        <div class="card" style="padding:12px;gap:5px">
          <span class="eb">query p95</span>
          <span class="mono n tile-num">${esc(p95Tile.value)}<span class="sub" style="margin-left:2px;font-family:Inter,sans-serif;letter-spacing:0">${esc(p95Tile.unit)}</span></span>
          <span class="sub n" style="font-size:11px;line-height:1.35">${esc(p95Tile.caption)}</span>
          ${autoCalls.length > 0 ? `<span class="sub n" style="font-size:11px;line-height:1.35">auto-build ${autoCalls.length}×</span>` : ''}
        </div>
      </div>

      ${
        errTile && Number(errTile.value) > 0
          ? `<div class="card" style="flex-direction:row;align-items:center;gap:10px;padding:10px 14px">
              <span class="eb" style="color:var(--bad)">errors</span>
              <span class="mono n" style="font-size:16px;font-weight:300;color:var(--bad)">${esc(errTile.value)}</span>
              <span class="sub n">${esc(relTile?.value || '')} reliable · ${esc(errTile.caption || 'below 98% target')}</span>
            </div>`
          : ''
      }

      ${
        vm.pillars.length > 0
          ? `<div class="card">
              <div class="row-base"><span class="eb">pillars</span><span class="eb n">${totalCalls} calls · ${formatTok(totalSaved)} saved</span></div>
              <div class="seg-bar">
                ${vm.pillars
                  .filter((p) => p.sharePct > 0)
                  .map((p) => `<div style="width:${Math.max(2, Math.round(p.sharePct))}%;background:${pillarColors[p.hue] || 'var(--accent)'}"></div>`)
                  .join('')}
              </div>
              <div class="col-stack" style="gap:7px;font-size:12.5px">
                ${vm.pillars
                  .map(
                    (p) => `
                  <div class="row-center">
                    <span class="sq" style="background:${pillarColors[p.hue] || 'var(--accent)'}"></span>
                    <span style="flex:1">${esc(p.label)}</span>
                    <span class="mono n" style="font-size:12px"><span class="sub">${p.calls} calls</span> &nbsp;${esc(p.saved)}</span>
                  </div>
                `,
                  )
                  .join('')}
              </div>
            </div>`
          : ''
      }

      ${
        wfSteps.length > 0
          ? `<div class="card">
              <div class="row-base"><span class="eb">loop</span><span class="eb n">around edit rounds</span></div>
              ${
                wfSteps[0].mem
                  ? `<div style="display:flex;align-items:baseline;gap:6px"><span style="font-size:12.5px;font-weight:500">Memory first</span><span class="sub">mem_query before any edit</span><span class="mono" style="margin-left:auto;font-size:12px">${esc(wfSteps[0].mem.value)}</span></div>`
                  : ''
              }
              ${wfSteps[0].rest
                .map((s) => {
                  const pct = Math.max(0, Math.min(100, s.pct ?? 0));
                  const fill = pct >= 75 ? 'var(--accent)' : 'var(--warn)';
                  return `
                    <div class="col-stack" style="gap:6px">
                      <div style="display:flex;align-items:baseline;gap:6px">
                        <span style="font-size:12.5px;font-weight:500">${esc(s.label)}</span>
                        <span class="sub n">${esc(s.value)}</span>
                        <span class="mono n" style="margin-left:auto;font-size:12px;color:${pct >= 75 ? 'var(--text)' : 'var(--warn)'}">${pct}%</span>
                      </div>
                      <div class="track"><div style="height:100%;width:${pct}%;background:${fill}"></div><div class="tick"></div></div>
                    </div>
                  `;
                })
                .join('')}
            </div>`
          : ''
      }

      <div class="card" style="gap:6px">
        <div class="row-between"><span class="eb">live</span><span class="eb n">last engram call ${esc(lastAge)} ago</span></div>
        ${
          feedRows.length === 0
            ? '<span class="sub">No recent calls in this window.</span>'
            : feedRows
                .slice(0, 8)
                .map((r) => {
                  const dotCls = r.source === 'engram' ? 'tool' : r.tool === 'autobuild' || r.tool === 'mem_inject' ? 'auto' : 'host';
                  const nameStyle = dotCls === 'host' ? 'color:var(--sub)' : 'font-weight:500;color:var(--text)';
                  return `
                    <div class="feed-row">
                      <span class="mono n sub" style="flex:none;width:24px;font-size:11px">${esc(r.age)}</span>
                      <span class="feed-dot ${dotCls}"></span>
                      <span class="mono" style="flex:none;font-size:12px;${nameStyle}">${esc(r.tool)}</span>
                      <span class="mono trunc sub" style="font-size:11.5px">${esc(r.detail)}</span>
                      ${r.sub ? '<span class="mono badge-sub">sub</span>' : ''}
                      ${r.dup ? '<span class="mono badge-dup">dup</span>' : ''}
                    </div>
                  `;
                })
                .join('')
        }
        <div class="eb" style="display:flex;gap:14px;padding-top:4px;border-top:1px solid var(--line)">
          <span style="display:inline-flex;align-items:center;gap:5px"><span class="feed-dot tool"></span>engram call</span>
          <span style="display:inline-flex;align-items:center;gap:5px"><span class="feed-dot auto"></span>injected / auto</span>
          <span>host</span>
        </div>
      </div>

      ${renderFooter(vm, meta)}
    `;
  }

  function renderTools(vm, meta, state) {
    const act = vm.activity || { bars: [], saved: [], peak: 0, peakAt: '', rate: '', from: '', to: '' };
    const isCalls = state.activityMode === 'calls';
    const rawSeries = isCalls ? act.bars.map((b) => b.calls) : act.saved || [];
    const maxVal = Math.max(1, ...rawSeries);
    const totalLabel = isCalls ? `${act.bars.reduce((s, b) => s + b.calls, 0)} calls` : `${formatTok(rawSeries.reduce((s, v) => s + v, 0))} saved`;
    const peakLabel = isCalls ? String(act.peak ?? 0) : formatTok(Math.max(0, ...rawSeries));

    const tools = vm.tools || [];
    const maxShare = Math.max(1, ...tools.map((t) => t.sharePct || 0));

    return `
      <div class="card">
        <div class="row-between">
          <span class="eb">activity</span>
          <div class="hist-toggle">
            <button type="button" class="hist-mode ${isCalls ? 'active' : ''}" data-act="hist-mode" data-mode="calls">Calls</button>
            <button type="button" class="hist-mode ${!isCalls ? 'active' : ''}" data-act="hist-mode" data-mode="saved">Saved</button>
          </div>
        </div>
        <div class="eb n row-between"><span>${esc(act.rate || '0/min')} · ${esc(totalLabel)}</span><span>peak ${esc(peakLabel)} at ${esc(act.peakAt || '-')}</span></div>
        <div class="hist">
          ${rawSeries
            .map((v, i) => {
              const open = i === rawSeries.length - 1;
              const h = Math.max(3, Math.round((v / maxVal) * 100));
              const bg = v === maxVal && v > 0 ? 'var(--accent)' : 'var(--a3)';
              return `<div class="hist-bar ${open ? 'open' : ''}" style="height:${h}%;${open ? '' : `background:${bg}`}"></div>`;
            })
            .join('')}
        </div>
        <div class="eb n row-between">
          <span>${esc(act.from || '')}</span>
          <span style="display:inline-flex;align-items:center;gap:5px"><span class="sq" style="box-shadow:inset 0 0 0 1px var(--accent)"></span>open bucket</span>
          <span>${esc(act.to || 'now')}</span>
        </div>
      </div>

      <div class="card" style="gap:2px;padding:14px 8px 8px">
        <div class="row-base" style="padding:0 6px 6px"><span class="eb">tools</span><span class="eb">by saved tokens</span></div>
        ${tools
          .map((t, i) => {
            const open = state.selectedTool === t.name;
            const barW = Math.max(2, Math.round(((t.sharePct || 0) * 100) / maxShare));
            return `
              <button type="button" class="tool-btn ${open ? 'open' : ''}" data-tool="${esc(t.name)}">
                <div style="display:flex;align-items:baseline;gap:8px">
                  <span class="eb n" style="width:12px">${i + 1}</span>
                  <span class="mono" style="font-size:12.5px;font-weight:500;color:var(--text)">${esc(t.name)}</span>
                  <span class="mono n" style="margin-left:auto;font-size:12px;color:var(--accent)">${esc(t.saved)}</span>
                  <span class="mono n sub" style="font-size:11px;min-width:28px;text-align:right">${Math.round(t.sharePct)}%</span>
                </div>
                <div class="track"><div class="track-fill" style="width:${barW}%"></div></div>
                <div class="mono n sub" style="display:flex;gap:12px;font-size:11px">
                  <span>calls ${t.calls}</span>
                  ${(t.chips || []).map((c) => `<span style="color:${c.level === 'bad' ? 'var(--bad)' : c.level === 'warn' ? 'var(--warn)' : 'var(--sub)'}">${esc(c.label)} ${esc(c.value)}</span>`).join('')}
                </div>
                ${
                  open
                    ? `<div class="tool-detail n">${(t.detail || [])
                        .map((d) => `<div class="row-between"><span class="sub">${esc(d.label)}</span><span class="mono">${esc(d.value)}</span></div>`)
                        .join('')}</div>`
                    : ''
                }
              </button>
            `;
          })
          .join('')}
      </div>

      ${renderFooter(vm, meta, 'click a tool for latency, second-look and budget detail.')}
    `;
  }

  window.EngramViews = {
    esc,
    formatTok,
    formatBytes,
    formatAgeLine,
    renderHeader,
    renderLiveStrip,
    renderCapsule,
    renderTabs,
    renderMetaAndWindow,
    renderFooter,
    renderOverview,
    renderTools,
  };
})();
