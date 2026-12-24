import assert from 'node:assert/strict';
import { execFileSync, spawn } from 'node:child_process';
import { existsSync, mkdirSync, mkdtempSync, rmSync, writeFileSync } from 'node:fs';
import { createServer } from 'node:net';
import { homedir, tmpdir } from 'node:os';
import { dirname, join } from 'node:path';
import { test } from 'node:test';
import { fileURLToPath } from 'node:url';
import vm from 'node:vm';

// Inside a commit hook these point at the real repository, and `git init` would reconfigure it.
for (const key of Object.keys(process.env)) if (key.startsWith('GIT_')) delete process.env[key];

const __dirname = dirname(fileURLToPath(import.meta.url));
const LOADER = join(homedir(), '.gemini', 'antigravity', 'lib', 'node_modules', 'sidecar_sdk', 'register_loader.js');

function freePort() {
  return new Promise((resolve, reject) => {
    const srv = createServer();
    srv.listen(0, '127.0.0.1', () => {
      const addr = srv.address();
      srv.close((err) => (err ? reject(err) : resolve(addr.port)));
    });
  });
}

test('sidecar E2E serves Soft One Story UI, session/2 payload, and enforces buildToken', async (t) => {
  if (!existsSync(LOADER)) {
    t.skip('sidecar_sdk not installed');
    return;
  }

  const tmp = mkdtempSync(join(tmpdir(), 'eg-sidecar-e2e-'));
  const appData = join(tmp, 'app');
  const convId = '33333333-3333-4333-8333-333333333333';
  const scratch = join(appData, 'brain', convId, 'scratch', '.engram_sidebar');
  mkdirSync(scratch, { recursive: true });
  // A private repository and journal: the rendered page must not depend on this machine's own eg usage.
  const repoRoot = join(tmp, 'repo');
  const globalDir = join(tmp, 'global');
  mkdirSync(globalDir);
  mkdirSync(repoRoot);
  writeFileSync(join(repoRoot, 'a.py'), 'def sidecar_probe():\n    return 1\n');
  const egEnv = { ...process.env, ENGRAM_GLOBAL_DIR: globalDir, ENGRAM_AGENT: 'antigravity' };
  execFileSync('git', ['init', '-q', repoRoot]);
  for (const args of [['build'], ['search', 'sidecar_probe'], ['context', 'sidecar_probe', '--body']]) {
    execFileSync(process.env.ENGRAM_BIN || 'eg', ['--root', repoRoot, ...args], { env: egEnv, stdio: 'ignore' });
  }
  writeFileSync(join(scratch, 'meta.json'), JSON.stringify({ repo: repoRoot, startedAt: Math.floor(Date.now() / 1000) - 60 }));

  const port = await freePort();
  const uiToken = 'e2e-ui-token';
  const child = spawn(process.execPath, [`--import=file://${LOADER}`, join(__dirname, 'main.mjs')], {
    env: {
      ...process.env,
      ENGRAM_GLOBAL_DIR: globalDir,
      ANTIGRAVITY_LS_ADDRESS: '127.0.0.1:1',
      ANTIGRAVITY_CSRF_TOKEN: 'e2e-csrf',
      ANTIGRAVITY_SIDECAR_WEB_PORT: String(port),
      ANTIGRAVITY_SIDECAR_UI_TOKEN: uiToken,
      ANTIGRAVITY_CONVERSATION_ID: convId,
      ANTIGRAVITY_SIDECAR_APP_DATA_DIR: appData,
    },
    stdio: ['ignore', 'pipe', 'pipe'],
  });

  try {
    await new Promise((resolve, reject) => {
      const timer = setTimeout(() => reject(new Error('sidecar startup timeout')), 5000);
      let buf = '';
      child.stdout.on('data', (chunk) => {
        buf += chunk.toString();
        if (buf.includes(`listening on 127.0.0.1:${port}`)) {
          clearTimeout(timer);
          resolve();
        }
      });
      child.stderr.on('data', (chunk) => { buf += chunk.toString(); });
      child.on('exit', (code) => {
        clearTimeout(timer);
        reject(new Error(`sidecar exited early (${code}): ${buf}`));
      });
    });

    const base = `http://127.0.0.1:${port}`;
    const htmlRes = await fetch(`${base}/`);
    assert.equal(htmlRes.status, 200);
    assert.equal(htmlRes.headers.get('cache-control'), 'no-store');
    const html = await htmlRes.text();
    assert.match(html, /meta name="sidecar-build-token" content="[0-9a-f]{32}"/);
    assert.match(html, /\/styles\.css\?v=[0-9a-f]+/);
    assert.match(html, /\/app\.js\?v=[0-9a-f]+/);
    assert.doesNotMatch(html, /fonts\.googleapis\.com/);
    assert.match(html, /default-src 'none'; script-src 'self'; style-src 'self'; img-src 'self' data:; connect-src 'self'/);
    const tokenMatch = html.match(/meta name="sidecar-build-token" content="([0-9a-f]{32})"/);
    const buildToken = tokenMatch[1];

    const cssRes = await fetch(`${base}/styles.css`);
    assert.equal(cssRes.status, 200);
    assert.equal(cssRes.headers.get('cache-control'), 'no-store');
    const css = await cssRes.text();
    assert.match(css, /\.so-light/);
    assert.match(css, /\.so-dark/);
    assert.match(css, /#F2F2F3/);
    assert.match(css, /#21252B/);
    assert.match(css, /#50A14F/);
    assert.match(css, /#98C379/);
    assert.doesNotMatch(css, /\.capsule-bar/);
    assert.doesNotMatch(css, /\.grid-3/);
    assert.doesNotMatch(css, /\.hist-toggle/);
    assert.doesNotMatch(css, /Instrument Serif/);
    assert.doesNotMatch(css, /Geist Mono/);

    const viewsJs = await (await fetch(`${base}/app_views.js`)).text();
    const tabsJs = await (await fetch(`${base}/app_tabs.js`)).text();
    const jsRes = await fetch(`${base}/app.js`);
    assert.equal(jsRes.status, 200);
    const js = await jsRes.text();
    assert.match(viewsJs, /Engram saved you/);
    assert.match(viewsJs, /Your session/);
    assert.match(viewsJs, /Who earned the savings/);
    assert.match(tabsJs, /Engram vs the shell/);
    assert.match(tabsJs, /Rebuild index/);
    assert.doesNotMatch(tabsJs, /notes need a check/);
    assert.doesNotMatch(tabsJs, /copy-fix/);
    assert.doesNotMatch(viewsJs, /open bucket/);

    const sessRes = await fetch(`${base}/api/session?conversationId=${convId}&window=24h`);
    assert.equal(sessRes.status, 200);
    const sess = await sessRes.json();
    assert.equal(sess.ok, true);
    assert.ok(sess.vm);
    assert.ok(sess.vm.engine?.index);

    const deepRes = await fetch(`${base}/api/engine-deep?conversationId=${convId}`);
    assert.equal(deepRes.status, 200);
    const deep = await deepRes.json();
    assert.equal(typeof deep.ok, 'boolean');

    // Switch through all windows without force=1 and back to session
    for (const win of ['session', '1h', '24h', '7d', '30d', 'session']) {
      const r = await fetch(`${base}/api/session?conversationId=${convId}&window=${win}`);
      assert.equal(r.status, 200);
      const j = await r.json();
      assert.equal(j.ok, true);
      assert.equal(j.window, win);
    }

    const badTokenRes = await fetch(`${base}/api/build`, {
      method: 'POST',
      headers: { 'Content-Type': 'application/json', 'X-Sidecar-Token': uiToken, 'X-Engram-Build-Token': 'wrong' },
      body: JSON.stringify({ conversationId: convId, repo: repoRoot, buildToken: 'wrong' }),
    });
    assert.equal(badTokenRes.status, 403);

    const badRepoRes = await fetch(`${base}/api/build`, {
      method: 'POST',
      headers: { 'Content-Type': 'application/json', 'X-Sidecar-Token': uiToken, 'X-Engram-Build-Token': buildToken },
      body: JSON.stringify({ conversationId: convId, repo: '/tmp/wrong-repo', buildToken }),
    });
    assert.equal(badRepoRes.status, 400);

    // Execute patch_dom.js + app.js in a VM with a minimal DOM shim against the real /api/session payload
    const patchSrc = await (await fetch(`${base}/patch_dom.js`)).text();
    const noop = () => {};
    let clickHandler = null;
    const classes = new Set(['so-light']);
    const classList = {
      add: (...xs) => xs.forEach((x) => classes.add(x)),
      remove: (...xs) => xs.forEach((x) => classes.delete(x)),
      contains: (x) => classes.has(x),
    };
    const makeEl = () => {
      const attrs = {};
      const el = {
        style: {},
        dataset: {},
        children: [],
        firstElementChild: null,
        nextElementSibling: null,
        setAttribute: (k, v) => { attrs[k] = v; },
        getAttribute: (k) => attrs[k] || '',
        appendChild: noop,
        remove: noop,
        querySelector: () => null,
        addEventListener: (ev, fn) => { if (ev === 'click') clickHandler = fn; },
        insertBefore: (n) => {
          el.children.push(n);
          el.firstElementChild = el.children[0] || null;
        },
        innerHTML: '',
      };
      return el;
    };
    const fetchCalls = [];
    const appEl = makeEl();
    const ctx = {
      console,
      setTimeout: () => 0,
      clearTimeout: noop,
      URLSearchParams,
      Date,
      Math,
      Number,
      String,
      Array,
      Object,
      JSON,
      RegExp,
      Error,
      window: {
        scrollY: 0,
        scrollTo: noop,
        matchMedia: () => ({ matches: true }),
        sidecar: {
          conversationId: convId,
          fetch: async (path) => {
            fetchCalls.push(path);
            return { ok: true, json: async () => sess };
          },
        },
      },
      document: {
        visibilityState: 'visible',
        documentElement: {
          dataset: {},
          classList,
          appendChild: noop,
          getBoundingClientRect: () => ({ width: 380, height: 800 }),
        },
        getElementById: () => appEl,
        createElement: makeEl,
        querySelector: () => null,
        addEventListener: noop,
      },
      getComputedStyle: () => ({ color: 'rgb(33, 37, 43)' }),
      MutationObserver: class { observe() {} },
      navigator: {},
      location: { search: '' },
    };
    vm.createContext(ctx);
    vm.runInContext(patchSrc, ctx);
    vm.runInContext(viewsJs, ctx);
    vm.runInContext(tabsJs, ctx);
    vm.runInContext(js, ctx);
    await new Promise((r) => setTimeout(r, 40));

    const renderedOverview = appEl.children.map((c) => c.innerHTML).join('');
    assert.match(renderedOverview, />ngram</);
    assert.match(renderedOverview, /Engram saved you/);
    assert.match(renderedOverview, /role="tabpanel"/);

    // Switch through Evidence, Engine, Tools tabs in the VM
    for (const tab of ['evidence', 'engine', 'tools']) {
      clickHandler({ target: { closest: () => ({ dataset: { tab } }) } });
    }
    const renderedTools = appEl.children.map((c) => c.innerHTML).join('');
    assert.match(renderedTools, /id="panel-tools"/);

    // Expand a tool row if present in the live session payload
    if (sess.vm.tools.length > 0) {
      const firstTool = sess.vm.tools[0].name;
      clickHandler({ target: { closest: () => ({ dataset: { tool: firstTool } }) } });
      const expanded = appEl.children.map((c) => c.innerHTML).join('');
      assert.match(expanded, /aria-expanded="true"/);
    }

    // Theme toggle flips between One Dark Pro and One Light
    const beforeDark = classes.has('so-dark');
    clickHandler({ target: { closest: () => ({ dataset: { act: 'toggle-theme' } }) } });
    assert.equal(classes.has('so-dark'), !beforeDark);

    // Window switch in VM must not send force=1 and must immediately mark the clicked window aria-pressed="true"
    fetchCalls.length = 0;
    clickHandler({ target: { closest: () => ({ dataset: { win: '7d' } }) } });
    const renderedWin = appEl.children.map((c) => c.innerHTML).join('');
    assert.match(renderedWin, /aria-pressed="true" data-win="7d"/);
    assert.equal(fetchCalls.length, 1);
    assert.doesNotMatch(fetchCalls[0], /force=1/);
    assert.match(fetchCalls[0], /window=7d/);
  } finally {
    child.kill('SIGTERM');
    rmSync(tmp, { recursive: true, force: true });
  }
});
