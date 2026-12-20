(() => {
  const { esc, formatBytes, periodLabel, scaleCounts, renderFooter } = window.EngramViews;

  function renderEvidence(vm, meta, state) {
    const ev = vm.evidence || {};
    const outColors = {
      ok: 'bg-ok',
      miss: 'bg-warn',
      ambiguous: 'bg-mute',
      errors: 'bg-bad',
    };
    const swColors = {
      ok: 'sw-ok',
      miss: 'sw-warn',
      ambiguous: 'sw-mute',
      errors: 'sw-bad',
    };

    const pairedRows = [];
    if (ev.egAvgTok != null && ev.shAvgTok != null && ev.shAvgTok > 0) {
      const maxTok = Math.max(ev.egAvgTok, ev.shAvgTok);
      pairedRows.push({
        name: 'Answer size',
        note: `${Math.round(ev.egAvgTok)} vs ${Math.round(ev.shAvgTok)} tokens`,
        shellPct: Math.max(3, Math.round((ev.shAvgTok / maxTok) * 100)),
        egPct: Math.max(3, Math.round((ev.egAvgTok / maxTok) * 100)),
      });
    }
    if (ev.egP50Ms != null && ev.shP50Ms != null && ev.shP50Ms > 0) {
      const maxMs = Math.max(ev.egP50Ms, ev.shP50Ms);
      const fmt = (v) => (v < 10 ? v.toFixed(1) : String(Math.round(v)));
      pairedRows.push({
        name: 'Speed',
        note: `${fmt(ev.egP50Ms)} vs ${fmt(ev.shP50Ms)} ms`,
        shellPct: Math.max(3, Math.round((ev.shP50Ms / maxMs) * 100)),
        egPct: Math.max(3, Math.round((ev.egP50Ms / maxMs) * 100)),
      });
    }
    if (ev.srcBytes > 0 && ev.outBytes > 0 && ev.srcBytes > ev.outBytes) {
      pairedRows.push({
        name: 'What you read',
        note: `${formatBytes(ev.outBytes)} vs ${formatBytes(ev.srcBytes)}`,
        shellPct: 100,
        egPct: Math.max(3, Math.min(100, Math.round((ev.outBytes / ev.srcBytes) * 100))),
      });
    }

    const outcomes = vm.outcomes || [];
    const totalOut = outcomes.reduce((s, o) => s + o.count, 0);
    const scaledOut = scaleCounts(outcomes, 28);
    const extraNotes = [];
    if ((vm.staleCalls || 0) > 0) extraNotes.push(`${vm.staleCalls} stale`);
    if ((vm.truncCount || 0) > 0) extraNotes.push(`${vm.truncCount} cut short`);

    const deltas = vm.deltas || [];
    const heroHeadline = ev.sizeFactor
      ? `<div class="val-row"><span class="kpi-xl n">${esc(ev.sizeFactor)}</span><span class="body" style="color:var(--ink-muted)">smaller than searching the shell</span></div>`
      : ev.egAvgTok != null
        ? `<div class="val-row"><span class="kpi-xl n">${Math.round(ev.egAvgTok)}</span><span class="body" style="color:var(--ink-muted)">tokens per engram answer</span></div>`
        : `<span class="kpi-xl">Measured</span>`;
    const heroSub =
      ev.egAvgTok != null && ev.shAvgTok != null
        ? `${Math.round(ev.egAvgTok)} tokens per call instead of ${Math.round(ev.shAvgTok)}${ev.speedFactor ? `, and ${ev.speedFactor} faster.` : '.'}`
        : ev.speedFactor
          ? `${ev.speedFactor} faster than shell search on median latency.`
          : 'Waiting for enough shell search samples to compare side by side.';

    const heroEyebrow = ev.speedFactor
      ? 'Smaller, faster answers'
      : ev.sizeFactor
        ? 'Smaller answers'
        : 'Measured answers';

    return `
      <section class="hero hero-ok">
        <span class="eyebrow" style="color:var(--ok-ink)">${heroEyebrow}</span>
        ${heroHeadline}
        <span class="body" style="color:var(--ink-muted)">${esc(heroSub)}</span>
      </section>

      ${
        pairedRows.length > 0
          ? `<section class="card">
              <div class="row-head">
                <span class="heading">Engram vs the shell</span>
                <span class="caption">relative to the larger value</span>
              </div>
              <div class="pair-list">
                ${pairedRows
                  .map(
                    (row) => `
                  <div class="pair">
                    <div class="row-head">
                      <span class="label">${esc(row.name)}</span>
                      <span class="caption n">${esc(row.note)}</span>
                    </div>
                    <div class="track track-lg"><div class="bar-fill-shell" style="width:${row.shellPct}%"></div></div>
                    <div class="track track-lg"><div class="bar-fill" style="width:${row.egPct}%"></div></div>
                  </div>
                `,
                  )
                  .join('')}
              </div>
              <div class="legend caption">
                <span class="legend-item"><span class="sw sw-mute" aria-hidden="true"></span>shell</span>
                <span class="legend-item"><span class="sw sw-g" aria-hidden="true"></span>engram</span>
              </div>
            </section>`
          : ''
      }

      ${
        ev.compressionBlocks != null && ev.compressionBlocks >= 2
          ? `<section class="card">
              <div class="row-head">
                <span class="heading">Less to read</span>
                <span class="caption">1 block = ${ev.compressionRatioVal && ev.compressionRatioVal > 14 ? `~${Math.round(ev.compressionRatioVal / ev.compressionBlocks)} files` : '1 file'}</span>
              </div>
              <div class="sq-grid-14" role="img" aria-label="${esc(`Engram returned 1 block where reading files would have taken ${ev.compressionRatioVal || ev.compressionBlocks}.`)}">
                ${Array.from({ length: ev.compressionBlocks }, (_, i) => `<span class="sq-cell ${i === 0 ? 'bg-hue' : 'bg-soft'}"></span>`).join('')}
              </div>
              <span class="caption">Engram returned 1 block where reading files would have taken ${ev.compressionRatioVal || ev.compressionBlocks}.</span>
            </section>`
          : ''
      }

      ${
        totalOut > 0
          ? `<section class="card">
              <div class="row-head">
                <span class="heading">How your ${totalOut} ${totalOut === 1 ? 'call' : 'calls'} ended</span>
              </div>
              <div class="sq-grid-14" role="img" aria-label="${esc(outcomes.map((o) => `${o.label} ${o.count}`).join(', '))}">
                ${scaledOut
                  .flatMap((o) =>
                    Array.from({ length: o.cells }, () => `<span class="sq-cell ${outColors[o.key] || 'bg-ok'}" title="${esc(o.label)}"></span>`),
                  )
                  .join('')}
              </div>
              <div class="legend caption n">
                ${outcomes.map((o) => `<span class="legend-item"><span class="sw ${swColors[o.key] || 'sw-ok'}" aria-hidden="true"></span>${esc(o.label)} ${o.count}</span>`).join('')}
              </div>
              ${extraNotes.length > 0 ? `<span class="caption n">Note: ${esc(extraNotes.join(' \u00B7 '))}</span>` : ''}
            </section>`
          : ''
      }

      ${
        deltas.length > 0
          ? `<section class="card">
              <div class="row-head">
                <span class="heading">Versus the ${esc(periodLabel(state.win))} before</span>
              </div>
              <div class="tile-grid">
                ${deltas
                  .map((d) => {
                    const color = d.level === 'ok' ? 'var(--ok-ink)' : d.level === 'warn' ? 'var(--warn-ink)' : 'var(--ink)';
                    return `
                      <div class="tile">
                        <span class="micro">${esc(d.name)}</span>
                        <span class="kpi n" style="color:${color}">${esc(d.val)}</span>
                        <span class="caption">${esc(d.note)}</span>
                      </div>
                    `;
                  })
                  .join('')}
              </div>
            </section>`
          : ''
      }

      ${renderFooter(vm, meta)}
    `;
  }

  function renderEngine(vm, meta, state) {
    const eng = vm.engine || {};
    const idx = eng.index || {};
    const j = eng.judge || {};
    const m = eng.memory || {};
    const repo = meta?.repo || '';
    const building = state.buildStatus === 'running' || Boolean(idx.building);
    const staleFiles = idx.stale_files ?? vm.index?.staleFiles ?? 0;

    const langLabel = (raw) => {
      const map = { rust: 'Rust', typescript: 'TypeScript', javascript: 'JavaScript', python: 'Python', html: 'HTML', css: 'CSS', svg: 'SVG' };
      const k = String(raw || '').toLowerCase();
      return map[k] || (k ? k.charAt(0).toUpperCase() + k.slice(1) : 'Other');
    };
    const notesCount = m.notes ?? 0;
    const hasMemHealth = typeof m.valid === 'number' || typeof m.changed === 'number' || typeof m.lost === 'number';
    const memValid = m.valid ?? notesCount;
    const memChanged = m.changed ?? 0;
    const memLost = m.lost ?? 0;
    const drifted = memChanged + memLost;
    const memCells =
      notesCount > 0 && hasMemHealth
        ? scaleCounts(
            [
              { key: 'valid', count: memValid },
              { key: 'changed', count: memChanged },
              { key: 'lost', count: memLost },
            ],
            Math.min(28, notesCount),
          )
        : [];
    const kindMix = Object.entries(m.kind_mix || {});

    let heroHtml = '';
    if (idx.corrupt) {
      heroHtml = `
        <section class="hero hero-bad">
          <span class="eyebrow" style="color:var(--danger-ink)" title="x Index unreadable"><span class="sr-only">x </span>The index could not be read</span>
          <span class="body">Rebuild the index to restore graph navigation. Your source code is untouched.</span>
          <div><button type="button" class="btn btn-bad" data-act="rebuild-index" ${!repo || building ? 'disabled' : ''}>${building ? 'Building...' : 'Rebuild index'}</button></div>
          ${state.buildMsg ? `<span class="caption" style="color:var(--danger-ink)">${esc(state.buildMsg)}</span>` : ''}
        </section>
      `;
    } else if (idx.exists === false || staleFiles > 0) {
      const msg =
        idx.exists === false
          ? 'Build the code index once so graph queries can answer across this repository.'
          : `${staleFiles} ${staleFiles === 1 ? 'file' : 'files'} changed since the last build, so a few symbols may be a little out of date.`;
      heroHtml = `
        <section class="hero hero-warn">
          <span class="eyebrow" style="color:var(--warn-ink)" title="! Needs refresh"><span class="sr-only">! </span>${idx.exists === false ? 'No code index yet' : 'The index needs a refresh'}</span>
          <span class="body">${esc(msg)}</span>
          <div><button type="button" class="btn btn-warn" data-act="rebuild-index" ${!repo || building ? 'disabled' : ''}>${building ? 'Building...' : 'Rebuild index'}</button></div>
          ${state.buildMsg ? `<span class="caption" style="color:var(--danger-ink)">${esc(state.buildMsg)}</span>` : ''}
        </section>
      `;
    } else if (Array.isArray(vm.attention) && vm.attention.length > 0) {
      const items = vm.attention
        .map((a) => `<span class="body">${esc(a.title)}: ${esc(a.detail)}</span>`)
        .join('');
      heroHtml = `
        <section class="hero hero-warn">
          <span class="eyebrow" style="color:var(--warn-ink)" title="! Needs attention"><span class="sr-only">! </span>${vm.attention.length} ${vm.attention.length === 1 ? 'item' : 'items'} to check</span>
          ${items}
        </section>
      `;
    } else {
      heroHtml = `
        <section class="hero hero-ok">
          <span class="eyebrow" style="color:var(--ok-ink)" title="+ Healthy"><span class="sr-only">+ </span>Good news \u2014 everything looks healthy</span>
          <span class="body">Nothing needs your attention. Engram saved you ${esc(vm.saved.value)} tokens in this window.</span>
        </section>
      `;
    }

    const filesCount = idx.files ?? 0;
    const codeMapCells =
      idx.exists !== false && !idx.corrupt && filesCount > 0
        ? scaleCounts(
            [
              { key: 'fresh', count: Math.max(0, filesCount - staleFiles) },
              { key: 'stale', count: staleFiles },
            ],
            Math.min(192, filesCount),
          )
        : [];

    const langs = Object.entries(j.by_lang || {});
    const dbBytes = idx.db_bytes ?? 0;
    const dbMb = (dbBytes / (1024 * 1024)).toFixed(1);
    const dbCap = 50 * 1024 * 1024;
    const dbPct = Math.max(dbBytes > 0 ? 2 : 0, Math.min(100, Math.round((dbBytes / dbCap) * 100)));

    const chips = [];
    if (idx.exists !== false) {
      chips.push(idx.corrupt ? { cls: 'c-bad', cue: 'x', text: 'Index unreadable' } : { cls: 'c-ok', cue: '+', text: 'Index intact' });
    }
    if ((idx.parse_errors ?? 0) > 0) {
      chips.push({ cls: 'c-warn', cue: '!', text: `${idx.parse_errors} parse errors` });
    } else if (idx.exists !== false && !idx.corrupt) {
      chips.push({ cls: 'c-ok', cue: '+', text: 'Parse 100%' });
    }
    if (idx.working_tree_dirty === true) {
      chips.push({ cls: 'c-warn', cue: '!', text: 'Working tree has changes' });
    } else if (idx.working_tree_dirty === false) {
      chips.push({ cls: 'c-ok', cue: '+', text: 'Working tree clean' });
    }
    if (typeof idx.orphans === 'number') {
      chips.push(
        idx.orphans > 0
          ? { cls: 'c-warn', cue: '!', text: `${idx.orphans} orphan ${idx.orphans === 1 ? 'file' : 'files'}` }
          : { cls: 'c-ok', cue: '+', text: 'No orphan files' },
      );
    }

    return `
      ${heroHtml}

      ${
        codeMapCells.length > 0
          ? `<section class="card">
              <div class="row-head">
                <span class="heading">Your code map</span>
                <span class="caption n">${filesCount.toLocaleString()} files</span>
              </div>
              <div class="sq-grid-24" role="img" aria-label="${esc(`${Math.max(0, filesCount - staleFiles)} fresh files, ${staleFiles} stale files.`)}">
                ${codeMapCells
                  .flatMap((c) =>
                    Array.from({ length: c.cells }, () => `<span class="sq-cell-sm ${c.key === 'stale' ? 'bg-warn' : 'bg-soft'}"></span>`),
                  )
                  .join('')}
              </div>
              <div class="legend caption">
                <span class="legend-item"><span class="sw sw-m" aria-hidden="true"></span>fresh</span>
                <span class="legend-item"><span class="sw sw-warn" aria-hidden="true"></span>stale</span>
              </div>
              <span class="caption">${esc(staleFiles > 0 ? `${staleFiles} of ${filesCount.toLocaleString()} files changed since the last build.` : `All ${filesCount.toLocaleString()} files are up to date.`)}</span>
            </section>`
          : ''
      }

      ${
        notesCount > 0
          ? `<section class="card">
              <div class="row-head">
                <span class="heading">Project memory</span>
                <span class="caption n">${notesCount} ${notesCount === 1 ? 'note' : 'notes'}</span>
              </div>
              ${
                memCells.length > 0
                  ? `<div class="sq-grid-14" role="img" aria-label="${esc(`${memValid} valid, ${memChanged} changed, ${memLost} lost memory notes.`)}">
                      ${memCells
                        .flatMap((c) => {
                          const cls = c.key === 'lost' ? 'bg-bad' : c.key === 'changed' ? 'bg-warn' : 'bg-hue';
                          return Array.from({ length: c.cells }, () => `<span class="dot-cell ${cls}"></span>`);
                        })
                        .join('')}
                    </div>
                    <div class="legend caption">
                      <span class="legend-item"><span class="sw sw-ok" aria-hidden="true"></span>still valid</span>
                      <span class="legend-item"><span class="sw sw-warn" aria-hidden="true"></span>changed</span>
                      <span class="legend-item"><span class="sw sw-bad" aria-hidden="true"></span>lost</span>
                    </div>`
                  : ''
              }
              <div class="row-mid">
                <span class="caption">${esc(
                  hasMemHealth
                    ? drifted > 0
                      ? `${memValid} anchored \u00B7 ${memChanged} changed${memLost > 0 ? ` \u00B7 ${memLost} lost` : ''} \u00B7 auto-checked by agent`
                      : `All ${notesCount} notes anchored.`
                    : kindMix.map(([k, v]) => `${k} ${v}`).join(' \u00B7 '),
                )}</span>
              </div>
            </section>`
          : ''
      }

      ${
        j.available
          ? `<section class="card">
              <div class="row-head">
                <span class="heading">Meaning search is learning</span>
              </div>
              ${
                langs.length > 0
                  ? `<div class="col-gap">
                      ${langs
                        .map(([lang, info]) => {
                          const el = info.eligible || 0;
                          const em = info.embedded || 0;
                          const p = el > 0 ? Math.round((100 * em) / el) : 0;
                          return `
                            <div class="lang-row">
                              <span class="label lang-name">${esc(langLabel(lang))}</span>
                              <div class="track track-lg" style="flex:1"><div class="bar-fill" style="width:${p}%"></div></div>
                              <span class="pct n lang-pct">${p}%</span>
                            </div>
                          `;
                        })
                        .join('')}
                    </div>`
                  : `<span class="caption">${(j.embedded ?? 0).toLocaleString()} / ${(j.eligible ?? 0).toLocaleString()} symbols embedded.</span>`
              }
            </section>`
          : `<section class="card">
              <div class="row-mid">
                <span class="heading">Meaning search</span>
                <span class="chip c-neutral">Not installed</span>
              </div>
              <span class="body" style="color:var(--ink-muted)">That's fine, it's optional. Everything else works without it. Install eg-judge if you'd like duplicate-code checks that understand meaning.</span>
            </section>`
      }

      ${renderCodeShapeCard(state.engineDeep?.arch)}
      ${renderReinventedCard(state.engineDeep?.reuse)}

      <section class="card">
        <div class="row-head">
          <span class="heading">Checkup</span>
        </div>
        ${chips.length > 0 ? `<div class="check-chips">${chips.map((c) => `<span class="chip ${c.cls}" title="${esc(`${c.cue} ${c.text}`)}"><span class="sr-only">${esc(c.cue)} </span>${esc(c.text)}</span>`).join('')}</div>` : ''}
        ${
          idx.exists !== false
            ? `<div class="pair">
                <div class="row-head">
                  <span class="label">Database</span>
                  <span class="caption n">${dbMb} MB of 50 MB</span>
                </div>
                <div class="track track-md"><div class="bar-fill" style="width:${dbPct}%"></div></div>
              </div>`
            : ''
        }
      </section>

      ${renderFooter(vm, meta)}
    `;
  }

  function renderCodeShapeCard(arch) {
    if (!arch) return '';
    const rows = [
      ['Cycles', arch.cycles || 0, 'bg-bad'],
      ['Hotspots', arch.hotspots || 0, 'bg-warn'],
      ['Hubs', arch.hubs || 0, 'seg-r'],
      ['Unstable', arch.unstable || 0, 'bg-mute'],
    ];
    const total = rows.reduce((s, r) => s + r[1], 0);
    if (total === 0 && !(arch.potential_cut_loc > 0)) return '';
    return `
      <section class="card">
        <div class="row-head">
          <span class="heading">Code shape</span>
          <span class="caption">1 square = 1 finding</span>
        </div>
        <div class="col-gap" style="gap:10px" role="img" aria-label="${esc(rows.map(([k, n]) => `${k} ${n}`).join(', '))}">
          ${rows
            .map(
              ([label, count, cls]) => `
            <div style="display:flex;align-items:center;gap:8px">
              <span class="label" style="width:70px;flex:none">${label}</span>
              <div class="sq-grid-12" style="flex:1">
                ${Array.from({ length: Math.min(12, count) }, () => `<span class="sq-cell-md ${cls}"></span>`).join('')}
              </div>
              <span class="pct n" style="width:20px;text-align:right;flex:none">${count}</span>
            </div>`,
            )
            .join('')}
        </div>
        ${
          arch.potential_cut_loc > 0
            ? `<span class="caption n">Could trim about ${arch.potential_cut_loc.toLocaleString()} lines across ${arch.slim_count || 0} slim candidates.</span>`
            : ''
        }
      </section>
    `;
  }

  function renderReinventedCard(reuse) {
    if (!reuse || !(reuse.found > 0)) return '';
    const found = reuse.found || 0;
    const sortedOut = Math.min(found, reuse.sorted_out || 0);
    const openCount = Math.max(0, found - sortedOut);
    const cells = scaleCounts(
      [
        { key: 'ok', count: sortedOut },
        { key: 'open', count: openCount },
      ],
      Math.min(12, found),
    );
    const top = reuse.top;
    return `
      <section class="card">
        <div class="row-head">
          <span class="heading">Reinvented code</span>
          <span class="caption n">${found} found \u00B7 ${sortedOut} sorted out</span>
        </div>
        <div class="sq-grid-12" role="img" aria-label="${esc(`${found} duplicate candidates found, ${sortedOut} sorted out.`)}">
          ${cells
            .flatMap((c) =>
              Array.from({ length: c.cells }, () => `<span class="sq-cell-md ${c.key === 'ok' ? 'bg-hue' : 'bg-warn'}"></span>`),
            )
            .join('')}
        </div>
        ${
          top
            ? (() => {
                const shortSym = (q) => {
                  const parts = String(q || '').split(/::|\./).filter(Boolean);
                  return parts.length > 2 ? parts.slice(-2).join('.') : String(q || '');
                };
                return `<div class="tile" style="gap:6px">
                  <span class="label" style="overflow-wrap:anywhere" title="${esc(`${top.symbol} looks like ${top.canonical}`)}">${esc(shortSym(top.symbol))} looks like ${esc(shortSym(top.canonical))}</span>
                  <div class="track track-md"><div class="bar-fill bg-warn" style="width:${Math.max(4, Math.min(100, Math.round(top.overlap_pct || 0)))}%"></div></div>
                  <span class="caption n">${Math.round(top.overlap_pct || 0)}% overlap \u00B7 about ${top.loc_saving || 0} lines could go</span>
                </div>`;
              })()
            : ''
        }
      </section>
    `;
  }

  window.EngramTabs = { renderEvidence, renderEngine };
})();
