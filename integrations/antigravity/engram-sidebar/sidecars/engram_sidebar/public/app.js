(() => {
  const POLL_ACTIVE_MS = 2000;
  const POLL_HIDDEN_MS = 60000;

  const state = {
    tab: 'overview',
    win: 'session',
    selectedTool: '',
    capsule: 'hidden', // 'hidden' | 'values' | 'rings'
    etag: '',
    payload: null,
    pollTimer: null,
    inFlight: false,
  };

  const root = document.getElementById('app');

  function syncScheme() {
    const probe = document.createElement('span');
    probe.style.cssText = 'position:absolute;visibility:hidden;color:var(--background, #F6F5F2)';
    document.documentElement.appendChild(probe);
    const c = getComputedStyle(probe).color;
    probe.remove();
    const nums = (c.match(/[\d.]+/g) || []).map(Number);
    let theme = window.matchMedia?.('(prefers-color-scheme: dark)').matches ? 'dark' : 'light';
    if (nums.length >= 3) {
      const scale = c.startsWith('color(') ? 1 : 255;
      const [r, g, b] = nums.slice(0, 3).map((v) => v / scale);
      const lum = 0.2126 * r + 0.7152 * g + 0.0722 * b;
      theme = lum < 0.5 ? 'dark' : 'light';
    }
    if (document.documentElement.dataset.theme !== theme) {
      document.documentElement.dataset.theme = theme;
    }
  }
  syncScheme();
  new MutationObserver(syncScheme).observe(document.documentElement, {
    attributes: true,
    attributeFilter: ['style'],
  });

  const esc = (s) =>
    String(s ?? '').replace(/[&<>"']/g, (c) => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;' }[c]));

  function formatTok(n) {
    if (n < 1000) return String(Math.round(n));
    if (n < 100_000) return `${(n / 1000).toFixed(1)}k`;
    return `${Math.round(n / 1000)}k`;
  }

  function formatAgeLine(generatedAt, calls, scopeLabel) {
    const scopePart = scopeLabel ? ` · ${scopeLabel}` : '';
    if (typeof generatedAt !== 'number') return `${calls} calls${scopePart}`;
    const secs = Math.max(0, Math.floor(Date.now() / 1000) - generatedAt);
    const age = secs < 90 ? `${secs}s ago` : `${Math.round(secs / 60)}m ago`;
    return `updated ${age} · ${calls} calls${scopePart}`;
  }

  function updateAgeOnly(generatedAt) {
    const el = root.querySelector('[data-age]');
    if (!el || !state.payload?.vm) return;
    const calls = state.payload.meta?.totalCalls ?? state.payload.vm.tools.reduce((n, t) => n + t.calls, 0);
    el.textContent = formatAgeLine(generatedAt, calls, state.payload.meta?.scopeLabel);
  }

  function sidecarFetch(path, init = {}) {
    const f = window.sidecar?.fetch ? window.sidecar.fetch.bind(window.sidecar) : fetch;
    return f(path, init);
  }

  function currentConv() {
    const p = new URLSearchParams(window.__ANTIGRAVITY_SIDECAR_SEARCH__ || location.search);
    return window.sidecar?.conversationId || p.get('conversationId') || '';
  }

  function isPaneVisible() {
    if (document.visibilityState === 'hidden') return false;
    const rect = document.documentElement.getBoundingClientRect();
    return rect.width > 0 && rect.height > 0;
  }

  function logoSvg(w = 22, h = 24) {
    return `<svg class="logo-mark" width="${w}" height="${h}" viewBox="9 7 46 50" fill="none" role="img" aria-label="engram"><g transform="translate(8 8)" stroke="currentColor" stroke-width="3.4" stroke-linecap="round" stroke-linejoin="round"><path d="M 41.32 14 L 24 4 L 6.68 14 L 6.68 34 L 24 44 L 41.32 34"></path><line x1="41.32" y1="14" x2="24" y2="24"></line></g><g fill="currentColor" transform="translate(8 8)"><circle cx="24" cy="4" r="3.6"></circle><circle cx="41.32" cy="14" r="3.6"></circle><circle cx="41.32" cy="34" r="3.6"></circle><circle cx="24" cy="44" r="3.6"></circle><circle cx="6.68" cy="34" r="3.6"></circle><circle cx="6.68" cy="14" r="3.6"></circle><circle cx="24" cy="24" r="3.8"></circle></g></svg>`;
  }

  function refreshIconSvg() {
    return `<svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" aria-hidden="true"><path d="M21 12a9 9 0 1 1-3-6.7L21 8"></path><path d="M21 3v5h-5"></path></svg>`;
  }

  function capsuleIconSvg() {
    return `<svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" aria-hidden="true"><rect x="3" y="7" width="18" height="10" rx="5"></rect><circle cx="9" cy="12" r="1.5" fill="currentColor"></circle></svg>`;
  }

  function closeIconSvg() {
    return `<svg width="12" height="12" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" aria-hidden="true"><path d="M6 6l12 12M18 6 6 18"></path></svg>`;
  }

  function sparklineSvg(series) {
    const vals = Array.isArray(series) && series.length > 1 ? series : [0, 0];
    const max = Math.max(1, ...vals);
    const w = 160;
    const h = 56;
    const pad = 4;
    const pts = vals.map((v, i) => {
      const x = (i / (vals.length - 1)) * w;
      const y = h - pad - (v / max) * (h - pad * 2);
      return [Math.round(x * 10) / 10, Math.round(y * 10) / 10];
    });
    const d = pts.map(([x, y], i) => `${i === 0 ? 'M' : 'L'}${x} ${y}`).join(' ');
    const [lx, ly] = pts[pts.length - 1];
    return `<svg class="sparkline-svg" viewBox="0 0 160 56" aria-hidden="true"><path d="${d}" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linejoin="round"></path><circle cx="${lx}" cy="${ly}" r="2.8" fill="currentColor"></circle></svg>`;
  }

  function ringSvg(pct, tone = 'var(--accent)', label = '') {
    const clamped = Math.max(0, Math.min(100, Number(pct) || 0));
    const dash = Math.round((clamped / 100) * 44);
    return `<svg width="18" height="18" viewBox="0 0 20 20" role="img" aria-label="${esc(label)}"><circle cx="10" cy="10" r="7" fill="none" stroke="var(--track)" stroke-width="3"></circle><circle cx="10" cy="10" r="7" fill="none" stroke="${tone}" stroke-width="3" stroke-linecap="round" stroke-dasharray="${dash} 44" transform="rotate(-90 10 10)"></circle></svg>`;
  }

  function renderHeader(vm) {
    const pill = vm?.status?.pill || 'Idle';
    const level = vm?.status?.level || 'idle';
    const dotClass = level === 'bad' ? 'bad' : level === 'warn' ? 'warn' : level === 'idle' ? 'idle' : '';
    const capActive = state.capsule !== 'hidden';
    return `
      <header class="card header-card">
        ${logoSvg(22, 24)}
        <span class="wordmark">engram</span>
        <span class="status-pill"><span class="dot ${dotClass}" aria-hidden="true"></span>${esc(pill)}</span>
        <button type="button" class="icon-btn ${capActive ? 'active' : ''}" data-act="toggle-capsule" title="Toggle compact capsule strip" aria-label="Toggle compact capsule strip">${capsuleIconSvg()}</button>
        <button type="button" class="icon-btn" data-act="refresh" title="Refresh" aria-label="Refresh">${refreshIconSvg()}</button>
      </header>
    `;
  }

  function renderCapsule(vm) {
    if (state.capsule === 'hidden' || !vm) return '';
    const needsAttn = (vm.status?.count ?? 0) > 0;
    if (needsAttn) {
      const ad = vm.capsule?.find((s) => s.label === 'engram')?.value || '-';
      const last = vm.capsule?.find((s) => s.label === 'last')?.value || '-';
      const idx = vm.capsule?.find((s) => s.label === 'idx')?.value || 'ok';
      return `
        <div class="capsule-bar warn">
          ${logoSvg(16, 18)}
          <span class="n mono" style="color:var(--warn)">${esc(ad)}</span>
          <span class="capsule-sep capsule-hide-compact"></span>
          <span class="n capsule-hide-compact"><span class="sub">last</span> <span class="mono">${esc(last)}</span></span>
          <span class="capsule-sep"></span>
          <span class="n mono" style="color:var(--warn)">${esc(idx)}</span>
          <button type="button" class="capsule-action warn" data-act="jump-attention">check ${vm.status.count}</button>
          <button type="button" class="icon-btn" data-act="hide-capsule" aria-label="Hide capsule" title="Hide capsule">${closeIconSvg()}</button>
        </div>
      `;
    }
    if (state.capsule === 'rings') {
      const adPct = vm.adoption?.pct ?? 0;
      const hitTile = vm.tiles?.find((t) => t.label === 'Hit rate');
      const hitPct = parseFloat(hitTile?.value || '0') || 0;
      return `
        <div class="capsule-bar">
          ${logoSvg(16, 18)}
          <span class="ring-slot n" style="margin-left:auto" data-act="cycle-capsule">${ringSvg(adPct, 'var(--accent)', `Adoption ${Math.round(adPct)}%`)}<span class="mono" style="color:var(--accent)">${Math.round(adPct)}%</span></span>
          <span class="capsule-sep capsule-hide-compact"></span>
          <span class="ring-slot n capsule-hide-compact" data-act="cycle-capsule">${ringSvg(hitPct, 'var(--a2)', `Hit rate ${Math.round(hitPct)}%`)}<span class="mono">${esc(hitTile?.value || '-')}</span></span>
          <span class="capsule-sep"></span>
          <span class="n mono">${esc(vm.saved?.value || '0')}</span>
          <button type="button" class="capsule-action" data-act="hide-capsule" aria-label="Hide capsule">Hide</button>
        </div>
      `;
    }
    const slots = vm.capsule || [];
    const inner = slots
      .map((s) => {
        const hideCls = s.label === 'last' ? 'capsule-hide-compact' : '';
        if (s.label === 'engram') return `<span class="n mono" style="color:var(--accent)">${esc(s.value)}</span>`;
        if (s.label === 'idx') return `<span class="mono sub">idx ${esc(s.value)}</span>`;
        return `<span class="n ${hideCls}"><span class="sub">${esc(s.label)}</span> <span class="mono">${esc(s.value)}</span></span>`;
      })
      .join('<span class="capsule-sep capsule-hide-compact"></span>');
    return `
      <div class="capsule-bar" data-act="cycle-capsule">
        ${logoSvg(16, 18)}
        ${inner}
        <button type="button" class="capsule-action" data-act="hide-capsule">Hide</button>
      </div>
    `;
  }

  function renderTabs(vm) {
    const toolsCount = vm?.tools?.length ?? 0;
    const tabs = [
      ['overview', 'Overview', ''],
      ['evidence', 'Evidence', ''],
      ['tools', 'Tools', toolsCount > 0 ? `<span class="tab-badge n">${toolsCount}</span>` : ''],
    ];
    return `
      <nav class="tabs" role="tablist" aria-label="Engram views">
        ${tabs
          .map(
            ([id, label, badge]) =>
              `<button type="button" role="tab" aria-selected="${state.tab === id}" class="tab ${state.tab === id ? 'active' : ''}" data-tab="${id}">${label}${badge}</button>`,
          )
          .join('')}
      </nav>
    `;
  }

  function renderWindowRow(vm, meta) {
    const wins = [
      ['session', 'session'],
      ['1h', '1h'],
      ['24h', '24h'],
      ['7d', '7d'],
    ];
    const line = meta?.generatedAt
      ? formatAgeLine(meta.generatedAt, meta.totalCalls ?? 0, meta.scopeLabel)
      : vm?.updated || '0 calls';
    return `
      <div class="win-row">
        <span class="eb n" data-age>${esc(line)}</span>
        <div class="win-group">
          ${wins
            .map(
              ([id, label]) =>
                `<button type="button" class="win-btn ${state.win === id ? 'active' : ''}" data-win="${id}">${label}</button>`,
            )
            .join('')}
        </div>
      </div>
    `;
  }

  function renderAttention(vm) {
    const items = vm.attention || [];
    if (items.length === 0) return '';
    const hasBad = items.some((a) => a.level === 'bad');
    return `
      <div class="card attn-card ${hasBad ? 'bad' : ''}">
        <div class="row-between">
          <span class="eb" style="color:var(--warn)">attention</span>
          <span class="n mono" style="font-size:11.5px;color:var(--warn)">${items.length}</span>
        </div>
        ${items
          .map(
            (a, i) => `
          ${i > 0 ? '<div class="attn-div"></div>' : ''}
          <div class="attn-item">
            <span style="font-size:12.5px;font-weight:500">${esc(a.signal)}</span>
            <span class="sub">${esc(a.action)}</span>
          </div>
        `,
          )
          .join('')}
      </div>
    `;
  }

  function renderFooter(vm, meta) {
    const idx = vm.index;
    if (idx) {
      const ver = meta?.version ? `engram ${meta.version}` : 'engram';
      const idxText =
        idx.staleFiles === 0
          ? 'index fresh'
          : idx.staleFiles !== null
            ? `index ${idx.staleFiles} stale`
            : 'index ok';
      return `<div class="eb n footer-line">${esc(`${ver} · ${idxText} · ${idx.symbols.toLocaleString()} symbols`)}</div>`;
    }
    return `<div class="eb n footer-line">${esc(vm.footer)}</div>`;
  }

  function renderOverview(vm, meta) {
    const saved = vm.saved;
    const ad = vm.adoption;
    const hitTile = vm.tiles.find((t) => t.label === 'Hit rate') || { value: '-', caption: '' };
    const p95Tile = vm.tiles.find((t) => t.label === 'p95') || { value: '-', unit: '', caption: '' };
    const extraTiles = vm.tiles.filter(
      (t) => t.label !== 'Hit rate' && t.label !== 'p95' && (t.label !== 'Errors' || t.value !== '0'),
    );

    const deltaHtml = saved.delta
      ? `<span class="n delta ${saved.delta.level}">${saved.delta.level === 'ok' ? '↑ ' : saved.delta.level === 'warn' ? '↓ ' : ''}${esc(saved.delta.text)} vs prev ${esc(state.win)}</span>`
      : '';

    const pillarColors = { accent: 'var(--accent)', accent60: 'var(--a2)', accent30: 'var(--a3)' };
    const totalSaved = vm.pillars.reduce((n, p) => n + p.savedTokens, 0);
    const totalCalls = vm.pillars.reduce((n, p) => n + p.calls, 0);
    const pillarSegs = vm.pillars
      .filter((p) => p.sharePct > 0)
      .map(
        (p) =>
          `<div class="stack-seg" style="width:${Math.max(2, Math.round(p.sharePct))}%;background:${pillarColors[p.hue] || 'var(--accent)'}"></div>`,
      )
      .join('');


    const bentoCard = `
      <div class="bento">
        <div class="card bento-hero">
          <span class="eb">saved</span>
          <div class="n" style="display:flex;align-items:baseline;gap:5px">
            <span class="hero-num">${esc(saved.value)}</span>
            <span class="sub">${esc(saved.unit)}</span>
          </div>
          ${saved.caption ? `<span class="sub n">${esc(saved.caption)} estimated</span>` : ''}
          ${deltaHtml}
          ${sparklineSvg(vm.activity?.saved)}
        </div>
        <div class="card" style="gap:6px">
          <div class="row-between"><span class="eb">adoption</span><span class="eb n">target 75</span></div>
          <span class="n bento-num">${esc(ad.value)}</span>
          <div class="track">
            <div class="track-fill" style="width:${Math.min(100, Math.round(ad.pct))}%"></div>
            <div class="track-tick"></div>
          </div>
          <span class="sub n">${esc(ad.caption)}</span>
        </div>
        <div class="bento-subgrid">
          <div class="card mini-card">
            <span class="eb">hit rate</span>
            <span class="n mini-num">${esc(hitTile.value)}</span>
            <span class="sub n" style="font-size:11px">${esc(hitTile.caption)}</span>
          </div>
          <div class="card mini-card">
            <span class="eb">p95</span>
            <span class="n mini-num">${esc(p95Tile.value)}${p95Tile.unit ? `<span class="sub" style="margin-left:1px">${esc(p95Tile.unit)}</span>` : ''}</span>
            <span class="sub n" style="font-size:11px">${esc(p95Tile.caption)}</span>
          </div>
        </div>
      </div>
      ${
        extraTiles.length > 0
          ? `<div class="bento-subgrid">${extraTiles
              .map(
                (t) => `
              <div class="card mini-card">
                <span class="eb" style="color:${t.level === 'bad' ? 'var(--bad)' : 'var(--warn)'}">${esc(t.label)}</span>
                <span class="n mini-num">${esc(t.value)}</span>
                <span class="sub n" style="font-size:11px">${esc(t.caption)}</span>
              </div>`,
              )
              .join('')}</div>`
          : ''
      }
    `;

    const pillarsCard = `
      <div class="card">
        <div class="row-between">
          <span class="eb">pillars</span>
          <span class="eb n">${totalCalls} calls · ${esc(formatTok(totalSaved))} saved</span>
        </div>
        ${totalCalls > 0 ? `<div class="stack-bar">${pillarSegs}</div>` : ''}
        <div style="display:flex;flex-direction:column;gap:7px">
          ${vm.pillars
            .map(
              (p) => `
            <div class="row-line">
              <span class="swatch" style="background:${pillarColors[p.hue] || 'var(--accent)'}"></span>
              <span style="flex:1">${esc(p.label)}</span>
              <span class="n mono" style="font-size:12px"><span class="sub">${p.calls} calls</span> &nbsp;${esc(p.saved.replace(' tok', ''))}</span>
            </div>
          `,
            )
            .join('')}
        </div>
      </div>
    `;


    const liveRows = vm.live?.rows || [];
    const liveCard = `
      <div class="card" style="gap:8px">
        <div class="row-between">
          <span class="eb">live</span>
          <span class="eb n">${esc(vm.live?.status?.text || 'no calls yet')}</span>
        </div>
        ${
          liveRows.length === 0
            ? `<span class="sub">No calls recorded in this window yet.</span>`
            : liveRows
                .slice(0, 12)
                .map(
                  (r) => `
          <div class="live-row">
            <span class="live-dot ${r.engram ? '' : 'host'}"></span>
            <span class="live-name ${r.engram ? '' : 'host'}">${esc(r.label)}</span>
            <span class="live-detail">${esc(r.detail)}</span>
            <span class="sub n">${esc(r.age)}</span>
          </div>
        `,
                )
                .join('')
        }
      </div>
    `;

    return `
      ${renderAttention(vm)}
      <div class="grid-2">
        <div class="col-stack">
          ${bentoCard}
          ${pillarsCard}
        </div>
        <div class="col-stack">
          ${liveCard}
        </div>
      </div>
      ${renderFooter(vm, meta)}
    `;
  }

  function renderEvidence(vm, meta) {
    const proof = vm.proof;
    const out = vm.outcomes || [];
    const totalOut = out.reduce((n, o) => n + o.count, 0);
    const staleCalls = meta?.staleCalls ?? 0;
    const segColor = { ok: 'var(--accent)', warn: 'var(--warn)', idle: 'var(--a2)', bad: 'var(--bad)' };
    const breakdown = proof?.breakdown || proof?.sizes || [];
    const maxAvg = Math.max(1, ...breakdown.map((b) => b.avg || 0));

    const heroTiles = proof
      ? `
        <div class="bento-subgrid">
          ${proof.tiles
            .map((t, i) => {
              const cap = i === 1 && t.value === '-' ? 'needs hook timing' : t.caption;
              return `
                <div class="card" style="gap:4px">
                  <span class="eb">${esc(t.label)}</span>
                  <div class="n" style="display:flex;align-items:baseline;gap:3px">
                    <span class="mono" style="font-size:32px;font-weight:300;letter-spacing:-1.6px;line-height:1.1;${i === 0 ? 'color:var(--accent)' : ''}">${esc(t.value)}</span>
                    ${t.unit ? `<span class="sub">${esc(t.unit)}</span>` : ''}
                  </div>
                  <span class="sub n">${esc(cap)}</span>
                </div>
              `;
            })
            .join('')}
        </div>
      `
      : '';

    const breakdownCard = proof
      ? `
        <div class="card">
          <div class="row-between">
            <span class="eb">evidence · measured</span>
            <span class="eb">${proof.source === 'mixed' ? 'eg + host measured' : 'host-measured'}, ${esc(state.win)}</span>
          </div>
          <span class="sub">Tokens per call, by where the answer came from</span>
          ${breakdown
            .map((b) => {
              const w = b.calls === 0 ? 0 : Math.max(2, Math.round((100 * b.avg) / maxAvg));
              const cls = b.hue === 'accent' ? '' : 'neutral';
              return `
                <div style="display:flex;flex-direction:column;gap:5px">
                  <div style="display:flex;align-items:baseline;gap:6px">
                    <span style="font-size:12.5px;font-weight:500">${esc(b.label)}</span>
                    <span class="sub n">${b.calls} calls</span>
                    <span class="n mono" style="margin-left:auto;font-size:12px">${esc(b.value)}</span>
                  </div>
                  <div class="track"><div class="track-fill ${cls}" style="width:${w}%"></div></div>
                </div>
              `;
            })
            .join('')}
          ${proof.sizeRatio || proof.gap ? `<div class="callout n">${esc(proof.sizeRatio || proof.gap)}</div>` : ''}
        </div>
      `
      : `
        <div class="card state-card">
          <span class="eb">evidence · measured</span>
          <span class="mono-wait">&gt; waiting for measured calls_</span>
          <span class="sub">Host-timed sizes and latencies appear once tool calls complete.</span>
        </div>
      `;

    const metricRows = proof ? [...proof.rows] : [];
    if (proof?.speedup) {
      const latIdx = metricRows.findIndex((r) => r.label === 'Latency p50');
      const speedRow = {
        label: 'Latency vs shell',
        value: proof.speedup,
        caption: latIdx >= 0 ? `engram vs shell search (${metricRows[latIdx].value})` : 'engram vs shell search',
        level: 'ok',
      };
      if (latIdx >= 0) metricRows.splice(latIdx, 1, speedRow);
      else metricRows.unshift(speedRow);
    }

    const metricsCard =
      metricRows.length > 0
        ? `
        <div class="card div-list">
          ${metricRows
            .map(
              (r) => `
            <div class="div-row">
              <div style="flex:1;min-width:0;display:flex;flex-direction:column;gap:2px">
                <span style="font-size:12.5px;font-weight:500">${esc(r.label)}</span>
                <span class="sub">${esc(r.caption)}</span>
              </div>
              <span class="n mono" style="font-size:14px;color:${r.level === 'ok' ? 'var(--accent)' : r.level === 'warn' ? 'var(--warn)' : r.level === 'bad' ? 'var(--bad)' : 'var(--text)'}">${esc(r.value)}</span>
            </div>
          `,
            )
            .join('')}
        </div>
      `
        : '';

    const outcomesCard = `
      <div class="card">
        <div class="row-between">
          <span class="eb">outcomes</span>
          <span class="eb n">${totalOut} calls${staleCalls > 0 ? ` · ${staleCalls} stale` : ''}</span>
        </div>
        ${
          totalOut > 0
            ? `<div class="stack-bar">${out.map((o) => `<div class="stack-seg" style="width:${Math.max(2, Math.round(o.pct))}%;background:${segColor[o.level] || 'var(--accent)'}"></div>`).join('')}</div>`
            : ''
        }
        <div class="legend-grid">
          ${out
            .map(
              (o) => `
            <div class="row-line">
              <span class="swatch" style="background:${segColor[o.level] || 'var(--accent)'}"></span>
              <span style="flex:1">${esc(o.label)}</span>
              <span class="n mono" style="font-size:12px">${o.count}</span>
            </div>
          `,
            )
            .join('')}
          ${
            staleCalls > 0
              ? `
            <div class="row-line">
              <span class="swatch" style="background:var(--a2)"></span>
              <span style="flex:1">Stale</span>
              <span class="n mono" style="font-size:12px">${staleCalls}</span>
            </div>
          `
              : ''
          }
        </div>
      </div>
    `;

    return `
      <div class="grid-2">
        <div class="col-stack">
          ${heroTiles}
          ${breakdownCard}
        </div>
        <div class="col-stack">
          ${metricsCard}
          ${outcomesCard}
        </div>
      </div>
      <div class="eb footer-line">ledger keeps kind, time, size and duration only. never command or result text.</div>
    `;
  }

  function renderTools(vm, meta) {
    const act = vm.activity;
    const peak = Math.max(1, act.peak || 1);
    const tools = vm.tools || [];
    const maxShare = Math.max(1, ...tools.map((t) => t.sharePct || 0));
    const totalCalls = meta?.totalCalls ?? tools.reduce((n, t) => n + t.calls, 0);
    const inspected = tools.find((t) => t.name === state.selectedTool) || tools[0] || null;

    const activityCard = `
      <div class="card">
        <div class="row-between">
          <span class="eb">activity</span>
          <span class="eb n">${esc([act.rate, `${totalCalls} calls`].filter(Boolean).join(' · '))}</span>
        </div>
        <div class="hist">
          ${(act.bars || [])
            .map((b) => {
              if (b.calls === 0) return '<div class="hist-bar empty"></div>';
              const pct = Math.max(6, Math.round((b.calls / peak) * 100));
              const isPeak = b.calls === peak;
              return `<div class="hist-bar ${isPeak ? 'peak' : ''}" style="height:${pct}%"></div>`;
            })
            .join('')}
        </div>
        <div class="eb n row-between">
          <span>${esc(act.from || '')}</span>
          ${act.peak > 0 && act.peakAt ? `<span style="color:var(--accent)">peak ${act.peak} at ${esc(act.peakAt)}</span>` : ''}
          <span>${esc(act.to ? 'now' : '')}</span>
        </div>
      </div>
    `;

    const toolsListCard = `
      <div class="card tools-card">
        <div class="row-between" style="padding:0 6px 6px"><span class="eb">tools</span><span class="eb">by saved tokens</span></div>
        ${tools
          .map((t, i) => {
            const open = state.selectedTool === t.name || (inspected?.name === t.name && state.selectedTool === '');
            const inlineOpen = state.selectedTool === t.name;
            const fillPct = Math.max(2, Math.round((t.sharePct / maxShare) * 100));
            return `
              <button type="button" class="tool-btn ${open ? 'open' : ''}" data-tool="${esc(t.name)}">
                <div style="display:flex;align-items:baseline;gap:8px;width:100%">
                  <span class="eb n" style="width:12px">${i + 1}</span>
                  <span class="mono" style="font-size:12.5px;font-weight:500">${esc(t.name)}</span>
                  <span class="n mono" style="margin-left:auto;font-size:12px;color:var(--accent)">${esc(t.saved.replace('~', ''))}</span>
                  <span class="n mono sub" style="font-size:11px;min-width:28px;text-align:right">${Math.round(t.sharePct)}%</span>
                </div>
                <div class="track" style="width:100%"><div class="track-fill" style="width:${fillPct}%"></div></div>
                <div class="n mono sub" style="display:flex;gap:12px;font-size:11px">
                  ${t.chips
                    .map(
                      (c) =>
                        `<span style="${c.level === 'warn' ? 'color:var(--warn)' : c.level === 'bad' ? 'color:var(--bad)' : ''}">${esc(c.label)} ${esc(c.value)}</span>`,
                    )
                    .join('')}
                </div>
                ${
                  inlineOpen
                    ? `<div class="tool-detail tools-inline-detail n">${t.detail
                        .map(
                          (d) => `<span class="sub">${esc(d.label)}</span><span class="mono" style="text-align:right">${esc(d.value)}</span>`,
                        )
                        .join('')}</div>`
                    : ''
                }
              </button>
            `;
          })
          .join('')}
      </div>
    `;

    const inspectorCard = inspected
      ? `
      <div class="card tool-inspector">
        <div class="row-between">
          <span class="eb">selected tool</span>
          <span class="mono" style="font-size:12.5px;font-weight:500">${esc(inspected.name)}</span>
        </div>
        <div class="tool-detail n" style="margin-top:0">
          ${inspected.detail
            .map(
              (d) => `<span class="sub">${esc(d.label)}</span><span class="mono" style="text-align:right">${esc(d.value)}</span>`,
            )
            .join('')}
        </div>
        <span class="sub n">Share ${Math.round(inspected.sharePct)}% · ${esc(inspected.saved.replace('~', ''))} saved</span>
      </div>
    `
      : '';

    return `
      ${activityCard}
      <div class="tools-layout">
        ${toolsListCard}
        ${inspectorCard}
      </div>
      <div class="eb footer-line">click a tool for latency and miss detail.</div>
    `;
  }

  function render() {
    const scrollY = window.scrollY;
    const p = state.payload;
    if (!p) return;

    if (!p.ok || !p.vm) {
      root.innerHTML = `
        ${renderHeader(null)}
        <div class="card state-card error">
          <span class="eb" style="color:var(--bad)">state · error</span>
          <span class="serif" style="font-size:22px;line-height:1.1">Cannot read engram</span>
          <span class="sub" style="line-height:1.45">${esc(p.error || 'eg unavailable')}</span>
          <button type="button" class="retry-btn" data-act="refresh">retry</button>
        </div>
      `;
      window.scrollTo(0, scrollY);
      return;
    }

    const vm = p.vm;
    const meta = p.meta || null;
    if (vm.kind !== 'ready') {
      const waiting = vm.kind === 'waiting';
      root.innerHTML = `
        ${renderHeader(vm)}
        ${renderCapsule(vm)}
        ${renderWindowRow(vm, meta)}
        <div class="card state-card">
          <span class="eb">state · ${esc(vm.kind)}</span>
          <span class="mono-wait">${waiting ? '&gt; waiting for first call_' : '&gt; no calls in this repo yet_'}</span>
          <span class="sub" style="line-height:1.45">${waiting ? 'Numbers appear once the agent calls context, impact or search in this window.' : 'Calls from this agent exist in other repositories.'}</span>
        </div>
        ${renderAttention(vm)}
        ${renderFooter(vm, meta)}
      `;
      window.scrollTo(0, scrollY);
      return;
    }

    const body =
      state.tab === 'evidence'
        ? renderEvidence(vm, meta)
        : state.tab === 'tools'
          ? renderTools(vm, meta)
          : renderOverview(vm, meta);

    root.innerHTML = `
      ${renderHeader(vm)}
      ${renderCapsule(vm)}
      ${renderTabs(vm)}
      ${renderWindowRow(vm, meta)}
      ${body}
    `;
    window.scrollTo(0, scrollY);
  }

  async function poll({ force = false, background = false } = {}) {
    if (state.inFlight && !force) return;
    state.inFlight = true;
    try {
      const conv = encodeURIComponent(currentConv());
      const win = encodeURIComponent(state.win);
      const etag = force ? '' : encodeURIComponent(state.etag);
      const path = `/api/session?conversationId=${conv}&window=${win}&etag=${etag}${force ? '&force=1' : ''}`;
      const res = await sidecarFetch(path, {
        method: 'GET',
        headers: background ? { 'X-Sidecar-Background-Poll': '1' } : {},
      });
      if (!res.ok) throw new Error(`HTTP ${res.status}`);
      const data = await res.json();
      if (data.etag) state.etag = data.etag;
      if (data.unchanged) {
        updateAgeOnly(data.generatedAt);
      } else {
        state.payload = data;
        render();
      }
    } catch (err) {
      state.payload = { ok: false, error: err?.message || 'Failed to contact sidecar', vm: null };
      render();
    } finally {
      state.inFlight = false;
    }
  }

  function scheduleNext() {
    if (state.pollTimer) clearTimeout(state.pollTimer);
    const delay = isPaneVisible() ? POLL_ACTIVE_MS : POLL_HIDDEN_MS;
    state.pollTimer = setTimeout(async () => {
      await poll({ background: !isPaneVisible() });
      scheduleNext();
    }, delay);
  }

  root.addEventListener('click', (ev) => {
    const btn = ev.target.closest('[data-act],[data-tab],[data-win],[data-tool]');
    if (!btn) return;
    if (btn.dataset.tab) {
      state.tab = btn.dataset.tab;
      render();
      return;
    }
    if (btn.dataset.win) {
      state.win = btn.dataset.win;
      state.etag = '';
      void poll({ force: true });
      return;
    }
    if (btn.dataset.tool) {
      const name = btn.dataset.tool;
      state.selectedTool = state.selectedTool === name ? '' : name;
      render();
      return;
    }
    if (btn.dataset.act === 'refresh') {
      state.etag = '';
      void poll({ force: true });
      return;
    }
    if (btn.dataset.act === 'toggle-capsule') {
      state.capsule = state.capsule === 'hidden' ? 'values' : 'hidden';
      render();
      return;
    }
    if (btn.dataset.act === 'cycle-capsule') {
      state.capsule = state.capsule === 'values' ? 'rings' : 'values';
      render();
      return;
    }
    if (btn.dataset.act === 'jump-attention') {
      state.tab = 'overview';
      render();
      root.querySelector('.attn-card')?.scrollIntoView({ block: 'nearest' });
      return;
    }
    if (btn.dataset.act === 'hide-capsule') {
      state.capsule = 'hidden';
      render();
    }
  });

  document.addEventListener('visibilitychange', () => {
    if (isPaneVisible()) {
      void poll({ force: false });
    }
  });

  void poll({ force: true }).then(scheduleNext);
})();
