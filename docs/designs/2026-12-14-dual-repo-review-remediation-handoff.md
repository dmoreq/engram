# Handoff: Dual-Repo Code & Docs Review Remediation (`engram-judge` v1.1.3 + `engram`)

Date: `2026-12-14`
Base state:
- `../engram-judge`: branch `chore/release-v1.1.3`, commit `ee13817` (clean working tree)
- `engram`: branch `chore/release-v1.3.9`, commit `2ba7b4c` (dirty working tree: `30` modified files, `7` untracked files implementing `docs/designs/engram-judge-v113-integration.md`)

Execution contract: Execute Phases 0 through 6 sequentially without stopping between phases unless blocked by an unexpected build/test failure or missing credential. Maintain MSRV `1.90` (`edition = "2021"`), zero `unsafe`, hard `<= 500` LOC per `.rs` file, zero new crates (`allowlist_check.sh`), write confinement (`write_path_check.sh`), and zero personal paths/emojis (`hygiene_check.sh`). Run all 6 repository gates at both repo boundaries before committing.

---

## 1. Complete Finding Traceability Matrix

```mermaid
stateDiagram-v2
    [*] --> Cold: JudgeSession::new
    Cold --> Warm: ServeProcess::spawn + first verdict
    Warm --> Warm: request() within timeout
    Warm --> DesyncOrTimeout: unsolicited stdout / deadline
    DesyncOrTimeout --> ForceKill: close channel + kill_group
    ForceKill --> Respawn: retry once
    Respawn --> Warm: healthy
    Respawn --> Failed: double death degrades gracefully
    Warm --> [*]: EOF clean shutdown
```

```mermaid
flowchart LR
    J[engram-judge v1.1.3] -->|serve + Metal INT8| E[engram v1.4.0]
    E -->|D5 + veto + client hardening| G[6 Repo Verification Gates]
```

| Finding | Repo | Severity | Location | Target Phase |
|---|---|---|---|---|
| `C1` | `engram` | Critical | `src/query/reuse/judge/f16.rs#L23-L26` | Phase 2 |
| `C2` | `engram` | Critical | `src/query/reuse/judge/verdict.rs#L78-L85` | Phase 2 |
| `C3` | `engram` | Critical | `src/query/reuse.rs#L264-L268`, `src/query/reuse/detectors/d5.rs#L164-L166` | Phase 3 |
| `C4` | `engram` | Critical | `src/query/reuse/detectors/d5.rs#L177-L195` | Phase 3 |
| `C5` | `engram` | Critical | `src/journal.rs#L42-L87` | Phase 2 |
| `C6` | `engram` | Critical | `src/query/reuse/judge/client.rs#L44-L106` | Phase 2 |
| `C7` | `engram` | Critical | `src/query/reuse/judge/client.rs#L209-L216` | Phase 2 |
| `C8` | Both | Critical | `../engram-judge/src/languages.rs#L62-L142`, `src/query/reuse/judge/registry.rs#L54-L125` | Phase 0, Phase 2 |
| `C9` | `engram-judge` | Critical | `../engram-judge/README.md#L40-L53,L108-L124`, `MODEL_CARD*.md`, `scripts/quantize_owl.py`, `scripts/publish_model.sh` | Phase 1 |
| `C10` | `engram` | Critical | `AGENTS.md#L39-L47`, `README.md`, `docs/cli-reference.md`, `docs/agent-integration.md`, `docs/architecture/code-index.md`, `docs/getting-started.md`, `skills/engram-first/SKILL.md` | Phase 5 |
| `I1` | `engram` | Important | `src/query/reuse/detectors/d5.rs#L66-L70`, `src/query/reuse/judge.rs#L111-L121` | Phase 3 |
| `I2` | `engram` | Important | `src/query/reuse/judge.rs#L80-L121`, `src/query/reuse.rs#L289-L322` | Phase 3 |
| `I3` | `engram` | Important | `src/build/embed.rs#L20-L23,L77-L79,L139-L149`, `src/build/plan.rs#L184-L186` | Phase 3 |
| `I4` | `engram` | Important | `src/query/reuse/detectors/d5.rs#L56-L141,L256-L356` | Phase 3 |
| `I5` | `engram` | Important | `src/build/write.rs#L18-L39`, `src/build/embed.rs#L61-L180` | Phase 3 |
| `I6` | `engram` | Important | `src/mcp.rs#L98-L139,L365-L391`, `src/query/reuse/judge/client.rs#L108-L207` | Phase 2 |
| `I7` | `engram` | Important | `src/doctor.rs#L382-L418`, `src/query/reuse/judge.rs#L224-L246` | Phase 2 |
| `I8` | `engram` | Important | `src/build/embed.rs#L45-L180`, `src/query/reuse/judge.rs#L292-L300`, `d5.rs#L260-L321`, `db/inserts.rs#L280`, `f16.rs#L67-L73` | Phase 2, Phase 3 |
| `I9` | `engram` | Important | `registry.rs#L75`, `verdict.rs#L80`, `tests/cli/judge_batch.rs#L1-L2,L140-L197`, `schema/indexes.sql#L1`, module docs | Phase 2, Phase 4, Phase 5 |
| `I10` | `engram` | Important | `scripts/install.sh#L99-L136,L291-L313,L428` | Phase 2 |
| `I11` | `engram-judge` | Important | `../engram-judge/src/languages.rs#L102-L165` | Phase 0 |
| `I12` | `engram-judge` | Important | `../engram-judge/src/run.rs#L60-L66,L94-L103`, `src/serve.rs#L77-L85` | Phase 0 |
| `I13` | `engram-judge` | Important | `../engram-judge/src/serve.rs#L56-L98,L131-L148`, `src/bi_encoder.rs#L50-L71` | Phase 0 |
| `I14` | `engram-judge` | Important | `../engram-judge/src/model/encoder.rs#L81,L236-L244`, `src/model/mod.rs#L145-L148`, `src/config.rs#L136-L144`, `src/bi_encoder.rs#L69` | Phase 0 |
| `I15` | `engram-judge` | Important | `../engram-judge/AGENTS.md#L9-L22`, `README.md#L112-L150`, `src/model/attention.rs#L21,L69`, `scripts/eval_*.py`, `src/languages.rs#L29` | Phase 0, Phase 1 |
| `I16` | Both | Important | Complexity/duplication/test gaps across `d5.rs`, `judge.rs`, `embed.rs`, `attention.rs`, `encoder.rs`, `tests/` | Phase 0, Phase 3, Phase 4 |
| `S1` | `engram` | Suggestion | `src/query/reuse/detectors/d5.rs#L145-L166`, `src/query/reuse/allowlist.rs` | Phase 3 |
| `S2` | `engram` | Suggestion | `src/query/reuse/judge/registry.rs#L127-L133`, `judge.rs#L20-L30`, `client.rs#L131-L197` | Phase 2 |
| `S3` | `engram-judge` | Suggestion | `../engram-judge/src/model/encoder.rs#L39-L148`, `src/model/attention.rs#L94-L211` | Phase 0 |
| `S4` | `engram-judge` | Suggestion | `../engram-judge/src/batch.rs#L57-L85`, `src/run.rs#L252-L264`, `src/recipe.rs#L18-L20` | Phase 0 |
| `S5` | `engram-judge` | Suggestion | `../engram-judge/MODEL_CARD_PYTHON.md#L12-L54`, `docs/reports/2026-12-14_python-rust-int8-release-benchmark.md#L17-L23` | Phase 1 |
| `S6` | `engram` | Suggestion | `.engram/memory.db.v4.bak` (expired untracked backup) | Phase 5 |
| `N1` | `engram` | Nit | `src/query/reuse/judge.rs#L206-L214` (redundant `if High` branch) | Phase 2 |
| `N2` | `engram-judge` | Nit | `../engram-judge/src/bi_encoder.rs#L157-L188` (`syntax_factor` magic tier constants) | Phase 0 |

---

## 2. Phase 0 — `engram-judge`: Security, Registry, Serve, Model & Perf Fixes

Working directory: `../engram-judge`.

### 2.1 Registry Containment & Defaults (`src/languages.rs`)
- In `Registry::load`:
  - Check `if index.schema != 1 { return Err(Error::Input(...)); }`.
  - Canonicalize `root` (`let canon_root = std::fs::canonicalize(root)...`) only when `index.json` exists.
  - Add `validate_relative_dir(canon_root: &Path, raw: &str) -> std::result::Result<PathBuf, String>`: reject empty strings, `\`, absolute paths, any component outside `Component::Normal(_) | Component::CurDir`, and verify `std::fs::canonicalize(canon_root.join(rel))?.starts_with(canon_root)`.
  - Store inferred default back: `index.default = Some(default);`.
  - Extract `validate_index(path: &Path, canon_root: &Path, index: &mut Index) -> Result<()>` so `Registry::load` stays `<= 40` LOC and nesting `<= 3`.
- In `Registry::resolve`: call `validate_relative_dir(&self.root, &spec.dir)` when `index.json` is present.
- In `Registry::describe`: add `"max_len": spec.max_len.unwrap_or(crate::bi_encoder::DEFAULT_BI_MAX_LEN)` per language entry, and return a typed `#[derive(Serialize)]` struct.
- Fix `LanguageSpec::checkpoint` doc comment (`L29`): state `"Checkpoint label metadata (registry description); EmbedVerdict echoes lazy.json checkpoint"`.

### 2.2 `run.rs` & `serve.rs` Protocol, Threshold Isolation & Memory Bounds
- In `src/run.rs`:
  - Add `pub const DEFAULT_THRESHOLD: f32 = 0.5;` and shared helpers `resolve_threshold(override_t, lang, recipe)` and `resolve_max_len(cli_max_len, lang_max_len)`.
  - Pass `recipe.threshold` (NOT `cfg.threshold`) into `ServeOptions.recipe_threshold`.
  - Wrap CLI JSON outputs with typed `#[derive(Serialize)] struct TaggedVerdict<'a, T> { language: &'a str, #[serde(flatten)] body: &'a T }` instead of `serde_json::Value` DOM mutation.
- In `src/serve.rs`:
  - Define `#[derive(Debug, serde::Deserialize)] pub struct ServeEnvelope { #[serde(default)] pub language: Option<String>, #[serde(flatten)] pub payload: ServeRequest }` and parse once in `parse_envelope(line)`; delete `requested_language`.
  - Validate `parse_envelope(line)` BEFORE calling `encoders.get(...)` so malformed/empty requests never trigger checkpoint loads.
  - Catch `encoder.similarity(...)` and `encoder.embed_verdict(...)` errors into `error_verdict(&err.to_string())` instead of `?` (never terminate `serve` on single-line inference failure).
  - Share one `DeviceChoice` across encoders and enforce LRU eviction (`const MAX_LOADED_ENCODERS: usize = 2;`) in `Encoders`: add `BiEncoder::load_on_device(model_dir, device, device_name, dtype, threshold, max_len)` in `src/bi_encoder.rs`.
  - Use `resolve_threshold` and `resolve_max_len` from `run.rs`.

### 2.3 Model Validation, Safety & Caching (`config.rs`, `bi_encoder.rs`, `model/*.rs`)
- `src/config.rs`: in `ModelConfig::load`, reject `encoder.vocab_size == 0 || encoder.hidden_size == 0 || encoder.num_attention_heads == 0 || encoder.num_hidden_layers > 256 || encoder.hidden_size.checked_mul(3).is_none() || encoder.intermediate_size.checked_mul(2).is_none()`; also require `encoder.head_dim() >= 2 && encoder.head_dim().is_multiple_of(2)`.
- `src/bi_encoder.rs`:
  - Add `pub const MAX_BI_MAX_LEN: usize = 8192;` and clamp `max_len.clamp(8, MAX_BI_MAX_LEN)`.
  - Lift `syntax_factor` thresholds into named `const LENGTH_PENALTY_TIERS` and `DIVERSITY_PENALTY_TIERS` tables.
- `src/model/mod.rs`:
  - Extract `l2_normalize(pooled: &[f32]) -> Result<Vec<f32>>` returning `Err(Error::Model("non-finite embedding values".into()))` if `!pooled.iter().all(|v| v.is_finite())`.
  - Expose shared `pub(super) fn qualify(prefix: &str, suffix: &str) -> String` and `pub(super) fn band_mask(seq: usize, radius: usize, device: &Device, dtype: DType) -> CResult<Tensor>`; reuse `qualify` in `TokEmbeddings::load` and `EncoderModel::load`.
- `src/model/encoder.rs` (currently `474` LOC — must drop well below `450` LOC):
  - In `EncoderLayer::load`: only allow absent `attn_norm` when `index == 0 && !vb.contains_tensor(&format!("{attn_norm_name}.weight"))`; otherwise propagate `FusedNorm::load(...)?` error.
  - Split `rope: RopeCache` into `local_rope: RopeCache` and `global_rope: RopeCache` via `resolve_rope_slot(...)`.
  - In `resolve_local_mask`: if cached `cap > seq`, return `mask.narrow(0, 0, seq)?.narrow(1, 0, seq)?` instead of reallocating.
  - Extract `resolve_ropes` and `dense_attention` to keep nesting `<= 3`; remove duplicate `band_mask` and `qualify` (call `super::band_mask` / `super::qualify`).
- `src/model/attention.rs`:
  - Preallocate `left_pad` and `right_pad` in `ChunkedSwa::new`; broadcast one `(1, 1, block, window)` mask instead of `heads` copies.
  - Decompose `ChunkedSwa::forward` into `partition_blocks`, `forward_interior`, `forward_edge` (`<= 40` LOC each, nesting `<= 3`).
  - Remove duplicate `band_mask` (use `super::band_mask(...).reshape((1, 1, seq, seq))`).

### 2.4 Bounded File & Stream Reads (`batch.rs`, `run.rs`, `recipe.rs`)
- `src/batch.rs`: track `payload += chunk_len` separately from `read` (which includes `\n`) so exact `cap` payload + `\n` does not trigger `exceeded = true`, and stop copying into `out` once `exceeded` is set.
- Add `read_regular_capped(path: &Path, cap: u64) -> Result<String>` (`symlink_metadata` `is_file()` + `File::open()?.take(cap + 1)`) and apply it in `run.rs#L256-L259` (`1 MiB` for `--*-file`), `recipe.rs#L18-L20`, `config.rs#L128-L131`, and `languages.rs#L82-L83` (`256 KiB` for JSON configs).

### 2.5 Phase 0 Tests
- `languages.rs`: reject `/tmp`, `../escape`, `sub\escape`, symlink escape; test Rust-only `index.json` without `"default"`; test `describe()` includes `"max_len"`.
- `serve.rs`: malformed JSON rejected before model load; inference error returns `decision: "error"` and keeps pipe alive; LRU eviction at `MAX_LOADED_ENCODERS = 2`; `python.threshold` does not leak to `rust` with `threshold: None`.
- `config.rs`: `hidden_size = 0, num_attention_heads = 0` and `num_hidden_layers = 1_000_000` return `Err(Error::Model(_))`.
- `encoder.rs`: missing `layers.1.attn_norm.weight` returns `Err`; 2-slot RoPE `Arc::ptr_eq`; `band_mask(64, 4).narrow(...)` equals `band_mask(17, 4)`.
- `model/mod.rs`: `l2_normalize` rejects `NaN`/`Inf`; F16 INT8 dequant test including `128u8` (`-128`).
- `batch.rs`: exact-cap `read_bounded` (`"abcd\n"`, `cap=4`) returns `exceeded == false`.
- `tests/cli.rs`: `serve` subprocess integration test (malformed line recovery + oversized line cap + EOF exit 0).

---

## 3. Phase 1 — `engram-judge`: Docs, Model Cards, Scripts & Reinstall

Working directory: `../engram-judge`.

1. `README.md`:
   - Fix Quick Start (`L40-L53`): write `~/.engram/judge/models/index.json`, pass `--language rust`, and update example JSON output to include `"language":"rust"` and `"threshold":0.53`.
   - Update `## Calibration` and `## Measured results` (`L108-L124,L152`): remove `owl-int4` / `.q4` and `engram` auto-`recipe.json` claims; document `index.json` + INT8 (`engram/python-6l`, `engram/rust-6l`).
   - Update `## Layout` (`L139-L155`): add `src/languages.rs` and remove deleted `eval_owl.py`, `eval_token_diff.py`, `fetch_bigclonebench.py`.
2. `AGENTS.md`: update default path (`$EG_ENGRAM_MODELS` / `~/.engram/judge/models`) at `L9` and add `languages` to subcommands at `L22`.
3. `MODEL_CARD.md` & `MODEL_CARD_PYTHON.md`:
   - Mark `MODEL_CARD.md` as superseded legacy INT4 card (`requires engram-judge <= v1.1.2`).
   - Remove `owl-int4` fallback from `MODEL_CARD_PYTHON.md#L61-L62`; align frontmatter `f1: 0.9417` with shipped INT8 P1 and label `0.9600` row as historical F16 P2.
4. `docs/reports/2026-12-14_python-rust-int8-release-benchmark.md`: split Python and Rust single-language tables (or mark `not measured` rows incomplete) per `engram-judge/AGENTS.md` §3.
5. `src/model/attention.rs#L21,L69`: remove dangling comments referencing deleted `scripts/exp/rust_parity_check.py`.
6. `scripts/`: remove `int4`/`.q4` from `quantize_owl.py` (default `--formats fp16,int8`) and `publish_model.sh` (require explicit args instead of `.models/owl-int4`); delete obsolete BigCloneBench/owl scripts `scripts/eval_owl.py`, `scripts/eval_token_diff.py`, and `scripts/fetch_bigclonebench.py`.
7. Verify Quick Start verbatim in a temp dir, run all 6 `engram-judge` gates, commit in 2 atomic commits (`fix(...)` + `docs(...)`), and reinstall `~/.cargo/bin/eg-judge` via `cargo install --path . --locked --force`.

---

## 4. Phase 2 — `engram`: Critical Correctness & Security Hardening

Working directory: `engram`.

1. `src/query/reuse/judge/f16.rs`:
   - Fix carry clobber (`L26`): `sign | (half_exp + half_mant + round_bit as u16)`.
   - In `dot_f16_le`: return `0.0` if `!va.is_finite() || !vb.is_finite() || !sum.is_finite()`.
   - Add `decode_f16_le(bytes: &[u8]) -> Vec<f32>` and `dot_f32_f16_le(a: &[f32], b: &[u8]) -> f32` for D5's hot loop.
2. `src/query/reuse/judge/verdict.rs`:
   - Clean-break: parse into typed `#[derive(Deserialize)] struct RawVerdict { decision: String, similarity: f64 }` (drop legacy `probability` alias).
   - Accept `similarity.is_finite() && (-1.0..=1.0).contains(&similarity)`.
3. `src/journal.rs`:
   - `load_judge_cache`: check `crate::db::reject_symlink(&crate::db::eg_dir(root), ".engram directory").is_err()` and read via `crate::walk::read_capped(&judge_cache_path(root), ROTATE_BYTES)`.
   - `store_judge_cache`: call `crate::db::reject_tracked_eg_dir(root)` and reuse `append_line(&dir.join("judge-cache.jsonl"), &text)` (enforces `reject_symlink`, `0o600`, and rotation).
4. `src/query/reuse/judge/client.rs`:
   - Reader thread: `mpsc::sync_channel(1)` + `reader.by_ref().take((MAX_LINE_BYTES + 1) as u64).read_until(b'\n', &mut buf)`; reject lines missing trailing `\n` or exceeding `MAX_LINE_BYTES`.
   - Writer thread: `mpsc::sync_channel::<Vec<u8>>(1)` so `request()` never blocks in `stdin.write_all` past OS pipe buffer (`16 KiB`).
   - Framing desync guard: `if self.rx.try_recv().is_ok() { self.force_kill = true; return None; }` before sending.
   - `shutdown()`: skip `400 ms` wait when `force_kill == true`; always `kill_group`, `child.kill()`, `child.wait()`, and `.join()` both `writer` and `reader` `JoinHandle`s.
   - `kill_group`: use `["/bin/kill", "/usr/bin/kill"]` absolute path with `.env_clear()`.
   - Add `last_used: Instant` and `pub(crate) fn reap_if_idle(&mut self, ttl: Duration)`; only insert into `warm_langs` when response is not `"decision": "error"`.
   - Use typed `#[derive(Serialize)]` / `#[derive(Deserialize)]` structs via one `send_json` helper; return `SendOutcome::Oversized` / `Failed` (or track `skipped_oversized`) cleanly.
5. `src/query/reuse/judge/registry.rs`:
   - Canonicalize `root` in `Registry::load` and read `index.json` with `crate::walk::read_capped(&index_path, 64 * 1024)`.
   - Validate `spec.dir`: require `spec.dir == "." || crate::query::staleness::safe_index_path(&spec.dir)`, canonicalize `canon_root.join(&spec.dir)`, and enforce `dir.starts_with(&canon_root)`.
   - Require `is_regular_file(&dir.join("model.safetensors"))` (drop root `config.json` test-overfit check).
   - Clamp `max_len` to `8..=8192`; use `symlink_metadata` (non-symlink regular file) in `file_stamp`.
6. `src/query/reuse/judge.rs`:
   - `find_bin_with`: require `is_absolute()` + `is_executable_file(&path)` (checks Unix `mode & 0o111 != 0`).
   - `read_safe_lines`: replace `std::fs::read_to_string(&canon)` with `crate::walk::read_bounded(&canon)`.
   - `ensure_session`: compare current `Registry::discover()` stamps against active `session` and replace `*session` if `index.json`/weights changed during an MCP session.
   - `is_judgeable`: drop redundant `if candidate.confidence == ReuseConfidence::High`.
   - Expose shared `pub(crate) const MIN_EMBED_LINES: usize = 5;`, `is_embeddable_span(start: i64, end: i64) -> bool`, `slice_lines(lines: &[String], start: usize, end: usize) -> Option<String>`, and `pub(crate) fn slice_safe_body(...)`.
7. `src/mcp.rs`:
   - In `run_tool_journaled` panic arm (`Err(_)`): set `*judge = None;`.
   - At top of `handle_message`: `if let Some(j) = state.judge.as_mut() { j.reap_if_idle(Duration::from_secs(300)); }`.
8. `src/doctor.rs`:
   - Replace `.output()` with `probe_judge_version(&bin)`: `.env_clear()`, `Stdio::null()` stdin/stderr, `2 s` `try_wait` timeout + `kill()`/`wait()`, `256`-byte read cap, first line + `crate::query::sanitize`, and append `[outdated: requires >= 1.1.3]` if parsed semver `< (1, 1, 3)`.
   - Compute `eligible` Python/Rust function count (`is_test = 0 AND kind IN ('function', 'method')` with `is_embeddable_span`) and display `embedded={embedded}/{eligible}`.
9. `src/db/inserts.rs`: add `WHERE se.dim > 0 AND se.dim <= 4096 AND length(se.vec) = se.dim * 2` to `load_carried_embeddings`.
10. `scripts/install.sh`:
    - Check `[[ -f "$rc" && ! -L "$rc" ]]` and write literal `export EG_JUDGE_BIN="$HOME/.cargo/bin/eg-judge"` / `EG_ENGRAM_MODELS="$HOME/.engram/judge/models"`.
    - Add `_safe_abs_env` rejecting relative paths or `\n`/`\r`/`\0`; use `json.dumps` in `_toml_escape`; quote `{shlex.quote(eg_bin)}` in Zcode hook.

---

## 5. Phase 3 — `engram`: D5 & Build-Embed Correctness, Perf & Decomposition

Working directory: `engram`.

1. **Allowlist, Freshness & Verdict Accounting (`src/query/reuse.rs`, `allowlist.rs`, `judge.rs`, `detectors/d5.rs`)**:
   - In `analyze_corpus_with`: load `let allowed = if pool.is_empty() && !opts.judge { HashSet::new() } else { allowlist::load(ctx) };`.
   - Add `allowlist::is_allowed_pair(pairs, symbol, canonical)` (no temporary `ReuseCandidate` allocation).
   - Remove silent allowlist filtering inside `d5::detect`; run `d5::detect` ONCE after D1–D4 arbitration, apply `freshness::evaluate` (propagating `?` and merging into `report.freshness`), apply `allowlist` + `opts.show_suppressed` + `counts.suppressed` uniformly across the merged pool, and count `promoted` only for D5 candidates with `confidence >= ReuseConfidence::Medium`.
   - Exclude all surviving `(symbol, file)` targets in `pool` (not just `High`) when selecting D5 targets so no duplicate `(symbol, canonical)` rows are emitted.
   - Unify D1–D4 and D5 verdict caching in one helper inside `judge.rs`: load and flush `judge-cache.jsonl` at most once per `apply`, insert into `cache` ONLY when `parse_verdict(&raw).is_some()`, and count both `sess.similarity -> None` and `{"decision":"error"}` in `reviewed` and `failed`.
2. **D5 Performance & Decomposition (`src/query/reuse/detectors/d5.rs`)**:
   - Replace both `CALLER_COUNT_SQL` correlated subqueries with one grouped query over `edges` (`GROUP BY dst_id`).
   - Select targets first (`load_targets` filtering `is_embeddable_span` and `MAX_D5_TARGETS = 40`), then query `load_embedded` filtered by `(lang, model_stamp)` (hitting `symbol_embeddings_lang` + BLOB size check) and `load_target_call_pairs` only for `<= 40` target IDs.
   - Pre-decode `target_vec` to `Vec<f32>` once per target and call `f16::dot_f32_f16_le`.
   - Use `saturating_sub`/`saturating_add` on line spans.
   - Decompose `d5::detect` into `resolve_target_vec`, `prefilter_top_k`, `verify_top_k`, `build_d5_candidate` (`<= 45` LOC each, nesting `<= 3`).
3. **Guard & Slice Deduplication (`src/query/reuse/guards.rs`, `detectors.rs`)**:
   - Extract `CanonicalKey<'a>`, `beats_canonical`, and `spans_overlap` in `guards.rs`; use them in `detectors.rs` and `d5.rs`; delete `d5::is_more_canonical_row` and `d5::slice_body` (reuse `judge::slice_safe_body`).
4. **Build Embed Transaction Ordering, Memory & Diagnostics (`src/build/write.rs`, `embed.rs`, `plan.rs`)**:
   - In `write_index`: run `embed::plan_embeddings` BEFORE `crate::db::create_fresh` / `BEGIN` (compute precomputed `sym_ids = (1..=resolution.symbols.len() as i64)`).
   - In `plan_embeddings`: group eligible symbols by `file_idx` and keep only a single file's lines in memory at a time (`<= 1 MiB`), routed through `judge::read_safe_lines` + `judge::slice_lines` + `MIN_EMBED_LINES`.
   - When `embed == false` (carry-forward), skip re-reading unchanged files that match `prep.old_map` when `lang` and `model_stamp` match.
   - Return `(Vec<SymbolEmbeddingRow>, Option<String>)` from `plan_embeddings` and emit explicit `eg: build --embed: judge unavailable: ...` / `skipped N symbol(s)` warnings on stderr (including in `no_op_line` when `embed == true` and `Registry::discover()` fails).
   - Decompose `plan_embeddings` into `try_carry_embedding` and `embed_symbol` (`<= 45` LOC each, nesting `<= 3`).

---

## 6. Phase 4 — `engram`: Regression Test Coverage

Add or update tests (all isolating `ENGRAM_GLOBAL_DIR` and using `--no-journal` where appropriate):
- `f16.rs`: `[0.4999, -0.4999, 0.12495, 0.03124, 65504.0, 65520.0, -65520.0, -0.0, NaN, subnormals]`, `dot_f16_le` with `+Inf`/`NaN`/mismatched lengths.
- `verdict.rs`: negative cosine `-0.125`, out-of-range `-1.01`/`1.01`, reject legacy `"probability"`.
- `registry.rs`: reject absolute/traversal/symlink `spec.dir` escapes, missing `model.safetensors`, schema `!= 1`, `max_len` clamping.
- `client.rs` / `judge.rs`: broken pipe 1x respawn, double death degradation, `> 256 KiB` stdout without `\n`, unsolicited stdout desync detection, `64 KiB` write to sleeping child (`sleep 60`) no deadlock, `/bin/kill` PATH-hijack defense, `reap_if_idle`.
- `journal.rs`: `.engram/judge-cache.jsonl` symlink escape defense + `> ROTATE_BYTES` cap.
- `tests/cli/judge_batch.rs`: remove obsolete `EG_JUDGE_MEM_HINT` & `"probability"` stubs; update fixtures to `model.safetensors`; add tests for `D5` + `reuse-allow/` + `--show-suppressed`, `D5` + D2 dedup, `D5` error response not cached + `failed` counter, `D5` stale canonical freshness, `eg build --embed` missing judge stderr warning, and `eg doctor` (`< 1.1.3` warning, `embedded=N/M`, timeout/sanitize).
- `tests/cli/stats.rs`: update `cuj5_previous_schema_v14_exits5` (or add `v15`) to verify `v15 -> v16` skew `exit 5`.
- `tests/mcp/reuse_phase.rs`: live `index.json` reload inside active `eg mcp`, panic resets `McpState.judge`.
- Note: `tests/cli/dashboard.rs#L154` has a pre-existing isolation bug reading `~/.engram/memory.db`; keep out of scope unless requested.

---

## 7. Phase 5 — `engram`: Cross-Surface Docs, Skill & Workspace Hygiene

1. Sync all cross-surface documentation in `engram`:
   - `AGENTS.md`: `D1–D5` (`L39`), `SCHEMA_VERSION = 16` (`L47`).
   - `README.md`: D1–D5 + `eg build --embed` (`L50,L149`).
   - `docs/cli-reference.md`: `EG_ENGRAM_MODELS` & `EG_JUDGE_BIN` in Env Vars, `--embed` in `eg build`, `--show-suppressed`/`--judge` in `eg reuse` synopsis, `judge:` line in `eg doctor`.
   - `docs/agent-integration.md`: add `embed?` to MCP `build` row (`L140`).
   - `docs/architecture/code-index.md`: document `symbol_embeddings` (schema v16) + carry-forward and add D5 row to detector table (`L149-L155`).
   - `docs/getting-started.md`: update `"four structural detectors"` (`L123`).
   - `skills/engram-first/SKILL.md`: note `eg build --embed` for D5 (`L18,L43`).
   - `schema/index.sql` & `schema/indexes.sql`: update header to `v16` and trim obsolete `v13`/`v14` changelog comments; module doc headers (`reuse.rs`, `detectors.rs`, `guards.rs`): `D1-D4` -> `D1-D5`.
   - `docs/designs/engram-judge-v113-integration.md#L17-L18`: align §1.1 numbers (`python` `9.6 ms` / `22.8 ms` / `125.8 MB`; `rust` `41.4 ms` / `59.4 ms`) with `engram-judge` `ee13817`.
2. Clean-slate data/index reset:
   - Delete any leftover `.engram/judge-cache.jsonl` if legacy `probability` entries exist, and rebuild `.engram/index.db` fresh at schema `v16` in both `engram` and `../engram-judge` via `eg build --embed` (stale `.engram/index.db`, `memory.db.v4.bak`, `memory-migration-20261208`, and `usage.log.bak-*` were already purged).

---

## 8. Phase 6 — Stacked Atomic Commits & Verification Gates

1. **Commit plan**:
   - `../engram-judge`:
     1. `fix(registry,serve,model): harden index paths, serve lifecycle, and bounds`
     2. `docs(readme,cards,scripts): remove .q4/owl-int4 and fix quick start`
   - `engram`:
     1. `feat(judge): harden JudgeSession serve client, registry routing, and doctor`
     2. `feat(reuse,build): add schema v16 symbol_embeddings and D5 clone detector`
     3. `docs(sync): update AGENTS, CLI/MCP docs, install.sh, and skill for v16/D5`
2. **Mandatory gates in BOTH repositories**:
   ```sh
   cargo fmt --all -- --check
   cargo clippy --all-targets -- -D warnings
   cargo test --locked
   bash tests/scripts/allowlist_check.sh Cargo.lock
   bash tests/scripts/write_path_check.sh
   bash tests/scripts/hygiene_check.sh
   ```
3. **Dangling-reference & contract verification**:
   ```sh
   # in ../engram-judge
   git grep -nE 'rust_parity_check|scripts/exp|judge/model\b' -- AGENTS.md README.md src/
   # in engram
   git grep -n 'SCHEMA_VERSION = 15' -- AGENTS.md docs/
   git grep -nE 'EG_JUDGE_MEM_HINT|probability|recipe pass-through' -- src/ tests/
   ```
4. **Live smoke test**: build release `eg`, run `eg build --embed`, `eg doctor`, and `eg reuse --judge --explain` against a temporary copy of `bench/corpus` using the newly reinstalled `eg-judge` `v1.1.3` and `~/.engram/judge/models`.
