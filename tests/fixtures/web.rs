//! Web-stack fixtures: HTML/SVG element anchors, CSS selectors/custom
//! properties, inline `<script>`/`<style>` line offsets, asset imports, and
//! the cross-language DOM/CSS reference edges.

use engram::extract::{extract_file, module_path_for, resolve, Confidence, EdgeKind, Resolution};

fn extract(idx: usize, rel: &str, src: &str) -> engram::extract::FileExtraction {
    let parsed =
        engram::parse::parse_source(src.as_bytes(), engram::parse::Lang::from_rel(rel).unwrap())
            .expect("parse");
    extract_file(idx, rel, src.as_bytes(), &parsed)
}

fn line_of(haystack: &str, needle: &str) -> usize {
    haystack
        .lines()
        .position(|line| line.contains(needle))
        .map(|i| i + 1)
        .expect("needle in fixture")
}

fn edge(res: &Resolution, kind: EdgeKind, dst_name: &str) -> bool {
    res.edges
        .iter()
        .any(|e| e.kind == kind && e.confidence == Confidence::Extracted && e.dst_name == dst_name)
}

fn calls_from(res: &Resolution, from: &str, to: &str) -> bool {
    res.edges.iter().any(|e| {
        e.kind == EdgeKind::Calls
            && e.confidence == Confidence::Extracted
            && e.dst_name == to
            && res.symbols[e.src_idx].qualname == from
    })
}

const INDEX_HTML: &str = "<!DOCTYPE html>
<html>
<head>
  <link rel=\"stylesheet\" href=\"./styles.css\">
  <script type=\"module\" src=\"./src/main.js\"></script>
  <style>
    .inline-badge { color: var(--accent); }
  </style>
</head>
<body>
  <canvas id=\"game-canvas\" class=\"hud-score\"></canvas>
  <div class=\"panel\"></div>
  <use href=\"./assets/sprite.svg#player-icon\"></use>
  <script type=\"text/plain\">function leak() { return 1 }</script>
  <script type=\"module\" id=\"app-script\">
    import { step } from './src/sim.js'
    function boot() {
      step()
      const el = document.getElementById('game-canvas')
      el.classList.add('is-danger')
      document.querySelector('.hud-score')
    }
    boot()
  </script>
</body>
</html>
";

const STYLES_CSS: &str = "@import \"./tokens.css\";
:root { --accent: #f0f; }
[data-theme=\"dark\"] { --accent: #0f0; }
.hud-score { color: var(--accent); }
.is-danger { color: red; }
@keyframes pulse { from { opacity: 0 } to { opacity: 1 } }
.hud-score { animation: pulse 1s ease infinite; }
";

const TOKENS_CSS: &str = ":root { --tone: #111; }\n";

const MAIN_JS: &str = "import '../styles.css'\nexport const booted = true\n";

const SIM_JS: &str = "export function step() { return 1 }\n";

const SPRITE_SVG: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\"?>
<!DOCTYPE svg PUBLIC \"-//W3C//DTD SVG 1.1//EN\" \"http://www.w3.org/Graphics/SVG/1.1/DTD/svg11.dtd\">
<svg xmlns=\"http://www.w3.org/2000/svg\"><g id=\"player-icon\"><path d=\"M0 0\"/></g></svg>
";

fn game_repo() -> Resolution {
    let files = vec![
        extract(0, "index.html", INDEX_HTML),
        extract(1, "styles.css", STYLES_CSS),
        extract(2, "tokens.css", TOKENS_CSS),
        extract(3, "src/main.js", MAIN_JS),
        extract(4, "src/sim.js", SIM_JS),
        extract(5, "assets/sprite.svg", SPRITE_SVG),
    ];
    resolve(files, Default::default())
}

#[test]
fn svg_prologue_does_not_regress_parse_status() {
    let parsed = engram::parse::parse_source(SPRITE_SVG.as_bytes(), engram::parse::Lang::Svg)
        .expect("parse");
    assert_eq!(
        parsed.error_nodes, 0,
        "XML declaration and SVG DOCTYPE must not be parse errors"
    );
    let fx = extract(0, "assets/sprite.svg", SPRITE_SVG);
    assert!(
        fx.symbols
            .iter()
            .any(|s| s.qualname == "assets.sprite.svg.#player-icon"),
        "sprite element after the prologue"
    );
}

#[test]
fn module_identity_keeps_web_extensions_and_never_collides() {
    assert_eq!(
        module_path_for("index.html"),
        ("index.html".to_string(), false)
    );
    assert_eq!(
        module_path_for("styles/hud.css"),
        ("styles.hud.css".to_string(), false)
    );
    assert_eq!(
        module_path_for("assets/icon.svg"),
        ("assets.icon.svg".to_string(), false)
    );
    assert_eq!(
        module_path_for("index.css"),
        ("index.css".to_string(), false)
    );
    assert_eq!(module_path_for("index.js"), ("root".to_string(), true));
}

#[test]
fn html_emits_element_anchors_and_asset_imports() {
    let fx = extract(0, "index.html", INDEX_HTML);
    let names: Vec<&str> = fx.symbols.iter().map(|s| s.qualname.as_str()).collect();
    assert!(names.contains(&"index.html.#game-canvas"), "{names:?}");
    assert!(names.contains(&"index.html.class.hud-score"), "{names:?}");
    assert!(
        names.contains(&"index.html.#app-script"),
        "<script id> is an element anchor: {names:?}"
    );
    assert!(
        !names.contains(&"index.html.leak"),
        "text/plain data island must not be parsed as JS: {names:?}"
    );
    let res = game_repo();
    assert!(
        edge(&res, EdgeKind::Imports, "styles.css"),
        "{:?}",
        res.edges
    );
    assert!(edge(&res, EdgeKind::Imports, "src.main"), "{:?}", res.edges);
    assert!(
        edge(&res, EdgeKind::Imports, "assets.sprite.svg"),
        "SVG <use> imports the sprite: {:?}",
        res.edges
    );
    assert!(
        edge(&res, EdgeKind::Imports, "src.sim"),
        "inline ESM import emits an edge: {:?}",
        res.edges
    );
}

#[test]
fn inline_script_merges_at_real_line_numbers() {
    let res = game_repo();
    let boot_line = line_of(INDEX_HTML, "function boot");
    let boot = res
        .symbols
        .iter()
        .find(|s| s.qualname == "index.html.boot")
        .expect("inline function symbol");
    assert_eq!(boot.line_start, boot_line, "inline script offset");
    assert!(
        calls_from(&res, "index.html.boot", "src.sim.step"),
        "inline import resolves across the HTML boundary: {:?}",
        res.edges
    );
    assert!(
        res.unresolved_calls.is_empty(),
        "inline JS builtins must drop, not stay unresolved: {:?}",
        res.unresolved_calls
    );
    let step_line = line_of(INDEX_HTML, "      step()");
    assert!(
        res.edges
            .iter()
            .any(|e| { e.dst_name == "src.sim.step" && e.site_line == step_line }),
        "call site keeps the HTML line number"
    );
}

#[test]
fn inline_style_and_stylesheet_share_custom_properties() {
    let res = game_repo();
    assert!(
        res.symbols
            .iter()
            .any(|s| s.qualname == "index.html.class.inline-badge"),
        "inline <style> selector: {:?}",
        res.symbols.iter().map(|s| &s.qualname).collect::<Vec<_>>()
    );
    let accent_tokens = res
        .symbols
        .iter()
        .filter(|s| s.qualname == "styles.css.--accent")
        .count();
    assert_eq!(accent_tokens, 1, "redeclared custom property must dedup");
    assert!(
        res.symbols
            .iter()
            .any(|s| s.qualname == "styles.css.--accent" && s.name == "--accent"),
        "CSS custom property symbol"
    );
    assert!(
        res.symbols
            .iter()
            .any(|s| s.qualname == "styles.css.keyframes.pulse" && s.name == "pulse"),
        "@keyframes symbol"
    );
    assert!(
        calls_from(&res, "index.html", "styles.css.--accent"),
        "var(--accent) links to the custom property: {:?}",
        res.edges
    );
    assert!(
        calls_from(&res, "styles.css", "styles.css.keyframes.pulse"),
        "animation: pulse links to @keyframes: {:?}",
        res.edges
    );
}

#[test]
fn cross_language_dom_and_class_edges_resolve() {
    let res = game_repo();
    assert!(
        calls_from(&res, "index.html.boot", "index.html.#game-canvas"),
        "getElementById -> element: {:?}",
        res.edges
    );
    assert!(
        calls_from(&res, "index.html.boot", "index.html.class.hud-score"),
        "querySelector -> element: {:?}",
        res.edges
    );
    assert!(
        calls_from(&res, "index.html.boot", "styles.css.class.is-danger"),
        "classList.add -> CSS-only class fallback: {:?}",
        res.edges
    );
    assert!(
        calls_from(&res, "index.html", "assets.sprite.svg.#player-icon"),
        "<use href=...#id> reaches the SVG element: {:?}",
        res.edges
    );
    assert!(
        calls_from(
            &res,
            "index.html.class.hud-score",
            "styles.css.class.hud-score"
        ),
        "HTML class anchor links to its CSS selector: {:?}",
        res.edges
    );
}

#[test]
fn external_urls_json_scripts_and_dynamic_selectors_are_ignored() {
    let html = "<!DOCTYPE html>
<html><head>
<script src=\"https://cdn.example.com/lib.js\"></script>
<script type=\"application/json\">{\"a\":1}</script>
</head><body>
<img src=\"data:image/svg+xml,%3Csvg%3E\">
</body></html>
";
    let js = "export function pick(name) {\n  return document.querySelector(name)\n}\n";
    let css = ".only-in-css { color: red; }\n";
    let files = vec![
        extract(0, "page.html", html),
        extract(1, "src/pick.js", js),
        extract(2, "page.css", css),
    ];
    let res = resolve(files, Default::default());
    assert!(
        res.unresolved_calls.is_empty(),
        "external assets and JSON scripts are not gaps: {:?}",
        res.unresolved_calls
    );
    assert!(
        !res.edges
            .iter()
            .any(|e| e.dst_name.contains("cdn.example.com")),
        "external script must not emit an edge"
    );
    assert!(
        !res.symbols
            .iter()
            .any(|s| s.qualname.contains("page.html.") && s.qualname != "page.html"),
        "application/json is not parsed as JavaScript: {:?}",
        res.symbols.iter().map(|s| &s.qualname).collect::<Vec<_>>()
    );
    assert!(
        !calls_from(&res, "src.pick.pick", "page.css.class.only-in-css"),
        "dynamic querySelector must not manufacture an edge"
    );
}

#[test]
fn callback_inline_script_offsets_preserve_arrow_shadowing() {
    use engram::extract::fingerprint::AST_FLAG_CALLBACK_REF;

    let html = r#"<!DOCTYPE html>
<html>
<body>
<script>
function active() {}
function shadowed() {}
register(active);
items.map(shadowed => register(shadowed));
</script>
</body>
</html>"#;
    let result = resolve(vec![extract(0, "page.html", html)], Default::default());
    let callbacks: Vec<_> = result
        .symbols
        .iter()
        .filter(|s| s.ast_flags & AST_FLAG_CALLBACK_REF != 0)
        .map(|s| s.qualname.as_str())
        .collect();
    assert_eq!(callbacks, ["page.html.active"]);
    assert!(!edge(&result, EdgeKind::Calls, "page.html.active"));
}
