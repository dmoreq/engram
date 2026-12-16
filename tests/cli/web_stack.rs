//! Integration: a vanilla-JS web-game mini repo (HTML, CSS, SVG, JS, JSON,
//! Playwright, Python) builds cleanly, wires cross-language edges, and keeps
//! the reuse detector away from markup symbols.

use super::common::*;

const INDEX_HTML: &str = "<!DOCTYPE html>
<html>
<head>
  <link rel=\"stylesheet\" href=\"./styles.css\">
  <script type=\"module\" src=\"./src/main.js\"></script>
</head>
<body>
  <canvas id=\"game-canvas\" class=\"hud-score\"></canvas>
  <div class=\"panel\"></div>
  <script type=\"module\">
    import { step } from './src/sim.js'
    function inlineBoot() { const x = step(); return x + 1 }
    inlineBoot()
  </script>
</body>
</html>
";

const STYLES_CSS: &str = ":root { --accent: #f0f; }
.hud-score { color: var(--accent); }
@keyframes pulse { from { opacity: 0 } to { opacity: 1 } }
";

const MAIN_JS: &str = "import { step } from './sim.js'
import cfg from '../ga.json' with { type: 'json' }

export function boot() {
  step()
  document.getElementById('game-canvas')
  document.querySelector('.hud-score')
  return cfg.name
}
";

fn web_game_repo(name: &str) -> TempRepo {
    let repo = temp_repo(name);
    write(&repo, "index.html", INDEX_HTML);
    write(&repo, "styles.css", STYLES_CSS);
    write(&repo, "src/main.js", MAIN_JS);
    write(&repo, "src/sim.js", "export function step() { return 1 }\n");
    write(
        &repo,
        "assets/ui.svg",
        "<svg xmlns=\"http://www.w3.org/2000/svg\"><g id=\"ui-icon\"><path d=\"M0 0\"/></g></svg>\n",
    );
    write(&repo, "ga.json", "{\"name\":\"ga\"}\n");
    write(
        &repo,
        "e2e/smoke.js",
        "import { boot } from '../src/main.js'\n\ntest('boot', () => { boot() })\n",
    );
    write(&repo, "env/agent.py", "def run():\n    return 1\n");
    repo
}

#[test]
fn web_game_repo_builds_and_impact_crosses_languages() {
    let repo = web_game_repo("web-impact");
    let (code, stdout, stderr) = build(&repo);
    assert_eq!(code, 0, "build failed: {stdout}{stderr}");

    let out = eg(&repo)
        .args(["impact", "src/main.js", "--edges", "calls,imports"])
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert_eq!(out.status.code(), Some(0), "{stdout}");
    assert!(
        stdout.contains("index.html"),
        "JS module must be imported by the page: {stdout}"
    );

    let out = eg(&repo).args(["impact", "styles.css"]).output().unwrap();
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert_eq!(out.status.code(), Some(0), "{stdout}");
    assert!(stdout.contains("index.html"), "{stdout}");

    let out = eg(&repo)
        .args(["impact", "assets/ui.svg"])
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&out.stdout);
    // No importer in this fixture: the file still resolves as an indexed file.
    assert_eq!(out.status.code(), Some(1), "{stdout}");
}

#[test]
fn web_game_repo_callers_reach_dom_id_and_symbols_show_web_kinds() {
    let repo = web_game_repo("web-callers");
    build(&repo);

    let out = eg(&repo)
        .args(["callers", "#game-canvas"])
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert_eq!(out.status.code(), Some(0), "{stdout}");
    assert!(stdout.contains("src/main.js"), "{stdout}");

    let out = eg(&repo).args(["symbols", "index.html"]).output().unwrap();
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert_eq!(out.status.code(), Some(0), "{stdout}");
    assert!(
        stdout.contains("element"),
        "web element kind missing: {stdout}"
    );
    assert!(
        stdout.contains("index.html.inlineBoot"),
        "inline script function missing: {stdout}"
    );

    let out = eg(&repo).args(["symbols", "styles.css"]).output().unwrap();
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert_eq!(out.status.code(), Some(0), "{stdout}");
    assert!(stdout.contains("selector"), "{stdout}");
    assert!(stdout.contains("style_var"), "{stdout}");
}

#[test]
fn web_game_repo_is_clean_for_stats_and_reuse() {
    let repo = web_game_repo("web-stats");
    build(&repo);

    let out = eg(&repo).args(["stats"]).output().unwrap();
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert_eq!(out.status.code(), Some(0), "{stdout}");
    assert!(
        stdout.contains(" parse_errors=0 unresolved=0 "),
        "clean web repo must have no gaps: {stdout}"
    );

    // HTML/CSS/SVG symbols never enter the duplicate detector: the scan is
    // empty, not a false-positive pair of look-alike markup rows.
    let out = eg(&repo)
        .args(["reuse", "--all", "--min-confidence", "low"])
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert_eq!(out.status.code(), Some(0), "{stdout}");
    assert!(
        stdout.contains("0 duplication candidate(s) found"),
        "web symbols must not create duplicates: {stdout}"
    );
}
