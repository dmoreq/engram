(() => {
  const POLL_LIVE_MS = 400;
  const POLL_ACTIVE_MS = 1500;
  const POLL_HIDDEN_MS = 60000;

  const {
    esc,
    formatAgeLine,
    renderHeader,
    renderLiveStrip,
    renderCapsule,
    renderTabs,
    renderMetaAndWindow,
    renderFooter,
    renderOverview,
    renderTools,
  } = window.EngramViews;
  const { renderEvidence, renderEngine } = window.EngramTabs;

  const state = {
    tab: 'overview',
    win: 'session',
    subagents: 'all',
    activityMode: 'calls', // 'calls' | 'saved'
    selectedTool: '',
    capsule: 'hidden', // 'hidden' | 'values' | 'rings'
    etag: '',
    payload: null,
    windowCache: new Map(),
    reqSeq: 0,
    pollTimer: null,
    inFlight: false,
    buildStatus: 'idle', // 'idle' | 'running' | 'error'
    buildMsg: '',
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
      theme = 0.2126 * r + 0.7152 * g + 0.0722 * b < 0.5 ? 'dark' : 'light';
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

  function sidecarBuildToken() {
    return document.querySelector('meta[name="sidecar-build-token"]')?.getAttribute('content') || '';
  }

  function isPaneVisible() {
    if (document.visibilityState === 'hidden') return false;
    const rect = document.documentElement.getBoundingClientRect();
    return rect.width > 0 && rect.height > 0;
  }

  function render() {
    const scrollY = window.scrollY;
    const p = state.payload;
    if (!p) return;

    const patch =
      typeof window.patchSections === 'function'
        ? window.patchSections
        : (el, secs) => {
            el.innerHTML = secs.map((s) => `<div data-key="${s.key}">${s.html}</div>`).join('');
          };

    if (!p.ok || !p.vm) {
      patch(root, [
        { key: 'header', html: renderHeader(null, state) },
        {
          key: 'body-error',
          html: `
            <div class="card" style="box-shadow:inset 0 0 0 1px var(--bad)">
              <span class="mono" style="font-size:12.5px;color:var(--bad)">couldn’t read engram data</span>
              <span class="sub">${esc(p.error || 'The ledger file is unreadable or eg did not answer.')}</span>
              <div><button type="button" class="act" style="text-decoration:underline" data-act="refresh">retry</button></div>
            </div>
          `,
        },
      ]);
      window.scrollTo(0, scrollY);
      return;
    }

    const vm = p.vm;
    const meta = p.meta || null;
    if (vm.kind !== 'ready') {
      const hasInflight = Array.isArray(vm.pending) && vm.pending.length > 0;
      const stateHtml = hasInflight
        ? `<div class="card">
            <div class="row-center"><span class="dot"></span><span class="mono" style="font-size:12.5px">${esc(vm.pending[0].k)} running</span><span class="mono n sub" style="margin-left:auto;font-size:12px">${Math.max(0, (Date.now() - (vm.pending[0].startedMs || Date.now())) / 1000).toFixed(1)}s</span></div>
            <div class="track"><div class="track-fill" style="width:38%"></div></div>
            <span class="sub">First call is still in flight. Totals will fill in when it returns.</span>
          </div>`
        : vm.kind === 'waiting'
          ? `<div class="card"><span class="mono sub" style="font-size:12.5px">&gt; waiting for first call_</span><span class="sub">Ask the agent to search or analyse code. Numbers appear after the first engram call.</span></div>`
          : `<div class="card" style="gap:0;padding-top:12px;padding-bottom:6px">
              <span class="sub" style="padding-bottom:8px">This chat is working outside the current repo.${Array.isArray(vm.elsewhereRepos) && vm.elsewhereRepos.length > 0 ? ` Calls logged in: ${esc(vm.elsewhereRepos.join(', '))}.` : ' Calls exist in other repositories:'}</span>
              <div class="elsewhere-row"><span class="mono trunc" style="font-size:12px">No calls in this repository yet</span><span class="mono n sub" style="font-size:11px">0 calls</span></div>
            </div>`;

      patch(root, [
        { key: 'header', html: renderHeader(vm, state) },
        { key: 'strip', html: renderLiveStrip(vm, state) },
        { key: 'capsule', html: renderCapsule(vm, state) },
        { key: 'win', html: renderMetaAndWindow(vm, meta, state) },
        { key: `body-${vm.kind}`, html: `${stateHtml}${renderFooter(vm, meta)}` },
      ]);
      window.scrollTo(0, scrollY);
      return;
    }

    const body =
      state.tab === 'evidence'
        ? renderEvidence(vm, meta)
        : state.tab === 'engine'
          ? renderEngine(vm, meta, state)
          : state.tab === 'tools'
            ? renderTools(vm, meta, state)
            : renderOverview(vm, meta, state);

    patch(root, [
      { key: 'header', html: renderHeader(vm, state) },
      { key: 'strip', html: renderLiveStrip(vm, state) },
      { key: 'capsule', html: renderCapsule(vm, state) },
      { key: 'tabs', html: renderTabs(vm, state) },
      { key: 'win', html: renderMetaAndWindow(vm, meta, state) },
      { key: `body-${state.tab}`, html: body },
    ]);
    window.scrollTo(0, scrollY);
  }

  async function poll({ force = false, immediate = false, background = false } = {}) {
    if (state.inFlight && !force && !immediate) return;
    const seq = ++state.reqSeq;
    const reqWin = state.win;
    const reqSub = state.subagents;
    state.inFlight = true;
    try {
      const conv = encodeURIComponent(currentConv());
      const win = encodeURIComponent(reqWin);
      const etag = force ? '' : encodeURIComponent(state.etag);
      const sub = encodeURIComponent(reqSub);
      const path = `/api/session?conversationId=${conv}&window=${win}&subagents=${sub}&etag=${etag}${force ? '&force=1' : ''}`;
      const res = await sidecarFetch(path, {
        method: 'GET',
        headers: background ? { 'X-Sidecar-Background-Poll': '1' } : {},
      });
      if (!res.ok) throw new Error(`HTTP ${res.status}`);
      const data = await res.json();
      if (seq !== state.reqSeq || state.win !== reqWin || state.subagents !== reqSub) return;
      if (data.etag) state.etag = data.etag;
      if (data.unchanged) {
        updateAgeOnly(data.generatedAt);
      } else {
        if (data.ok) state.windowCache.set(`${reqWin}\0${reqSub}`, data);
        state.payload = data;
        render();
      }
    } catch (err) {
      if (seq !== state.reqSeq || state.win !== reqWin || state.subagents !== reqSub) return;
      state.payload = { ok: false, error: err?.message || 'Failed to contact sidecar', vm: null };
      render();
    } finally {
      if (seq === state.reqSeq) state.inFlight = false;
    }
  }

  function scheduleNext() {
    if (state.pollTimer) clearTimeout(state.pollTimer);
    const hasPending = (state.payload?.vm?.pending?.length ?? 0) > 0 || state.buildStatus === 'running';
    const delay = !isPaneVisible() ? POLL_HIDDEN_MS : hasPending ? POLL_LIVE_MS : POLL_ACTIVE_MS;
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
      if (btn.dataset.win === state.win) return;
      state.win = btn.dataset.win;
      const cached = state.windowCache.get(`${state.win}\0${state.subagents}`);
      if (cached) {
        state.payload = cached;
        state.etag = cached.etag || '';
      } else {
        state.etag = '';
      }
      render();
      void poll({ immediate: true }).then(scheduleNext);
      return;
    }
    if (btn.dataset.tool) {
      const name = btn.dataset.tool;
      state.selectedTool = state.selectedTool === name ? '' : name;
      render();
      return;
    }
    const act = btn.dataset.act;
    if (act === 'refresh') {
      state.windowCache.clear();
      state.etag = '';
      void poll({ force: true }).then(scheduleNext);
    } else if (act === 'toggle-capsule') {
      state.capsule = state.capsule === 'hidden' ? 'values' : 'hidden';
      render();
    } else if (act === 'cycle-capsule') {
      state.capsule = state.capsule === 'values' ? 'rings' : 'values';
      render();
    } else if (act === 'hist-mode') {
      state.activityMode = btn.dataset.mode === 'saved' ? 'saved' : 'calls';
      render();
    } else if (act === 'toggle-subagents') {
      state.subagents = state.subagents === 'all' ? 'parent' : 'all';
      const cached = state.windowCache.get(`${state.win}\0${state.subagents}`);
      if (cached) {
        state.payload = cached;
        state.etag = cached.etag || '';
      } else {
        state.etag = '';
      }
      render();
      void poll({ immediate: true }).then(scheduleNext);
    } else if (act === 'rebuild-index') {
      const repo = state.payload?.meta?.repo || '';
      if (!repo || state.buildStatus === 'running') return;
      state.buildStatus = 'running';
      state.buildMsg = '';
      render();
      void sidecarFetch('/api/build', {
        method: 'POST',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify({ conversationId: currentConv(), repo, buildToken: sidecarBuildToken() }),
      })
        .then((r) => r.json())
        .then((res) => {
          state.buildStatus = res.ok ? 'idle' : 'error';
          state.buildMsg = res.ok ? '' : res.error || 'build failed';
          state.windowCache.clear();
          state.etag = '';
          void poll({ force: true }).then(scheduleNext);
        })
        .catch((err) => {
          state.buildStatus = 'error';
          state.buildMsg = err?.message || 'build failed';
          render();
        });
    }
  });

  document.addEventListener('visibilitychange', () => {
    if (isPaneVisible()) void poll({ force: false });
  });

  void poll({ immediate: true }).then(scheduleNext);
})();
