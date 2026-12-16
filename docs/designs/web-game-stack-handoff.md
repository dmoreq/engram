# Handoff: Mở rộng `engram` (`eg`) hỗ trợ Web Game Stack (Vanilla JS ESM + HTML5 + CSS3 + SVG + Node.js + Playwright + Python)

## 1. Mục tiêu & Phạm vi đã chốt

```mermaid
flowchart LR
    HTML[HTML / SVG] -->|inline script| JS[tree-sitter-javascript]
    HTML -->|inline style| CSS[tree-sitter-css]
    JS -->|DOM queries & CSS vars| Edges[Cross-Language Edges]
    HTML -->|"#id / .class"| CSS
```

```mermaid
sequenceDiagram
    participant Walk as extract_one
    participant HTML as HTML/SVG Parser
    participant Sub as JS/CSS Sub-parsers
    participant Res as Cross-Lang Resolver

    Walk->>HTML: parse document
    HTML->>Sub: extract inline script/style with line_offset
    Sub-->>Walk: SymbolKind (Element, Selector, StyleVar, Function)
    Walk->>Res: wire DOM queries -> Element -> Selector -> StyleVar
```

Nâng cấp `engram` (`eg`, hiện ở v1.3.7, `SCHEMA_VERSION = 13`) để index và resolve chính xác tech stack sau trong cùng một `.engram/index.db`:
- **Browser Client**: Vanilla JavaScript (ES Modules, zero framework), HTML5, CSS3, SVG / HTML5 Canvas, WebAudio API, `localStorage`, pure deterministic JS simulation core (Mulberry32 PRNG).
- **Build & QA Harness**: Node.js >= 20.10, Playwright + Chromium (`*.spec.js`, `e2e/`, `playwright/`), specs JSON (`requirements.json`, `knowledge.json`, `ga.json`) & Markdown.
- **Simulation Reference / AI Agents**: Python >= 3.10 (đã hỗ trợ; giữ nguyên parity và tương thích đa ngôn ngữ chung DB).

### Quyết định kiến trúc đã được owner phê duyệt (không hỏi lại, không tự đổi)
1. **Web Languages (Full Tree-sitter HTML + CSS + SVG)**:
   - Thêm crate `tree-sitter-html` (`0.23`) và `tree-sitter-css` (`0.25`) vào `Cargo.toml`, `Cargo.lock`, `build.rs`, và `tests/scripts/allowlist.txt`.
   - Hỗ trợ `.html`, `.htm` (`Lang::Html`), `.svg` (`Lang::Svg`, dùng chung grammar `tree-sitter-html`), và `.css` (`Lang::Css`).
2. **Full HTML/CSS/SVG Symbols + Schema Clean-Break (`v13 -> v14`)**:
   - Thêm 3 `SymbolKind` mới: `Element` (`"element"`), `Selector` (`"selector"`), `StyleVar` (`"style_var"`).
   - Bump `SCHEMA_VERSION` từ `13` lên `14` (clean-break, không migrate in-place).
   - Xuất hiện chung trong `eg search`, `eg symbols`, `eg callers`, `eg context`, `eg impact`; tự động loại khỏi `eg reuse` (vốn lọc `s.kind IN ('function', 'method')`).
3. **Cross-Language Wiring (JS <-> HTML/SVG <-> CSS)**:
   - File-level `EdgeKind::Imports`: HTML `<script src>` -> JS module; HTML `<link rel="stylesheet" href>` -> CSS module; HTML `<img src="*.svg">`/`<use href="*.svg">`/`<object data="*.svg">` -> SVG module; CSS `@import` -> CSS module; JS `import './styles.css'` / `import './icon.svg'` -> CSS/SVG module.
   - Inline `<script>` trong `.html` được parse bằng `tree-sitter-javascript` (giữ đúng line offset); inline `<style>` trong `.html` được parse bằng `tree-sitter-css` (giữ đúng line offset).
   - Cross-language `EdgeKind::Calls`: JS DOM queries (`getElementById`, `getElementsByClassName`, `querySelector`, `querySelectorAll`, `closest`, `matches`, `classList.*`) -> HTML/SVG `Element` (fallback CSS `Selector` nếu class chỉ khai báo trong CSS); HTML/SVG `Element` (`#id`, `.class`) -> CSS `Selector`; CSS `var(--token)` / JS `getPropertyValue`/`setProperty` -> CSS `StyleVar`; CSS `animation`/`animation-name` -> CSS `@keyframes` `StyleVar`.
4. **Vanilla JS Receiver Typing & Modern JS**:
   - Sửa lỗi `resolve_attr_with_type_ref` chưa drop `is_builtin` cho attribute calls (`Math.floor`, `document.getElementById`, `localStorage.getItem`, `JSON.stringify`, `console.log`).
   - Mở rộng `TS_GLOBALS` (ECMAScript, TypedArrays, Browser DOM/Canvas/SVG/WebAudio/Timers/`localStorage`/`sessionStorage`, Node globals) và thêm `NODE_STDLIB` cho bare Node imports (`fs`, `path`, `child_process`, ...).
   - Hỗ trợ ES2022 class fields (`field_definition` / `public_field_definition`): arrow/function field -> `Method`; constructor/typed initializer -> `SelfField`.
   - Hỗ trợ factory variable binding (`const sim = createSim()`) trong `record_ts_variable_binding`.
   - Parse JSDoc nhẹ (`@param {Type}`, `@returns {Type}` / `@return {Type}`, `@type {Type}`) cho `Lang::JavaScript`.
5. **JSON/Markdown & `localStorage`**:
   - **Không** index `.json`/`.md` vào bảng `symbols`.
   - Nhận diện JS relative import tới `*.json` (bao gồm `import cfg from './ga.json' with { type: 'json' }`) là non-code asset import hợp lệ để không tạo `unresolved_calls` giả.
   - Drop `localStorage`/`sessionStorage` như Browser builtin (không thêm vào `RAW_CLIENTS` của `eg reuse` D3).
6. **Playwright E2E**:
   - Thêm `"e2e"` và `"playwright"` vào `dir_hit` trong `src/extract/paths.rs::is_test_path`.

---

## 2. Ràng buộc bắt buộc của Repository

Đọc `AGENTS.md` và `docs/architecture/code-index.md` trước khi sửa file đầu tiên. Mọi thay đổi bắt buộc tuân thủ:
- **Hard cap 500 LOC cho MỌI file `.rs`** (`tests/scripts/hygiene_check.sh` fail cứng nếu bất kỳ file `.rs` nào > 500 dòng, không ngoại lệ).
  - Các file hiện đã sát trần — **KHÔNG** nhồi thêm code lớn vào chúng, phải tách submodule:
    - `src/extract/vocab.rs` (420L) -> tách builtin/stdlib tables sang `src/extract/vocab/builtins.rs`
    - `src/extract/resolve/bindings.rs` (498L) -> không tăng dòng
    - `src/extract/resolve/emit.rs` (483L) -> không tăng dòng
    - `src/extract/resolve/attr.rs` (461L) -> giữ <= 480L
    - `src/extract/resolve.rs` (456L) -> tách web resolution sang `src/extract/resolve/web.rs`
    - `src/extract.rs` (450L) -> giữ <= 480L
- **Zero `unsafe`**, **zero `dbg!`**, **MSRV `1.90`**, **zero network/daemon**, **zero emoji/sparkline**.
- **Write-path confinement** (`tests/scripts/write_path_check.sh`): không thêm write primitive ngoài `src/db.rs`, `src/doctor.rs`, `src/journal.rs`, `src/db/memory_store.rs`; không đặt bất kỳ token cấu hình agent bị cấm nào trong `src/`.
- **Allowlist sync**: mọi crate trong `Cargo.lock` phải có trong `tests/scripts/allowlist.txt` (`bash tests/scripts/allowlist_check.sh Cargo.lock`).
- **Không làm vỡ existing tests**: đặc biệt `tests/fixtures/typescript.rs` (`ts_object_literal_method_call_sites_resolve`, `ts_export_default_object_literal_stays_unresolved`) và `bench/queries.jsonl`.

---

## 3. Thiết kế chi tiết & Kế hoạch thực thi theo Phase

### Quy trình thực thi (Subagent-Driven & Peer-Review Gate)

- **Checklist & Completion Contract**: Khởi tạo checklist đủ 7 phase (`Phase 0..6`) trước khi sửa code; chạy liên tục qua các phase sau khi mỗi phase vượt qua test và peer-review gate (chỉ dừng khi gặp điều kiện Re-plan ở mục 4).
- **Subagent-Driven Decomposition**:
  - `Phase 0` và `Phase 1` chạy tuần tự để khóa schema v14, `Lang`, `SymbolKind`, `resolve_web_asset`, và `WebRef` contract.
  - Sau `Phase 1`, chạy song song 2 subagent trên các file độc lập: Stream A (`Phase 2`: `src/extract/resolve/attr.rs`, `src/extract/walk/jsdoc.rs`, `src/extract/walk/typescript.rs`, `tests/fixtures/javascript.rs`) và Stream B (`Phase 3`: `src/extract/walk/html.rs`, `src/extract/walk/css.rs`); main agent ghép `dispatch.rs`/`mod.rs`.
  - `Phase 4` (`src/extract/resolve/web.rs`) chạy sau khi Stream A + B hoàn tất; `Phase 5` (test `web.rs` + CLI E2E) và `Phase 6` (cross-surface docs/skill sync) có thể ủy quyền cho subagent riêng theo ranh giới file sạch.
  - **Context Economy & Skill Handoff**: Chỉ truyền cho subagent đặc tả phase, danh sách file sở hữu, `AGENTS.md`, acceptance criteria và skill sở hữu miền (`engram-first`, `code-review`); không dump toàn bộ hội thoại.
- **Independent Peer-Review Gate sau MỖI Phase (`<= 2` chu kỳ fix-review/phase)**:
  - Sau khi mỗi phase pass targeted tests, dispatch 1 subagent peer-review độc lập (chỉ cấp `git diff` cô lập của phase + acceptance criteria + `AGENTS.md`, tách bỏ lập luận của author).
  - Checklist review bắt buộc cho từng phase: correctness & edge cases, positive/negative test coverage, giới hạn `<= 500` LOC/file `.rs`, hàm `<= 50` effective lines & nesting `<= 3`, zero `unsafe`/`dbg!`, tuân thủ `write_path_check` và `allowlist_check`.
  - Xử lý dứt điểm toàn bộ phát hiện **Critical** và **Important** rồi verify lại targeted tests trước khi đánh dấu phase `done` và sang phase kế tiếp (không chạy lặp lệnh verify nếu diff không đổi).

### Phase 0 — Dependencies, Grammar Plumbing & Schema v14

**Files sửa**:
- `Cargo.toml`: thêm `tree-sitter-html = "0.23"` và `tree-sitter-css = "0.25"`.
- `Cargo.lock` & `tests/scripts/allowlist.txt`: chạy `cargo check` để lock, sau đó bổ sung tên crate mới theo thứ tự chữ cái vào `tests/scripts/allowlist.txt`.
- `build.rs`: cập nhật `ENGRAM_GRAMMAR_VERSION` format thành 6 cặp (`py`, `ts`, `js`, `rs`, `html`, `css`).
- `src/parse.rs`:
  - Thêm `Lang::Html`, `Lang::Svg`, `Lang::Css` vào `enum Lang`.
  - Thêm `Lang::is_web(self) -> bool`.
  - Thêm vào `SOURCE_EXTENSIONS`:
    - `(".html", Lang::Html)`
    - `(".htm", Lang::Html)`
    - `(".svg", Lang::Svg)`
    - `(".css", Lang::Css)`
  - Map `Lang::Html | Lang::Svg => tree_sitter_html::LANGUAGE.into()` và `Lang::Css => tree_sitter_css::LANGUAGE.into()`.
- `src/extract.rs` & `schema/index.sql`:
  - Đổi `pub const SCHEMA_VERSION: i32 = 14;`.
  - Cập nhật header comment trong `schema/index.sql`.
- `src/extract/vocab.rs` + **tạo mới** `src/extract/vocab/builtins.rs`:
  - Di chuyển toàn bộ builtin/stdlib tables và `is_builtin`, `is_stdlib_module` sang `src/extract/vocab/builtins.rs`, re-export `pub(super) use builtins::{is_builtin, is_stdlib_module};` trong `src/extract/vocab.rs`.
  - Thêm 3 variants vào `SymbolKind`: `Element` (`"element"`), `Selector` (`"selector"`), `StyleVar` (`"style_var"`), đăng ký vào `lexical_parse!(SymbolKind { ... })`.
  - Mở rộng `TS_GLOBALS` (sort chuẩn ASCII byte order cho `binary_search`) bao gồm:
    - ECMAScript: `AggregateError`, `Array`, `ArrayBuffer`, `Atomics`, `BigInt`, `BigInt64Array`, `BigUint64Array`, `Boolean`, `DataView`, `Date`, `Error`, `EvalError`, `Float32Array`, `Float64Array`, `Function`, `Int16Array`, `Int32Array`, `Int8Array`, `Intl`, `JSON`, `Map`, `Math`, `Number`, `Object`, `Promise`, `Proxy`, `RangeError`, `ReferenceError`, `Reflect`, `RegExp`, `Set`, `SharedArrayBuffer`, `String`, `Symbol`, `SyntaxError`, `TypeError`, `URIError`, `Uint16Array`, `Uint32Array`, `Uint8Array`, `Uint8ClampedArray`, `WeakMap`, `WeakSet`, `atob`, `btoa`, `decodeURI`, `decodeURIComponent`, `encodeURI`, `encodeURIComponent`, `globalThis`, `isFinite`, `isNaN`, `parseFloat`, `parseInt`, `queueMicrotask`, `structuredClone`
    - Browser/DOM/Canvas/SVG/WebAudio/Storage/Timers: `AbortController`, `AbortSignal`, `Audio`, `AudioContext`, `Blob`, `BroadcastChannel`, `CanvasRenderingContext2D`, `CustomEvent`, `DOMParser`, `Event`, `EventTarget`, `File`, `FileReader`, `FormData`, `Headers`, `Image`, `ImageData`, `IntersectionObserver`, `MessageChannel`, `MutationObserver`, `OfflineAudioContext`, `Path2D`, `Request`, `ResizeObserver`, `Response`, `TextDecoder`, `TextEncoder`, `URL`, `URLSearchParams`, `WebSocket`, `Worker`, `XMLSerializer`, `alert`, `cancelAnimationFrame`, `clearInterval`, `clearTimeout`, `confirm`, `console`, `crypto`, `document`, `fetch`, `getComputedStyle`, `history`, `localStorage`, `location`, `matchMedia`, `navigator`, `performance`, `prompt`, `requestAnimationFrame`, `screen`, `sessionStorage`, `setInterval`, `setTimeout`, `webkitAudioContext`, `window`
    - Node globals: `Buffer`, `clearImmediate`, `process`, `setImmediate`
  - Thêm `NODE_STDLIB` (sort chuẩn ASCII): `assert`, `async_hooks`, `buffer`, `child_process`, `cluster`, `console`, `constants`, `crypto`, `dgram`, `diagnostics_channel`, `dns`, `domain`, `events`, `fs`, `http`, `http2`, `https`, `inspector`, `module`, `net`, `os`, `path`, `perf_hooks`, `process`, `punycode`, `querystring`, `readline`, `repl`, `stream`, `string_decoder`, `test`, `timers`, `tls`, `trace_events`, `tty`, `url`, `util`, `v8`, `vm`, `wasi`, `worker_threads`, `zlib`.
  - Cập nhật `is_stdlib_module` cho TS/JS: `module.starts_with("node:") || NODE_STDLIB.binary_search(&root).is_ok()`, và `Lang::Html | Lang::Svg | Lang::Css => false`.
  - Thêm unit test kiểm tra mọi mảng `*_BUILTINS` / `*_STDLIB` / `TS_GLOBALS` đều strictly sorted (`w[0] < w[1]`).
- `tests/cli/stats.rs` & `tests/cli/cuj.rs`: cập nhật assertion `v13` -> `v14` và `"13"` -> `"14"`.

**Verify Phase 0**:
```sh
cargo check --all-targets
bash tests/scripts/allowlist_check.sh Cargo.lock
cargo test --locked --lib builtins
```

---

### Phase 1 — Paths, Test Classification & Asset Import Resolution

**Files sửa**:
- `src/extract/paths.rs`:
  - `is_test_path`: thêm `"e2e" | "playwright"` vào `dir_hit`.
  - `module_path_for(rel)`: nếu `rel` kết thúc bằng `.html`, `.htm`, `.svg`, `.css` thì **giữ nguyên đuôi mở rộng** và thay `/` -> `.` (vd `index.html` -> `("index.html", false)`, `styles/hud.css` -> `("styles.hud.css", false)`, `assets/icon.svg` -> `("assets.icon.svg", false)`). Không collapse `index.html` hay `index.css` thành `"root"` để tránh va chạm với `index.js`.
  - Thêm helper `pub(crate) fn resolve_web_asset(source: &str, dir: &str) -> Option<String>`:
    - Bỏ qua URL ngoài (`http://`, `https://`, `//`, `data:`, `mailto:`, `javascript:`, `#...`).
    - Cắt query `?` và fragment `#`.
    - Chuẩn hóa đường dẫn tương đối dựa trên `dir` (riêng path bắt đầu bằng `/` coi như tính từ repo root).
    - Nếu đuôi thuộc TS/JS (`Lang::is_ts_js`) -> trả về module path chuẩn theo quy tắc `resolve_ts_module` (bỏ đuôi, bỏ trailing `index`).
    - Nếu đuôi là `.html`/`.htm`/`.svg`/`.css` -> nối các segment bằng `.` và giữ nguyên đuôi (khớp `module_path_for`).
    - Các đuôi asset khác -> `None`.
- `src/extract/walk/typescript/imports.rs`:
  - Trong `push_ts_module_edge` / `record_import_ts`:
    - Nếu relative source kết thúc bằng `.css`, `.html`, `.htm`, `.svg`: resolve bằng `resolve_web_asset(source, &fx.dir)` để `import './styles.css'` tạo cạnh `imports` trỏ đúng module `"styles.css"`.
    - Nếu relative source kết thúc bằng `.json` (vd `import cfg from './ga.json' with { type: 'json' }`): **không** push `ImportEdgeCandidate` vào `fx.import_edges` (tránh tạo unresolved import giả), nhưng vẫn bind alias local (`ImportTarget::ModuleRoot` hoặc external module name không nằm trong `module_paths`) để truy cập `cfg.foo()` không tạo false positive.

**Verify Phase 1**:
```sh
cargo test --locked --lib paths
cargo test --locked --test fixtures typescript
```

---

### Phase 2 — Vanilla JS Fixes: Attribute Builtin Drop, ES2022 Class Fields, Factory Binding & JSDoc

**Files sửa / tạo mới**:
- `src/extract/resolve/attr.rs`:
  - Trong `resolve_attr_with_type_ref`: sau `module_chain_outcome` (và sau fallback Rust unknown receiver), nếu kết quả vẫn là `Outcome::Unresolved` và `is_builtin(ctx.fctx.lang, &chain[0])`, trả về `(Outcome::Dropped, None)`.
  - Đảm bảo thứ tự ưu tiên giữ nguyên: local variable / user-defined class / imported module trùng tên builtin vẫn thắng trước khi drop.
- `src/extract/walk/jsdoc.rs` (**tạo mới**, ~140–180 LOC):
  - Dành cho `Lang::JavaScript`: tìm node `"comment"` đứng ngay trước declaration (hoặc trước `export_statement` / `lexical_declaration` / `variable_declaration` bao ngoài) có nội dung bắt đầu bằng `/**`.
  - Parse các tag chuẩn:
    - `@param {Type} name`, `@param {Type} [name]`, `@param {Type} [name=default]` -> đẩy vào `fx.bindings.params`.
    - `@returns {Type}` / `@return {Type}` -> đẩy vào `fx.bindings.return_types`.
    - `@type {Type}` -> đẩy vào `fx.bindings.params` (biến) hoặc `fx.bindings.self_fields` (class field).
  - Quy tắc làm sạch `Type`: cắt prefix/suffix `?`, `!`, `...`; tách union với `null`/`undefined` nếu chỉ còn đúng 1 kiểu đơn giản (`Sim | null` -> `Sim`; `A | B` -> bỏ qua); bỏ qua kiểu phức tạp chứa `<`, `{`, `(`, `[` hoặc primitive (`number`, `string`, `boolean`, `void`, `any`, `unknown`, `object`, `symbol`, `bigint`).
- `src/extract/walk/typescript.rs`:
  - `visit_ts_node`: thêm nhánh `"field_definition" | "public_field_definition"`:
    - Lấy tên field từ `child_by_field_name("property")` (JS) hoặc `child_by_field_name("name")` (TS).
    - Nếu `value` là `arrow_function | function | function_expression` và đang trong `class_stack`: đăng ký `SymbolKind::Method` (`{class_qn}.{name}`), thu thập params + JSDoc (nếu JS), push `func_stack` + `Step::PopFunc`, duyệt body.
    - Ngược lại: ghi `SelfField` từ TS `type` annotation, `direct_call_target(value)` (`new_expression | call_expression`), hoặc JSDoc `@type`; vẫn duyệt `value` để không mất call sites bên trong initializer.
  - `record_ts_variable_binding`: thay nhánh chỉ bắt `new_expression` bằng `direct_call_target(value, src)` (hỗ trợ cả `const sim = createSim()` và `const sim = new Sim()`), đồng thời gắn JSDoc `@type` khi `fx.lang == Lang::JavaScript`.
  - Gắn JSDoc `@param`/`@returns` vào `function_declaration`, `generator_function_declaration`, `method_definition`, và `record_ts_arrow_function` khi `fx.lang == Lang::JavaScript`.
  - **Thu thập JS DOM/CSS refs**: trong `record_call` (hoặc helper ở `src/extract/walk/typescript.rs` / `src/extract/walk/web_refs.rs`): khi lời gọi có string literal argument đầu tiên cho:
    - `*.getElementById("id")` -> `WebRef::DomId("id")`
    - `*.getElementsByClassName("a b")` -> `WebRef::DomClass("a")`, `WebRef::DomClass("b")`
    - `*.querySelector("sel")` / `*.querySelectorAll("sel")` / `*.closest("sel")` / `*.matches("sel")` -> trích xuất các token `#id` và `.class` tĩnh từ chuỗi selector (hỗ trợ compound/descendant selectors như `#hud .score-value`, bỏ qua dynamic template strings)
    - `*.classList.add/remove/toggle/contains("cls", ...)` -> `WebRef::DomClass("cls")` cho từng string literal arg
    - `*.getPropertyValue("--var")` / `*.setProperty("--var", ...)` -> `WebRef::CssVar("--var")` nếu bắt đầu bằng `--`

**Verify Phase 2**:
```sh
cargo test --locked --test fixtures typescript
```

---

### Phase 3 — HTML/SVG & CSS AST Extractors (`src/extract/walk/html.rs`, `src/extract/walk/css.rs`)

**Quy ước đặt tên symbol HTML/SVG/CSS** (nhất quán, không sinh `..` trong qualname):
- HTML/SVG `id="game-canvas"`: `kind = Element`, `name = "#game-canvas"`, `qualname = "{module}.#game-canvas"`, `signature = "<canvas#game-canvas>"`
- HTML/SVG `class="hud-score"`: `kind = Element`, `name = ".hud-score"`, `qualname = "{module}.class.hud-score"`, `signature = "<div.hud-score>"`
- CSS `#game-canvas`: `kind = Selector`, `name = "#game-canvas"`, `qualname = "{module}.#game-canvas"`, `signature = "#game-canvas"`
- CSS `.hud-score`: `kind = Selector`, `name = ".hud-score"`, `qualname = "{module}.class.hud-score"`, `signature = ".hud-score"`
- CSS `--accent`: `kind = StyleVar`, `name = "--accent"`, `qualname = "{module}.--accent"`, `signature = "--accent: ..."` (cắt 160 chars)
- CSS `@keyframes pulse`: `kind = StyleVar`, `name = "pulse"`, `qualname = "{module}.keyframes.pulse"`, `signature = "@keyframes pulse"`
- **Dedup trong 1 file**: mỗi `(file, kind, qualname)` chỉ emit 1 `NewSymbol` tại dòng đầu tiên xuất hiện để tránh spam `eg symbols`/`eg search` khi nhiều thẻ dùng chung 1 class; vẫn ghi đầy đủ web reference sites.

**Files tạo mới & kết nối**:
- `src/extract/walk/html.rs` (**tạo mới**, ~220–280 LOC):
  - Duyệt AST `tree-sitter-html` (dùng chung cho `Lang::Html` và `Lang::Svg`).
  - Với mọi `start_tag` / `self_closing_tag`:
    - `id` attribute -> emit `SymbolKind::Element` + ghi `WebRef(DomId)` từ element này để nối sang CSS `#id`.
    - `class` attribute -> tách theo whitespace, emit `SymbolKind::Element` cho từng class + ghi `WebRef(DomClass)` từ element này để nối sang CSS `.class`.
    - `<script src="...">` -> nếu `resolve_web_asset(src, &fx.dir)` ra `Some(mod_path)`, đẩy `ImportEdgeCandidate::module(line, mod_path)`.
    - `<link rel="stylesheet" href="...">` (hoặc `rel="modulepreload"`) -> `ImportEdgeCandidate::module(line, mod_path)`.
    - `<img src="*.svg">`, `<object data="*.svg">`, `<use href="*.svg#id">` / `xlink:href` -> nếu trỏ file `.svg` cục bộ, đẩy `ImportEdgeCandidate::module(line, mod_path)` (và nếu có `#id`, ghi `WebRef(DomId)`).
  - **Inline `<script>`** (`script_element` không có attribute `src`, và `type` rỗng hoặc `text/javascript` hoặc `module` — bỏ qua `application/json` / `application/ld+json` / `importmap`):
    - Lấy `raw_text` node + `line_offset = raw_text.start_position().row`.
    - Parse `raw_text` bytes bằng `crate::parse::parse_source(bytes, Lang::JavaScript)`.
    - Chạy extractor JS trên sub-tree với `line_offset` cộng vào mọi `line_start`/`line_end`/`site_line` (cách sạch nhất: tạo `FileExtraction` tạm rồi merge `symbols[1..]`, `calls`, `import_edges`, `bindings`, `inherits`, `web_refs` đã dịch `+ line_offset` vào `fx` của file `.html`).
  - **Inline `<style>`** (`style_element`):
    - Lấy `raw_text` + `line_offset`, parse bằng `Lang::Css` và merge vào `fx` của file `.html` tương tự trên.
- `src/extract/walk/css.rs` (**tạo mới**, ~200–260 LOC):
  - Duyệt AST `tree-sitter-css`:
    - `import_statement`: trích xuất string hoặc `url(...)`, gọi `resolve_web_asset`, đẩy `ImportEdgeCandidate::module(line, mod_path)`.
    - `rule_set` -> `selectors`: trích xuất mọi `id_selector` (`#foo`) và `class_selector` (`.bar`) thành `SymbolKind::Selector` (theo dòng `rule_set`).
    - `declaration`:
      - Property bắt đầu bằng `--` -> emit `SymbolKind::StyleVar` (`--token`).
      - Bất kỳ `call_expression` tên `var(...)` trong value -> lấy tham số đầu `--token`, ghi `WebRef(CssVar, "--token")` gắn scope là selector/module đang bao quanh.
      - Property `animation` hoặc `animation-name` -> ghi `WebRef(CssKeyframe, name)` cho các identifier không phải CSS timing/keyword (`ease`, `linear`, `infinite`, `forwards`, `both`, `alternate`, `none`, `normal`, `reverse`, `running`, `paused`, ...).
    - `keyframes_statement`: lấy `keyframes_name` -> emit `SymbolKind::StyleVar` (`keyframes.<name>`).
- `src/extract/walk/dispatch.rs` & `src/extract/walk/mod.rs`:
  - Đăng ký `mod css; mod html; mod jsdoc;`.
  - Trong `visit_node`: dispatch `Lang::Html | Lang::Svg => html::visit_html_node(w)` và `Lang::Css => css::visit_css_node(w)` (hoặc xử lý toàn bộ root của HTML/CSS ngay trong `walk_children` vì HTML/CSS cần dedup set và inline sub-parse).

**Verify Phase 3**:
```sh
cargo test --locked --lib
```

---

### Phase 4 — Cross-Language Web Reference Resolution (`src/extract/resolve/web.rs`)

**Files tạo mới & sửa**:
- `src/extract.rs`:
  - Thêm struct gọn `WebRef { line: usize, src_qualname: String, kind: WebRefKind, target: String }` và `enum WebRefKind { DomId, DomClass, CssVar, CssKeyframe }` (hoặc đặt trong `src/extract/vocab.rs`), chứa `web_refs: Vec<WebRef>` trong `FileBindings`.
- `src/extract/resolve/web.rs` (**tạo mới**, ~150–220 LOC):
  - Gọi một pass `resolve_web_refs(t: &mut Tables)` trong `src/extract/resolve.rs::resolve` sau khi symbol tables đã được populate.
  - Xây index nhanh trên `t.symbols`:
    - `html_ids: HashMap<&str, Vec<usize>>` (`SymbolKind::Element`, `name == "#..."`)
    - `html_classes: HashMap<&str, Vec<usize>>` (`SymbolKind::Element`, `name == ". ..."`)
    - `css_ids: HashMap<&str, Vec<usize>>` (`SymbolKind::Selector`, `name == "#..."`)
    - `css_classes: HashMap<&str, Vec<usize>>` (`SymbolKind::Selector`, `name == ". ..."`)
    - `css_vars: HashMap<&str, Vec<usize>>` (`SymbolKind::StyleVar`, `name.starts_with("--")`)
    - `css_keyframes: HashMap<&str, Vec<usize>>` (`SymbolKind::StyleVar`, `qualname.contains(".keyframes.")`)
  - Quy tắc nối cạnh có hướng (tránh vòng lặp và giảm tối đa ambiguity):
    - **Từ JS/TS** (`fctx.lang.is_ts_js()`):
      - `DomId`: tra `html_ids`; nếu rỗng mới fallback `css_ids`.
      - `DomClass`: tra `html_classes`; nếu rỗng mới fallback `css_classes` (hỗ trợ class dynamic chỉ có trong CSS).
      - `CssVar`: tra `css_vars`.
    - **Từ HTML/SVG** (`matches!(fctx.lang, Lang::Html | Lang::Svg)`):
      - `DomId`: tra `css_ids` (HTML `#hud` -> CSS `#hud`); riêng `<use href="...#id">` tra `html_ids` của file đích/repo.
      - `DomClass`: tra `css_classes` (HTML `.panel` -> CSS `.panel`).
    - **Từ CSS** (`fctx.lang == Lang::Css`):
      - `CssVar`: tra `css_vars`.
      - `CssKeyframe`: tra `css_keyframes`.
  - Quy tắc confidence:
    - Tránh self-edge (`dst == src_idx`).
    - 1 đích -> `EdgeKind::Calls`, `Confidence::Extracted`, `dst_idx: Some(dst)`.
    - >= 2 đích -> `EdgeKind::Calls`, `Confidence::Ambiguous`, `dst_idx: None`, `dst_name: ref.target` (giữ đúng contract `AMBIGUOUS` của engram; không tạo unresolved_calls rác cho DOM/CSS refs khi miss vì DOM có thể được tạo động bằng JS).
  - Deduplicate edges theo `(src_idx, dst_idx, dst_name, site_line)`.
- `src/extract/resolve.rs`:
  - Gọi `web::resolve_web_refs(&mut t);` và chuyển `web_refs` qua `FileCtx`.
  - Lưu ý giữ `src/extract/resolve.rs` <= 500 LOC.

**Verify Phase 4**:
```sh
cargo test --locked --lib
```

---

### Phase 5 — Comprehensive Positive & Negative Tests

**Files tạo mới & cập nhật**:
- `tests/fixtures/javascript.rs` (**tạo mới**, < 350 LOC, khai báo `mod javascript;` trong `tests/fixtures/main.rs`):
  - Positive:
    - Browser/ECMAScript attribute builtins (`Math.imul`, `Math.floor`, `document.getElementById`, `window.requestAnimationFrame`, `localStorage.getItem`, `JSON.stringify`, `new AudioContext()`, `new Uint32Array()`) đều tăng `builtin_dropped` và **không** xuất hiện trong `unresolved_calls`.
    - Local variable / user class trùng tên `Math` hoặc `Audio` vẫn resolve vào symbol user định nghĩa, không bị builtin drop nuốt mất.
    - Bare Node stdlib import (`import fs from 'fs'`, `import path from 'path'`) và `node:fs` không tạo unresolved import.
    - Relative JSON import (`import cfg from './ga.json' with { type: 'json' }`) parse `ok` và không tạo unresolved import.
    - ES2022 class fields: `engine = new Engine()` -> `this.engine.step()` resolve `EXTRACTED`; arrow field `onKeyDown = (e) => { this.handle(e); }` tạo `Method` symbol và `calls` edge từ `Game.onKeyDown -> Game.handle`.
    - Factory binding + JSDoc `@returns {Engine}`: `const e = createEngine(); e.step()` resolve `EXTRACTED`.
    - JSDoc `@param {Sim} sim` & `@param {Sim | null} sim`: `sim.tick()` resolve `EXTRACTED`.
    - Playwright path classification: `e2e/smoke.js`, `playwright/helpers.js`, `tests/game.spec.js` đều có `is_test = true`.
  - Negative:
    - JSDoc multi-type union `@param {A | B} x` hoặc generic phức tạp `@param {Record<string, A>} x` vẫn giữ `unresolved` (không đoán bừa).
    - Lời gọi hàm tự viết không tồn tại (`unknownFn()`) vẫn vào `unresolved_calls`.
- `tests/fixtures/web.rs` (**tạo mới**, < 350 LOC, khai báo `mod web;` trong `tests/fixtures/main.rs`):
  - Positive:
    - `index.html` có `<script type="module" src="./src/main.js">` và `<link rel="stylesheet" href="./styles.css">` -> emit `EdgeKind::Imports` tới `src.main` và `styles.css`.
    - Collision safety: `index.html`, `index.css`, `index.js` trong cùng thư mục có 3 module qualname riêng biệt (`index.html`, `index.css`, `root`), không đè nhau.
    - Inline `<script type="module">` trong `index.html`: import `./src/sim.js`, định nghĩa function, gọi `step()` -> resolve `EXTRACTED` với đúng line number thực trong `index.html`.
    - Inline `<style>` trong `index.html` và `@import "./tokens.css"` trong `styles.css`: emit `imports` edge, `Selector`, `StyleVar`, và `var(--accent)` -> `--accent` `calls` edge.
    - Cross-language DOM/CSS/SVG:
      - JS `document.getElementById('game-canvas')` -> `index.html.#game-canvas`.
      - JS `document.querySelector('.hud-score')` -> `index.html.class.hud-score` -> `styles.css.class.hud-score`.
      - JS `el.classList.add('is-danger')` (chỉ có trong `styles.css`) -> fallback `styles.css.class.is-danger`.
      - Standalone `assets/sprite.svg` với `<g id="player-icon">` và HTML `<use href="./assets/sprite.svg#player-icon">` -> `imports` edge tới `assets.sprite.svg` và `calls` edge tới `#player-icon`.
      - JS `import './styles.css'` -> `imports` edge tới `styles.css`.
  - Negative:
    - External URLs (`https://cdn.example.com/lib.js`, `data:image/svg+xml,...`) không tạo unresolved import.
    - `<script type="application/json">` không bị parse như JS.
    - Dynamic `querySelector(variableName)` không tạo fake edge.
    - `eg reuse` bỏ qua toàn bộ `element`/`selector`/`style_var` symbols (không tạo false-positive duplicate).
- CLI end-to-end test (trong `tests/cli/` — thêm test vào file phù hợp hoặc file mới < 300 LOC):
  - Tạo mini-repo mô phỏng Game-Anything (`index.html`, `styles.css`, `src/sim.js`, `src/main.js`, `assets/ui.svg`, `ga.json`, `e2e/smoke.js`, `env/agent.py`), chạy `eg build`, kiểm tra:
    - `eg impact src/main.js --edges calls,imports` chứa `index.html`.
    - `eg impact styles.css` chứa `index.html`.
    - `eg callers "#game-canvas"` chứa `src/main.js`.
    - `eg symbols index.html` hiển thị `element` + inline JS functions.
    - `eg stats` báo `parse_errors = 0`, `unresolved = 0` trên repo sạch.
    - `eg reuse` chạy exit 1 (0 false positives trên HTML/CSS/SVG).

**Verify Phase 5**:
```sh
cargo test --locked --test fixtures javascript
cargo test --locked --test fixtures web
cargo test --locked --test cli
```

---

### Phase 6 — Cross-Surface Synchronization & Final Pre-Merge Gate

Cập nhật đầy đủ bề mặt theo `AGENTS.md` Section 5 (giữ văn phong human-centric, không rò rỉ internal milestone codes hay private paths):
1. `AGENTS.md`: cập nhật dòng `SCHEMA_VERSION = 14` và danh sách ngôn ngữ (`Python, TypeScript, JavaScript, Rust, HTML, CSS, SVG`).
2. `docs/architecture/code-index.md`, `docs/concepts.md`, `README.md`, `docs/getting-started.md`, `docs/usage.md`, `docs/cli-reference.md`, `docs/agent-integration.md`: cập nhật danh sách ngôn ngữ hỗ trợ, `SymbolKind` mới (`element`, `selector`, `style_var`), và JSDoc/HTML/CSS/SVG static boundaries.
3. `skills/engram-first/SKILL.md`: cập nhật phạm vi ngôn ngữ được index nếu có nhắc danh sách ngôn ngữ.
4. `CHANGELOG.md`: thêm mục Unreleased mô tả ngắn gọn các tính năng mới.
5. `src/service/tools.rs` / `src/cli.rs`: kiểm tra description của `build`/`symbols`/`search` nếu có liệt kê cứng 4 ngôn ngữ thì cập nhật đồng bộ (và chạy `cargo test --locked --test mcp`).

**Final Pre-Merge Verification Gate (bắt buộc chạy đủ và PASS 100%)**:
```sh
cargo fmt --all -- --check
cargo clippy --all-targets -- -D warnings
cargo test --locked
bash tests/scripts/allowlist_check.sh Cargo.lock
bash tests/scripts/write_path_check.sh
bash tests/scripts/hygiene_check.sh
```
(Nếu `bench/run.py` sẵn có, chạy kiểm tra thêm `python3 -I bench/run.py target/release/eg` sau `cargo build --release --locked` để đảm bảo không hồi quy recall/latency.)

---

## 4. Các bẫy kỹ thuật cần lưu ý & Điều kiện Re-plan

- **Bẫy 1 (500-LOC Hard Gate)**: `hygiene_check.sh` fail cứng nếu bất kỳ file `.rs` nào > 500 dòng. Kiểm tra `wc -l src/**/*.rs tests/**/*.rs` trước khi chạy gate cuối.
- **Bẫy 2 (`tree-sitter-html` version compatibility)**: `tree-sitter-html 0.23.2` dùng `tree-sitter-language 0.1` giống `tree-sitter-typescript 0.23.2` đang chạy ổn với `tree-sitter 0.25.10`. Kiểm tra `cargo check` ngay ở Phase 0; nếu xảy ra xung đột FFI/ABI, kiểm tra version tương thích trước khi viết extractor.
- **Bẫy 3 (Inline `<script>`/`<style>` line numbers)**: `tree-sitter` trả về row 0-based tính từ đầu `raw_text`, nên bắt buộc cộng `raw_text.start_position().row` vào mọi symbol (`line_start`, `line_end`), `CallSite.line`, `ImportEdgeCandidate.line`, `Assignment.site_line`, `SelfField.site_line`, `ArrowParam.{start_line,end_line}`, `WebRef.line`.
- **Bẫy 4 (`eg build` incremental fast path)**: Khi carry forward file cũ, `CarriedSymbol` và `SymbolKind::parse` phải xử lý sạch 3 kind mới `Element`/`Selector`/`StyleVar`. Kiểm tra incremental rebuild sau sửa 1 file `.html` hoặc `.css`.
- **Bẫy 5 (`tests/scripts/hygiene_check.sh` rule 4)**: Mọi file `.css` tracked trong repo đều bị quét cân bằng comment `/* */` và ngoặc `{ }` — nếu thêm fixture `.css` thật trên đĩa phải giữ CSS hợp lệ (ưu tiên inline string trong Rust test như `tests/fixtures/typescript.rs`).

**Dừng và hỏi lại owner nếu**:
1. `tree-sitter-html` hoặc `tree-sitter-css` kéo thêm dependency bất thường ngoài hệ sinh thái `tree-sitter*` / `cc`.
2. Việc drop `is_builtin` cho attribute calls làm fail bất kỳ assertion hiện có nào trong `tests/` hoặc `bench/run.py` mà không rõ hành vi mong muốn.
3. `tree-sitter-javascript 0.25.0` báo parse error cho cú pháp `import x from './a.json' with { type: 'json' }` (cần xác nhận phương án nâng version grammar hoặc xử lý riêng).
