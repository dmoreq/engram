(() => {
  'use strict';

  const TAB_KEYS = ['overview', 'reuse', 'memories'];
  let activeTab = 'overview';
  let repoFilter = '';
  let cached = { summary: null, reuse: null, memories: null };
  let timerId = null;

  const $ = (id) => document.getElementById(id);

  function esc(v) {
    return String(v ?? '')
      .replace(/&/g, '&amp;')
      .replace(/</g, '&lt;')
      .replace(/>/g, '&gt;')
      .replace(/"/g, '&quot;');
  }

  function fmtNum(n) {
    return Number(n || 0).toLocaleString('en-US');
  }

  function fmtPct(v) {
    return v === null || v === undefined ? '-' : Number(v).toFixed(1) + '%';
  }

  function fmtMs(v) {
    return v === null || v === undefined ? '-' : Number(v).toFixed(1);
  }

  function kpiCard(label, val, sub) {
    return (
      '<div class="kpi">' +
      '<div class="kpi-label">' + esc(label) + '</div>' +
      '<div class="kpi-val">' + esc(val) + '</div>' +
      (sub ? '<div class="kpi-sub">' + esc(sub) + '</div>' : '') +
      '</div>'
    );
  }

  function showError(msg) {
    const el = $('error-banner');
    if (!msg) {
      el.classList.add('hidden');
      el.textContent = '';
    } else {
      el.classList.remove('hidden');
      el.textContent = msg;
    }
  }

  function switchTab(tab) {
    if (!TAB_KEYS.includes(tab)) return;
    activeTab = tab;
    document.querySelectorAll('.tab').forEach((btn) => {
      const on = btn.dataset.tab === tab;
      btn.classList.toggle('active', on);
      btn.setAttribute('aria-selected', on ? 'true' : 'false');
    });
    TAB_KEYS.forEach((k) => {
      $('tab-' + k).classList.toggle('hidden', k !== tab);
    });
  }

  function syncRepoSelect(summary) {
    const sel = $('repo-filter');
    const repos = summary && summary.repo_aggs ? Object.entries(summary.repo_aggs) : [];
    const cur = sel.value;
    let html = '<option value="">All repositories</option>';
    repos.forEach(([key, r]) => {
      html += '<option value="' + esc(key) + '">' + esc(r.display || key) + '</option>';
    });
    sel.innerHTML = html;
    if (cur && repos.some(([k]) => k === cur)) {
      sel.value = cur;
      repoFilter = cur;
    } else {
      sel.value = '';
      repoFilter = '';
    }
  }

  function renderOverview(s) {
    if (!s) return;
    $('window-badge').textContent = s.window || 'retained_journal';
    const dollars = Number(s.saved_dollars || 0).toFixed(2);
    $('overview-kpis').innerHTML = [
      kpiCard('Total Calls', fmtNum(s.total_calls), 'err ' + fmtNum(s.error_count)),
      kpiCard('Reliability', fmtPct(s.reliability_pct), 'graph ' + fmtPct(s.graph_reliability_pct)),
      kpiCard('Latency p50 / p95', fmtMs(s.p50_ms) + ' / ' + fmtMs(s.p95_ms) + ' ms', 'avg ' + fmtMs(s.avg_ms) + ' ms'),
      kpiCard('Est. Saved Tokens', fmtNum(s.saved_tokens), '~$' + dollars + ' list'),
      kpiCard('Session Recall', fmtPct(s.session_recall_pct), fmtNum(s.memory_session_count) + '/' + fmtNum(s.session_count) + ' sessions'),
    ].join('');

    const tools = Object.entries(s.tool_aggs || {}).sort((a, b) => b[1].calls - a[1].calls);
    $('tools-body').innerHTML = tools.length
      ? tools.map(([name, t]) =>
          '<tr><td class="mono">' + esc(name) + '</td><td>' + fmtNum(t.calls) + '</td><td>' + fmtNum(t.errors) +
          '</td><td class="mono">' + fmtMs(t.p50) + '</td><td class="mono">' + fmtMs(t.p95) +
          '</td><td>' + fmtNum(t.saved_tokens) + '</td></tr>'
        ).join('')
      : '<tr><td colspan="6" class="muted">No tool calls recorded</td></tr>';

    const repos = Object.entries(s.repo_aggs || {})
      .filter(([k]) => !repoFilter || k === repoFilter)
      .sort((a, b) => b[1].calls - a[1].calls);
    $('repos-body').innerHTML = repos.length
      ? repos.map(([, r]) =>
          '<tr><td>' + esc(r.display) + '</td><td>' + fmtNum(r.calls) + '</td><td>' + fmtPct(r.reliability_pct) +
          '</td><td>' + fmtPct(r.search_hit_rate_pct) + '</td><td>' + fmtPct(r.memory_read_hit_rate_pct) +
          '</td><td>' + fmtNum(r.saved_tokens) + '</td></tr>'
        ).join('')
      : '<tr><td colspan="6" class="muted">No repositories recorded</td></tr>';

    const agents = Object.entries(s.agent_aggs || {}).sort((a, b) => b[1].calls - a[1].calls);
    $('agents-body').innerHTML = agents.length
      ? agents.map(([name, a]) =>
          '<tr><td>' + esc(name) + '</td><td>' + fmtNum(a.calls) + '</td><td>' + fmtNum(a.errors) +
          '</td><td>' + fmtPct(a.reliability_pct) + '</td><td>' + fmtNum(a.saved_tokens) + '</td></tr>'
        ).join('')
      : '<tr><td colspan="5" class="muted">No agents recorded</td></tr>';

    const recent = (s.graph_recent_queries || [])
      .filter((q) => !repoFilter || q.repo === repoFilter)
      .slice(0, 15);
    $('recent-body').innerHTML = recent.length
      ? recent.map((q) => {
          const ok = q.exit_code === 0;
          return '<tr><td class="mono">' + esc(q.tool) + '</td><td>' + esc(q.repo_display || q.repo_name) +
            '</td><td>' + fmtNum(q.shown) + '</td><td class="mono">' + fmtMs(q.latency_ms) +
            '</td><td><span class="badge ' + (ok ? 'ok' : 'err') + '">' + (ok ? 'ok' : 'exit ' + q.exit_code) + '</span></td></tr>';
        }).join('')
      : '<tr><td colspan="5" class="muted">No recent graph queries</td></tr>';
  }

  function renderReuse(r) {
    if (!r) return;
    const sum = r.summary || {};
    const cands = (r.candidates || []).filter((c) => !repoFilter || c.repo_path === repoFilter);
    $('reuse-kpis').innerHTML = [
      kpiCard('Candidates', fmtNum(cands.length), 'scanned repos ' + fmtNum(sum.repos_scanned)),
      kpiCard('High Confidence', fmtNum(sum.high_confidence), ''),
      kpiCard('Medium Confidence', fmtNum(sum.medium_confidence), ''),
      kpiCard('Degraded', sum.degraded ? 'yes' : 'no', (sum.errors || []).length + ' errors'),
    ].join('');

    $('reuse-body').innerHTML = cands.length
      ? cands.slice(0, 100).map((c) =>
          '<tr><td><span class="badge ' + (c.confidence === 'high' ? 'err' : 'warn') + '">' + esc(c.confidence) +
          '</span></td><td class="mono">' + esc(c.kind) + '</td><td class="mono">' + esc(c.symbol) +
          '</td><td class="mono">' + esc(c.canonical) + '</td><td>' + esc(c.repo) +
          '</td><td>' + fmtNum(c.surfaced_count) + '</td></tr>'
        ).join('')
      : '<tr><td colspan="6" class="muted">No duplicate candidates</td></tr>';

    const pre = (r.prewrite_searches || []).filter((p) => !repoFilter || p.repo === repoFilter).slice(0, 20);
    $('prewrite-body').innerHTML = pre.length
      ? pre.map((p) =>
          '<tr><td class="mono">' + esc(p.query) + '</td><td>' + esc(p.repo_name) +
          '</td><td>' + fmtNum(p.shown) + '</td><td class="mono">' + fmtMs(p.latency_ms) + '</td></tr>'
        ).join('')
      : '<tr><td colspan="4" class="muted">No pre-write searches</td></tr>';
  }

  function renderMemories(m) {
    if (!m) return;
    const filter = ($('mem-search').value || '').trim().toLowerCase();
    const notes = (m.notes || []).filter((n) => {
      if (repoFilter && n.store !== repoFilter && n.store_id !== repoFilter) return false;
      if (!filter) return true;
      return [n.key, n.kind, n.body, n.tags, (n.refs || []).join(' ')].some(
        (f) => String(f || '').toLowerCase().includes(filter)
      );
    });
    const stale = notes.filter((n) => n.ref_status === 'broken').length;
    $('mem-kpis').innerHTML = [
      kpiCard('Notes Shown', fmtNum(notes.length), 'total ' + fmtNum((m.notes || []).length)),
      kpiCard('Broken Refs', fmtNum(stale), ''),
      kpiCard('Degraded', m.degraded ? 'yes' : 'no', (m.errors || []).length + ' errors'),
    ].join('');

    $('mem-list').innerHTML = notes.length
      ? notes.slice(0, 150).map((n) => {
          const refBadge = n.ref_status === 'broken' ? '<span class="badge err">stale-ref</span>'
            : n.ref_status === 'valid' ? '<span class="badge ok">valid-ref</span>' : '';
          return '<div class="mem-item"><div class="mem-head">' +
            '<strong>' + esc(n.key) + '</strong>' +
            '<span class="badge">' + esc(n.kind) + '</span>' +
            '<span class="badge">' + esc(n.scope) + '</span>' +
            refBadge +
            '<span class="muted">' + esc(n.store) + ' r' + esc(n.rev) + '</span>' +
            '</div><div class="mem-body">' + esc(n.body) + '</div>' +
            '<div class="mem-meta">refs: ' + esc((n.refs || []).join(', ') || '-') +
            ' | tags: ' + esc((n.tags || []).join(' ') || '-') +
            ' | recalls: ' + fmtNum(n.recall_count) + '</div></div>';
        }).join('')
      : '<div class="muted">No matching memory notes</div>';
  }

  async function refreshAll() {
    $('status-text').textContent = 'refreshing...';
    try {
      const [sRes, rRes, mRes] = await Promise.all([
        fetch('/api/summary'),
        fetch('/api/reuse'),
        fetch('/api/memories'),
      ]);
      if (!sRes.ok || !rRes.ok || !mRes.ok) {
        throw new Error('API error: ' + sRes.status + '/' + rRes.status + '/' + mRes.status);
      }
      cached.summary = await sRes.json();
      cached.reuse = await rRes.json();
      cached.memories = await mRes.json();
      showError('');
      syncRepoSelect(cached.summary);
      renderOverview(cached.summary);
      renderReuse(cached.reuse);
      renderMemories(cached.memories);
      $('status-text').textContent = 'updated ' + new Date().toLocaleTimeString();
    } catch (err) {
      showError(err.message || 'Failed to fetch dashboard data');
      $('status-text').textContent = 'error';
    }
  }

  function resetTimer() {
    if (timerId) clearInterval(timerId);
    timerId = $('auto-refresh').checked ? setInterval(refreshAll, 5000) : null;
  }

  document.querySelectorAll('.tab').forEach((btn) => {
    btn.addEventListener('click', () => switchTab(btn.dataset.tab));
  });
  $('repo-filter').addEventListener('change', (e) => {
    repoFilter = e.target.value;
    renderOverview(cached.summary);
    renderReuse(cached.reuse);
    renderMemories(cached.memories);
  });
  $('mem-search').addEventListener('input', () => renderMemories(cached.memories));
  $('refresh-btn').addEventListener('click', refreshAll);
  $('auto-refresh').addEventListener('change', resetTimer);
  $('theme-btn').addEventListener('click', () => {
    const next = document.documentElement.getAttribute('data-theme') === 'dark' ? 'light' : 'dark';
    document.documentElement.setAttribute('data-theme', next);
    localStorage.setItem('eg-theme', next);
  });

  const savedTheme = localStorage.getItem('eg-theme');
  if (savedTheme) document.documentElement.setAttribute('data-theme', savedTheme);
  refreshAll();
  resetTimer();
})();
