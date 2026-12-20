(() => {
  const esc = (s) =>
    String(s ?? '').replace(/[&<>"']/g, (c) => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;' }[c]));

  function formatTok(n) {
    if (n < 1000) return String(Math.round(n));
    if (n < 100_000) return `${(n / 1000).toFixed(1)}k`;
    return `${Math.round(n / 1000)}k`;
  }

  function formatBytes(b) {
    if (typeof b !== 'number' || b <= 0) return '0 B';
    if (b < 1024) return `${b} B`;
    if (b < 1024 * 1024) return `${(b / 1024).toFixed(1)} KB`;
    return `${(b / (1024 * 1024)).toFixed(1)} MB`;
  }

  function logoSvg() {
    return '<svg class="logo-mark" width="22" height="24" viewBox="9 7 46 50" fill="none" role="img" aria-label="engram"><g transform="translate(8 8)" stroke="currentColor" stroke-width="3.4" stroke-linecap="round" stroke-linejoin="round"><path d="M 41.32 14 L 24 4 L 6.68 14 L 6.68 34 L 24 44 L 41.32 34"></path><line x1="41.32" y1="14" x2="24" y2="24"></line></g><g fill="currentColor" transform="translate(8 8)"><circle cx="24" cy="4" r="3.6"></circle><circle cx="41.32" cy="14" r="3.6"></circle><circle cx="41.32" cy="34" r="3.6"></circle><circle cx="24" cy="44" r="3.6"></circle><circle cx="6.68" cy="34" r="3.6"></circle><circle cx="6.68" cy="14" r="3.6"></circle><circle cx="24" cy="24" r="3.8"></circle></g></svg>';
  }

  function sunIconSvg() {
    return '<svg width="14" height="14" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.4" stroke-linecap="round" aria-hidden="true"><circle cx="8" cy="8" r="3"></circle><path d="M8 1v1.6M8 13.4V15M1 8h1.6M13.4 8H15M3 3l1.1 1.1M11.9 11.9 13 13M3 13l1.1-1.1M11.9 4.1 13 3"></path></svg>';
  }

  function moonIconSvg() {
    return '<svg width="14" height="14" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.4" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M13.5 9.6A5.7 5.7 0 0 1 6.4 2.5a5.7 5.7 0 1 0 7.1 7.1z"></path></svg>';
  }

  function periodLabel(win) {
    if (win === '1h') return 'hour';
    if (win === '24h') return '24 hours';
    if (win === '7d') return '7 days';
    if (win === '30d') return '30 days';
    return 'session';
  }

  function scaleCounts(items, maxCells) {
    const nonZero = items.filter((it) => it.count > 0);
    const total = nonZero.reduce((s, it) => s + it.count, 0);
    if (total === 0) return [];
    if (total <= maxCells) return nonZero.map((it) => ({ ...it, cells: it.count }));
    const scaled = nonZero.map((it) => ({
      ...it,
      cells: Math.max(1, Math.round((it.count / total) * maxCells)),
    }));
    let diff = scaled.reduce((s, it) => s + it.cells, 0) - maxCells;
    while (diff > 0) {
      const largest = scaled.filter((it) => it.cells > 1).sort((a, b) => b.cells - a.cells)[0];
      if (!largest) break;
      largest.cells--;
      diff--;
    }
    while (diff < 0) {
      const largest = scaled.sort((a, b) => b.cells - a.cells)[0];
      if (!largest) break;
      largest.cells++;
      diff++;
    }
    return scaled;
  }

  function renderHeader(vm, state) {
    const attnCount = vm?.attention?.length ?? 0;
    const isDark = state.theme === 'dark';
    const checkChip =
      attnCount > 0
        ? `<button type="button" class="chip c-warn" data-act="jump-attention" title="! ${attnCount} to check"><span class="chip-dot" aria-hidden="true"></span><span class="sr-only">! </span>${attnCount} to check</button>`
        : '';
    return `
      <header class="hdr">
        ${logoSvg()}
        <span class="wordmark" aria-label="engram">ngram</span>
        ${checkChip}
        <button type="button" class="ib" data-act="toggle-theme" aria-label="${isDark ? 'Switch to One Light' : 'Switch to One Dark Pro'}" title="${isDark ? 'Switch to One Light' : 'Switch to One Dark Pro'}">
          ${isDark ? moonIconSvg() : sunIconSvg()}
        </button>
      </header>
    `;
  }

  function renderTabs(state) {
    const defs = [
      ['overview', 'Overview'],
      ['evidence', 'Evidence'],
      ['engine', 'Engine'],
      ['tools', 'Tools'],
    ];
    return `
      <nav class="tabbar" role="tablist" aria-label="Engram views">
        ${defs
          .map(
            ([id, label]) =>
              `<button type="button" role="tab" id="tab-${id}" aria-controls="panel-${id}" aria-selected="${state.tab === id}" tabindex="${state.tab === id ? '0' : '-1'}" class="tab" data-tab="${id}">${label}</button>`,
          )
          .join('')}
      </nav>
    `;
  }

  function renderWindowPills(state) {
    const wins = [
      ['session', 'Session'],
      ['1h', '1h'],
      ['24h', '24h'],
      ['7d', '7d'],
      ['30d', '30d'],
    ];
    return `
      <div class="pill-group" role="group" aria-label="Time window">
        ${wins
          .map(
            ([id, label]) =>
              `<button type="button" class="pill" aria-pressed="${state.win === id}" data-win="${id}">${label}</button>`,
          )
          .join('')}
      </div>
    `;
  }

  function renderInflightNotice(vm, state) {
    const pending = Array.isArray(vm?.pending) ? vm.pending : [];
    const idxBuilding = Boolean(vm?.engine?.index?.building) || state.buildStatus === 'running';
    const emb = vm?.engine?.judge?.embed_status;
    const embRunning = emb?.state === 'running';
    if (!idxBuilding && !embRunning && pending.length === 0) return '';

    let text = '';
    let pct = null;
    if (idxBuilding) {
      text = 'Rebuilding the code index...';
    } else if (embRunning) {
      const done = emb.done ?? 0;
      const total = emb.total ?? 0;
      pct = total > 0 ? Math.round((done / total) * 100) : 0;
      text = `Learning ${emb.lang || 'symbols'} (${done.toLocaleString()} / ${total.toLocaleString()})`;
    } else {
      const top = pending[pending.length - 1];
      const secs = Math.max(0, (Date.now() - (top.startedMs || Date.now())) / 1000).toFixed(1);
      text = `Running ${top.k}${top.sub ? ' (sub)' : ''} · ${secs}s`;
    }
    return `
      <div class="card notice-card" aria-live="off">
        <div class="notice-row">
          <span class="notice-dot" aria-hidden="true"></span>
          <span class="label trunc">${esc(text)}</span>
          ${pct !== null ? `<span class="pct n">${pct}%</span>` : ''}
        </div>
        ${pct !== null ? `<div class="track"><div class="bar-fill" style="width:${Math.max(2, Math.min(100, pct))}%"></div></div>` : ''}
      </div>
    `;
  }

  function renderSystemState(vm, meta, state) {
    const hasInflight = Array.isArray(vm.pending) && vm.pending.length > 0;
    let body = '';
    if (hasInflight) {
      const top = vm.pending[vm.pending.length - 1];
      const secs = Math.max(0, (Date.now() - (top.startedMs || Date.now())) / 1000).toFixed(1);
      body = `
        <section class="hero hero-ok" aria-live="off">
          <span class="eyebrow" style="color:var(--ok-ink)" title="+ Running"><span class="sr-only">+ </span>Engram is on it</span>
          <span class="kpi n">${esc(top.k)}</span>
          <div class="track track-surface"><div class="bar-fill" style="width:38%"></div></div>
          <span class="body">The first answer is still coming, ${esc(secs)}s so far. Totals will fill in when it lands.</span>
        </section>
      `;
    } else if (vm.kind === 'waiting') {
      body = `
        <section class="card">
          <span class="title">Nothing to show yet</span>
          <span class="body" style="color:var(--ink-muted)">Ask the agent to search or look into your code. Numbers show up after the first engram call.</span>
        </section>
      `;
    } else {
      const repos = Array.isArray(vm.elsewhereRepos) ? vm.elsewhereRepos : [];
      body = `
        <section class="card" style="gap:0;padding-bottom:6px">
          <span class="heading">This chat is working outside the current repo</span>
          <span class="caption" style="padding:2px 0 8px">Pick where you'd like to look.</span>
          ${
            repos.length > 0
              ? repos
                  .map((r, i) => {
                    const ini = String(r.name || '??').replace(/[^a-zA-Z0-9]/g, '').slice(0, 2).toUpperCase().padEnd(2, '?');
                    return `
                      <div class="row ${i === 0 ? 'row-first' : ''}">
                        <span class="av">${esc(ini)}</span>
                        <div class="row-meta">
                          <div class="label trunc">${esc(r.name)}</div>
                          <div class="caption">Logged outside this repository</div>
                        </div>
                        <span class="chip c-neutral n">${r.calls} ${r.calls === 1 ? 'call' : 'calls'}</span>
                      </div>
                    `;
                  })
                  .join('')
              : `<div class="row row-first"><span class="caption">No calls in this repository yet.</span></div>`
          }
        </section>
      `;
    }
    return `${body}${renderFooter(vm, meta)}`;
  }

  function renderFooter(vm, meta) {
    const idx = vm?.index;
    if (idx) {
      const ver = meta?.version ? `engram ${meta.version}` : 'engram';
      const staleText =
        idx.staleFiles === 0
          ? 'index fresh'
          : idx.staleFiles != null
            ? `${idx.staleFiles} ${idx.staleFiles === 1 ? 'file' : 'files'} to refresh`
            : 'index ready';
      return `<div class="caption n footer">${esc(`${ver} \u00B7 ${staleText} \u00B7 ${idx.symbols.toLocaleString()} symbols`)}</div>`;
    }
    return `<div class="caption n footer">${esc(vm?.footer || 'engram')}</div>`;
  }

  function cumulativeBars(timeline) {
    const raw = (timeline || []).map((b) => Math.max(0, b.calls ? (b.saved ?? b.saved_tokens ?? 0) : 0));
    const source = raw.length > 0 ? raw : [];
    if (source.length === 0) return '';
    const count = 40;
    let run = 0;
    const cum = [];
    for (let i = 0; i < count; i++) {
      const idx = Math.min(source.length - 1, Math.floor((i / count) * source.length));
      const nextIdx = Math.min(source.length, Math.floor(((i + 1) / count) * source.length));
      if (nextIdx > idx) {
        for (let j = idx; j < nextIdx; j++) run += source[j] || 0;
      }
      cum.push(run);
    }
    const max = Math.max(1, cum[cum.length - 1] || 0);
    return `
      <div class="cum-bars" aria-hidden="true">
        ${cum
          .map((v, i) => {
            const h = Math.max(4, Math.round((v / max) * 100));
            return `<div class="cum-col ${i === count - 1 ? 'cum-col-last' : ''}" style="height:${h}%"></div>`;
          })
          .join('')}
      </div>
    `;
  }

  function renderOverview(vm, meta, state) {
    const saved = vm.saved;
    const isRawDelta = Boolean(saved.delta && saved.delta.text.startsWith('was '));
    const cleanDeltaText = saved.delta ? saved.delta.text.replace(/^[+-]/, '') : '';
    const deltaChip = saved.delta
      ? isRawDelta
        ? `<span class="chip n c-surface">${esc(saved.delta.text)} before</span>`
        : `<span class="chip n ${saved.delta.level === 'warn' ? 'c-surface-warn' : saved.delta.level === 'ok' ? 'c-surface-ok' : 'c-surface'}">${saved.delta.level === 'ok' ? '\u25B2 ' : saved.delta.level === 'warn' ? '\u25BC ' : ''}${esc(cleanDeltaText)} vs the ${esc(state.win)} before</span>`
      : '';
    const dollarChip = saved.caption ? `<span class="chip c-surface n">${esc(saved.caption)}</span>` : '';

    const pillars = vm.pillars || [];
    const totalSaved = pillars.reduce((s, p) => s + (p.savedTokens || 0), 0);
    const pillarCls = { graph: 'seg-g', reuse: 'seg-r', memory: 'seg-m' };
    const swCls = { graph: 'sw-g', reuse: 'sw-r', memory: 'sw-m' };

    const cumInput = (vm.activity?.bars || []).map((b, i) => ({
      calls: b.calls,
      saved: vm.activity?.saved?.[i] ?? 0,
    }));

    const lanes = vm.swimlanes || { engram: [], grep: [], edits: [], secondLookCount: 0, grepCount: 0, editCount: 0, chatAdoptionPct: null, spanLabel: '' };
    const otherGrepCount = Math.max(0, lanes.grepCount - lanes.secondLookCount);
    const laneScopeLabel =
      state.win !== 'session' && lanes.spanLabel && lanes.spanLabel !== 'this chat'
        ? `this chat \u00B7 ${lanes.spanLabel}`
        : lanes.spanLabel || (state.win === 'session' ? 'this chat' : `last ${periodLabel(state.win)}`);
    const displayAdPct =
      state.win !== 'session' && typeof lanes.chatAdoptionPct === 'number'
        ? `${lanes.chatAdoptionPct}%`
        : vm.adoption?.value;
    const adSummary =
      displayAdPct && displayAdPct !== '-'
        ? `${displayAdPct} of lookups in this chat started with engram.`
        : 'Engram answered your code lookups in this chat.';
    const secondSummary =
      lanes.secondLookCount > 0
        ? ` ${lanes.secondLookCount} amber ${lanes.secondLookCount === 1 ? 'dot was' : 'dots were'} a second-look grep within 3 calls after engram.`
        : otherGrepCount > 0
          ? ` ${otherGrepCount} muted ${otherGrepCount === 1 ? 'dot was' : 'dots were'} other grep calls.`
          : '';

    return `
      <section class="hero hero-ok">
        <span class="eyebrow" style="color:var(--ok-ink)" title="+ Saved"><span class="sr-only">+ </span>Engram saved you</span>
        <div class="val-row">
          <span class="kpi-xl n">${esc(saved.value)}</span>
          <span class="body" style="color:var(--ink-muted)">tokens</span>
        </div>
        ${deltaChip || dollarChip ? `<div class="check-chips">${deltaChip}${dollarChip}</div>` : ''}
        ${cumulativeBars(cumInput)}
        ${
          totalSaved > 0
            ? `<div class="seg-row" role="img" aria-label="${esc(pillars.map((p) => `${p.label} ${p.saved}`).join(', '))}">
                ${pillars
                  .filter((p) => p.savedTokens > 0)
                  .map((p) => `<div class="seg ${pillarCls[p.key] || 'seg-g'}" style="flex:${p.savedTokens}"></div>`)
                  .join('')}
              </div>
              <div class="legend caption n">
                ${pillars.map((p) => `<span class="legend-item"><span class="sw ${swCls[p.key] || 'sw-g'}" aria-hidden="true"></span>${esc(p.label)} ${esc(formatTok(p.savedTokens))}</span>`).join('')}
              </div>`
            : ''
        }
        <span class="sr-only">${esc(`Engram saved ${saved.value} tokens in the ${periodLabel(state.win)} window.`)}</span>
      </section>

      <section class="card">
        <div class="row-head">
          <span class="heading">Your session</span>
          <span class="caption">${esc(laneScopeLabel)}</span>
        </div>
        <div class="lanes" role="img" aria-label="${esc(`${lanes.engram.length} engram calls, ${lanes.grepCount} grep calls (${lanes.secondLookCount} second look), ${lanes.editCount} edits.`)}">
          <div class="lane-row">
            <span class="micro lane-label">Engram</span>
            <div class="lane">
              ${lanes.engram.map((d) => `<span class="lane-dot lane-dot-e" style="left:${d.posPct}%" title="${esc(d.tool)}"></span>`).join('')}
            </div>
          </div>
          <div class="lane-row">
            <span class="micro lane-label">Grep</span>
            <div class="lane">
              ${lanes.grep.map((d) => `<span class="lane-dot ${d.secondLook ? 'lane-dot-w' : 'lane-dot-m'}" style="left:${d.posPct}%" title="${d.secondLook ? '! Second look after engram' : 'Other grep'}"></span>`).join('')}
            </div>
          </div>
          <div class="lane-row">
            <span class="micro lane-label">Edits</span>
            <div class="lane">
              ${lanes.edits.map((d) => `<span class="lane-tick" style="left:${d.posPct}%" title="Code edit"></span>`).join('')}
            </div>
          </div>
        </div>
        <div class="legend caption">
          <span class="legend-item"><span class="sw sw-ok" aria-hidden="true"></span>engram answered</span>
          <span class="legend-item"><span class="sw sw-warn" aria-hidden="true"></span>second look</span>
          ${otherGrepCount > 0 ? `<span class="legend-item"><span class="sw sw-mute" aria-hidden="true"></span>other grep</span>` : ''}
        </div>
        <span class="body" style="color:var(--ink-muted)">${esc(adSummary + secondSummary)}</span>
      </section>

      ${renderFooter(vm, meta)}
    `;
  }

  function renderTreemap(tools) {
    const saving = tools.filter((t) => (t.savedTokens || 0) > 0);
    if (saving.length < 2) return '';
    const [t0, t1, t2, ...rest] = saving;
    const total = saving.reduce((s, t) => s + t.savedTokens, 0) || 1;
    const w0 = Math.max(20, Math.round(((t0?.savedTokens || 0) / total) * 100));
    const midSum = (t1?.savedTokens || 0) + (t2?.savedTokens || 0);
    const restSum = rest.reduce((s, t) => s + t.savedTokens, 0);
    const wMid = Math.max(18, Math.round((midSum / total) * 100));
    const wRight = restSum > 0 ? Math.max(12, Math.round((restSum / total) * 100)) : 0;

    return `
      <section class="card">
        <div class="row-head">
          <span class="heading">Who earned the savings</span>
          <span class="caption">size = tokens saved</span>
        </div>
        <div class="treemap" role="img" aria-label="${esc(saving.slice(0, 5).map((t) => `${t.name} ${t.saved}`).join(', '))}">
          <div class="tm-col" style="flex:${w0}">
            <div class="tm-tile tm-0 label" style="flex:1"><span class="trunc">${esc(t0.name)}</span><span class="n" style="font-weight:500">${esc(t0.saved)}</span></div>
          </div>
          ${
            t1
              ? `<div class="tm-col" style="flex:${wMid}">
                  <div class="tm-tile tm-1 label" style="flex:${Math.max(1, t1.savedTokens)}"><span class="trunc">${esc(t1.name)}</span><span class="n" style="font-weight:500">${esc(t1.saved)}</span></div>
                  ${t2 ? `<div class="tm-tile tm-2 label" style="flex:${Math.max(1, t2.savedTokens)}"><span class="trunc">${esc(t2.name)}</span><span class="n" style="font-weight:500">${esc(t2.saved)}</span></div>` : ''}
                </div>`
              : ''
          }
          ${
            rest.length > 0
              ? `<div class="tm-col" style="flex:${wRight}">
                  ${rest.slice(0, 3).map((t) => `<div class="tm-tile tm-s" style="flex:${Math.max(1, t.savedTokens)}" title="${esc(`${t.name} ${t.saved}`)}"></div>`).join('')}
                </div>`
              : ''
          }
        </div>
        ${
          rest.length > 0
            ? `<span class="caption n">Small tiles: ${esc(rest.map((t) => `${t.name} ${t.saved}`).join(' \u00B7 '))}</span>`
            : ''
        }
      </section>
    `;
  }

  function renderTools(vm, meta, state) {
    const tools = vm.tools || [];
    const top = tools[0];
    const totalSaved = Math.max(1, tools.reduce((s, t) => s + (t.savedTokens || 0), 0));
    const topShare = top ? Math.round((100 * (top.savedTokens || 0)) / totalSaved) : 0;

    const act = vm.activity || { bars: [], peak: 0, peakAt: '', summary: '' };
    const bars = act.bars || [];
    const peak = Math.max(1, ...bars.map((b) => b.calls || 0));
    const totalCalls = bars.reduce((s, b) => s + (b.calls || 0), 0);
    const hasPillarSplit = bars.some((b) => typeof b.graph === 'number' || typeof b.reuse === 'number' || typeof b.memory === 'number');

    const projects = vm.projects || [];
    const topProjects = projects.slice(0, 3);
    const projClasses = ['seg-g', 'seg-r', 'seg-m'];
    const projSw = ['sw-g', 'sw-r', 'sw-m'];

    const maxSaved = Math.max(1, ...tools.map((t) => t.savedTokens || 0));

    return `
      ${
        top
          ? `<section class="hero hero-ok">
              <span class="eyebrow" style="color:var(--ok-ink)">Your most useful tool</span>
              <span class="kpi-xl">${esc(top.name)}</span>
              <span class="body n">Saved ${esc(top.saved)} tokens over ${top.calls} ${top.calls === 1 ? 'call' : 'calls'}, about ${topShare}% of everything engram saved.</span>
            </section>`
          : `<section class="hero hero-ok">
              <span class="eyebrow" style="color:var(--ok-ink)">Tools</span>
              <span class="body">No tool calls recorded in this window yet.</span>
            </section>`
      }

      ${renderTreemap(tools)}

      ${
        bars.length > 0
          ? `<section class="card">
              <div class="row-head">
                <span class="heading">Activity</span>
                <span class="caption n">${totalCalls} calls${act.peakAt ? ` \u00B7 busiest at ${esc(act.peakAt)}` : ''}</span>
              </div>
              <div class="act-bars" role="img" aria-label="${esc(`${totalCalls} calls across ${bars.length} time buckets${act.peakAt ? `, busiest at ${act.peakAt}` : ''}.`)}">
                ${bars
                  .map((b) => {
                    if (!b.calls) return '<div class="act-empty"></div>';
                    const h = Math.max(6, Math.round((b.calls / peak) * 100));
                    if (!hasPillarSplit) {
                      return `<div class="act-col bg-hue" style="height:${h}%"></div>`;
                    }
                    const g = b.graph || 0;
                    const r = b.reuse || 0;
                    const m = b.memory || 0;
                    if (g + r + m === 0) {
                      return `<div class="act-col bg-hue" style="height:${h}%"></div>`;
                    }
                    const sum = g + r + m;
                    const a = Math.round((g / sum) * 100);
                    const p2 = a + Math.round((r / sum) * 100);
                    return `<div class="act-col" style="height:${h}%;background:linear-gradient(to top,var(--hue) 0 ${a}%,var(--hue-65) ${a}% ${p2}%,var(--hue-soft) ${p2}% 100%)"></div>`;
                  })
                  .join('')}
              </div>
              ${
                hasPillarSplit
                  ? `<div class="legend caption">
                      <span class="legend-item"><span class="sw sw-g" aria-hidden="true"></span>Graph</span>
                      <span class="legend-item"><span class="sw sw-r" aria-hidden="true"></span>Reuse</span>
                      <span class="legend-item"><span class="sw sw-m" aria-hidden="true"></span>Memory</span>
                    </div>`
                  : ''
              }
            </section>`
          : ''
      }

      ${
        topProjects.length > 1
          ? `<section class="card">
              <div class="row-head">
                <span class="heading">Across your projects</span>
              </div>
              <div class="seg-row seg-row-lg" role="img" aria-label="${esc(topProjects.map((p) => `${p.name} ${p.calls} calls`).join(', '))}">
                ${topProjects
                  .map((p, i) => `<div class="seg ${projClasses[i] || 'seg-m'}" style="flex:${p.calls}"></div>`)
                  .join('')}
              </div>
              <div class="legend caption n">
                ${topProjects
                  .map((p, i) => `<span class="legend-item"><span class="sw ${projSw[i] || 'sw-m'}" aria-hidden="true"></span>${esc(p.name)} ${p.calls}${i === 0 ? ' calls' : ''}</span>`)
                  .join('')}
              </div>
            </section>`
          : ''
      }

      ${
        tools.length > 0
          ? `<section class="card">
              <div class="row-head">
                <span class="heading">Tools</span>
                <span class="caption">tap one to inspect</span>
              </div>
              ${tools
                .map((t, i) => {
                  const open = state.selectedTool === t.name;
                  const hasSaved = (t.savedTokens || 0) > 0;
                  const barW = hasSaved ? Math.max(2, Math.round((t.savedTokens / maxSaved) * 100)) : 0;
                  return `
                    <div class="tool-item ${i === 0 ? 'tool-item-first' : ''}">
                      <button type="button" class="tool-row-btn" data-tool="${esc(t.name)}" aria-expanded="${open}">
                        <span class="av ${t.level === 'bad' ? 'av-bad' : t.level === 'warn' ? 'av-warn' : ''}">${esc(t.abbr)}</span>
                        <div class="row-meta">
                          <div class="label trunc">${esc(t.name)} \u00B7 ${t.calls} ${t.calls === 1 ? 'call' : 'calls'}</div>
                          <div class="track track-sm" style="margin-top:4px"><div class="bar-fill" style="width:${barW}%"></div></div>
                        </div>
                        <span class="label n" style="${hasSaved ? '' : 'color:var(--ink-muted)'}">${hasSaved ? esc(t.saved) : '\u2014'}</span>
                      </button>
                      ${open ? `<div class="tile"><span class="caption n">${esc(t.detailLine)}</span></div>` : ''}
                    </div>
                  `;
                })
                .join('')}
            </section>`
          : ''
      }

      ${renderFooter(vm, meta)}
    `;
  }

  window.EngramViews = {
    esc,
    formatTok,
    formatBytes,
    periodLabel,
    scaleCounts,
    renderHeader,
    renderTabs,
    renderWindowPills,
    renderInflightNotice,
    renderSystemState,
    renderFooter,
    renderOverview,
    renderTools,
  };
})();
