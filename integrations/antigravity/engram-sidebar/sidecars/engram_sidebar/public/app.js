(() => {
  const POLL_LIVE_MS = 400;
  const POLL_ACTIVE_MS = 1500;
  const POLL_HIDDEN_MS = 60000;
  const TAB_ORDER = ['overview', 'evidence', 'engine', 'tools'];

  const {
    esc,
    renderHeader,
    renderTabs,
    renderWindowPills,
    renderInflightNotice,
    renderSystemState,
    renderOverview,
    renderTools,
  } = window.EngramViews;
  const { renderEvidence, renderEngine } = window.EngramTabs;

  function loadThemeOverride() {
    try {
      const v = window.localStorage?.getItem('engram-sidebar-theme');
      return v === 'light' || v === 'dark' ? v : null;
    } catch {
      return null;
    }
  }

  function saveThemeOverride(v) {
    try {
      window.localStorage?.setItem('engram-sidebar-theme', v);
    } catch {
      // Ignore storage errors in sandboxed webviews.
    }
  }

  const state = {
    tab: 'overview',
    win: 'session',
    selectedTool: '',
    theme: 'light',
    themeOverride: loadThemeOverride(),
    etag: '',
    payload: null,
    pollError: '',
    windowCache: new Map(),
    reqSeq: 0,
    pollTimer: null,
    inFlight: false,
    buildStatus: 'idle', // 'idle' | 'running' | 'error'
    buildMsg: '',
    engineDeep: null,
    engineDeepRepo: '',
    engineDeepInFlight: false,
  };

  const root = document.getElementById('app');

  function applyTheme(theme) {
    state.theme = theme;
    const html = document.documentElement;
    if (html.dataset) html.dataset.theme = theme;
    if (html.classList) {
      html.classList.remove('so-light', 'so-dark');
      html.classList.add(theme === 'dark' ? 'so-dark' : 'so-light');
    }
  }

  function detectHostTheme() {
    const probe = document.createElement('span');
    probe.style.cssText = 'position:absolute;visibility:hidden;color:var(--background, #F2F2F3)';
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
    return theme;
  }

  function syncScheme() {
    applyTheme(state.themeOverride || detectHostTheme());
  }

  syncScheme();
  new MutationObserver(() => {
    if (!state.themeOverride) {
      const prev = state.theme;
      syncScheme();
      if (state.theme !== prev) render();
    }
  }).observe(document.documentElement, {
    attributes: true,
    attributeFilter: ['style'],
  });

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
            <section class="hero hero-bad">
              <span class="eyebrow" style="color:var(--danger-ink)" title="x Error"><span class="sr-only">x </span>Couldn't read engram's data</span>
              <span class="body">${esc(p.error || "The ledger file can't be opened, or the helper didn't answer. Your code is untouched.")}</span>
              <div><button type="button" class="btn btn-bad" data-act="refresh">Try again</button></div>
            </section>
          `,
        },
      ]);
      window.scrollTo(0, scrollY);
      return;
    }

    const vm = p.vm;
    const meta = p.meta || null;
    const alertBanner = state.pollError
      ? `<div class="card notice-card" role="alert"><span class="caption" style="color:var(--danger-ink)">${esc(state.pollError)}</span></div>`
      : '';
    if (vm.kind !== 'ready' && state.tab !== 'engine') {
      const panelHtml = `<div role="tabpanel" id="panel-${state.tab}" aria-labelledby="tab-${state.tab}" style="display:flex;flex-direction:column;gap:14px">${renderSystemState(vm, meta, state)}</div>`;
      patch(root, [
        { key: 'header', html: renderHeader(vm, state) },
        { key: 'tabs', html: renderTabs(state) },
        { key: 'win', html: renderWindowPills(state) },
        ...(alertBanner ? [{ key: 'alert', html: alertBanner }] : []),
        { key: `body-${vm.kind}`, html: panelHtml },
      ]);
      window.scrollTo(0, scrollY);
      return;
    }

    const body =
      state.tab === 'evidence'
        ? renderEvidence(vm, meta, state)
        : state.tab === 'engine'
          ? renderEngine(vm, meta, state)
          : state.tab === 'tools'
            ? renderTools(vm, meta, state)
            : renderOverview(vm, meta, state);

    patch(root, [
      { key: 'header', html: renderHeader(vm, state) },
      { key: 'tabs', html: renderTabs(state) },
      { key: 'win', html: renderWindowPills(state) },
      ...(alertBanner ? [{ key: 'alert', html: alertBanner }] : []),
      { key: 'notice', html: renderInflightNotice(vm, state) },
      { key: `body-${state.tab}`, html: `<div role="tabpanel" id="panel-${state.tab}" aria-labelledby="tab-${state.tab}" style="display:flex;flex-direction:column;gap:14px">${body}</div>` },
    ]);
    window.scrollTo(0, scrollY);
  }

  async function poll({ force = false, immediate = false, background = false } = {}) {
    if (state.inFlight && !force && !immediate) return;
    const seq = ++state.reqSeq;
    const reqWin = state.win;
    state.inFlight = true;
    try {
      const conv = encodeURIComponent(currentConv());
      const win = encodeURIComponent(reqWin);
      const etag = force ? '' : encodeURIComponent(state.etag);
      const token = force ? sidecarBuildToken() : '';
      const path = `/api/session?conversationId=${conv}&window=${win}&etag=${etag}${force ? `&force=1&buildToken=${encodeURIComponent(token)}` : ''}`;
      const headers = {};
      if (background) headers['X-Sidecar-Background-Poll'] = '1';
      if (force) headers['X-Engram-Build-Token'] = token;
      const res = await sidecarFetch(path, {
        method: 'GET',
        headers,
      });
      if (!res.ok) throw new Error(`HTTP ${res.status}`);
      const data = await res.json();
      if (seq !== state.reqSeq || state.win !== reqWin) return;
      state.pollError = '';
      if (data.etag) state.etag = data.etag;
      if (!data.unchanged) {
        if (data.ok) state.windowCache.set(reqWin, data);
        state.payload = data;
        render();
      }
    } catch (err) {
      if (seq !== state.reqSeq || state.win !== reqWin) return;
      state.etag = '';
      const msg = err?.message || 'Failed to contact sidecar';
      if (background && state.payload?.ok) {
        state.pollError = msg;
      } else {
        state.pollError = '';
        state.payload = { ok: false, error: msg, vm: null };
      }
      render();
    } finally {
      if (seq === state.reqSeq) state.inFlight = false;
    }
  }

  async function loadEngineDeep({ force = false } = {}) {
    const repo = state.payload?.meta?.repo || '';
    if (!repo || state.engineDeepInFlight) return;
    if (!force && state.engineDeep && state.engineDeepRepo === repo) return;
    state.engineDeepInFlight = true;
    try {
      const conv = encodeURIComponent(currentConv());
      const token = force ? sidecarBuildToken() : '';
      const headers = force ? { 'X-Engram-Build-Token': token } : {};
      const res = await sidecarFetch(`/api/engine-deep?conversationId=${conv}${force ? `&force=1&buildToken=${encodeURIComponent(token)}` : ''}`, {
        method: 'GET',
        headers,
      });
      if (!res.ok) return;
      const data = await res.json();
      if (data.ok) {
        state.engineDeep = { arch: data.arch ?? null, reuse: data.reuse ?? null };
        state.engineDeepRepo = data.repo || repo;
        if (state.tab === 'engine') render();
      }
    } catch {
      // Optional deep cards fail closed by staying hidden.
    } finally {
      state.engineDeepInFlight = false;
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
      if (state.tab === 'engine') void loadEngineDeep();
      return;
    }
    if (btn.dataset.win) {
      if (btn.dataset.win === state.win) return;
      state.win = btn.dataset.win;
      const cached = state.windowCache.get(state.win);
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
      state.engineDeep = null;
      state.engineDeepRepo = '';
      void poll({ force: true }).then(() => {
        if (state.tab === 'engine') void loadEngineDeep({ force: true });
        scheduleNext();
      });
    } else if (act === 'toggle-theme') {
      const next = state.theme === 'dark' ? 'light' : 'dark';
      state.themeOverride = next;
      saveThemeOverride(next);
      applyTheme(next);
      render();
    } else if (act === 'jump-attention') {
      state.tab = 'engine';
      render();
      void loadEngineDeep();
    } else if (act === 'tab-evidence') {
      state.tab = 'evidence';
      render();
    } else if (act === 'rebuild-index') {
      const repo = state.payload?.meta?.repo || '';
      if (!repo || state.buildStatus === 'running') return;
      state.buildStatus = 'running';
      state.buildMsg = '';
      render();
      void sidecarFetch('/api/build', {
        method: 'POST',
        headers: {
          'Content-Type': 'application/json',
          'X-Engram-Build-Token': sidecarBuildToken(),
        },
        body: JSON.stringify({ conversationId: currentConv(), repo, buildToken: sidecarBuildToken() }),
      })
        .then((r) => r.json())
        .then((res) => {
          state.buildStatus = res.ok ? 'idle' : 'error';
          state.buildMsg = res.ok ? '' : res.error || 'build failed';
          state.windowCache.clear();
          state.etag = '';
          state.engineDeep = null;
          state.engineDeepRepo = '';
          void poll({ force: true }).then(() => {
            if (state.tab === 'engine') void loadEngineDeep({ force: true });
            scheduleNext();
          });
        })
        .catch((err) => {
          state.buildStatus = 'error';
          state.buildMsg = err?.message || 'build failed';
          render();
        });
    }
  });

  root.addEventListener('keydown', (ev) => {
    const tabBtn = ev.target.closest?.('[role="tab"][data-tab]');
    if (!tabBtn) return;
    const idx = TAB_ORDER.indexOf(tabBtn.dataset.tab);
    if (idx < 0) return;
    let nextIdx = -1;
    if (ev.key === 'ArrowRight') nextIdx = (idx + 1) % TAB_ORDER.length;
    else if (ev.key === 'ArrowLeft') nextIdx = (idx - 1 + TAB_ORDER.length) % TAB_ORDER.length;
    else if (ev.key === 'Home') nextIdx = 0;
    else if (ev.key === 'End') nextIdx = TAB_ORDER.length - 1;
    if (nextIdx < 0) return;
    ev.preventDefault();
    state.tab = TAB_ORDER[nextIdx];
    render();
    if (state.tab === 'engine') void loadEngineDeep();
    const target = root.querySelector?.(`[data-tab="${state.tab}"]`);
    target?.focus?.();
  });

  document.addEventListener('visibilitychange', () => {
    if (isPaneVisible()) void poll({ force: false });
  });

  void poll({ immediate: true }).then(scheduleNext);
})();
