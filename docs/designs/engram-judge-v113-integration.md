# Design Spec: engram Integration with engram-judge v1.1.3

Date: `2026-12-14`
Base commits: `engram` `2ba7b4c` (`v1.3.9`) | `engram-judge` `ee13817` (`v1.1.3`)
Status: Approved Architecture (Ready for Execution)

---

## 1. Context & Empirical Baseline

`engram-judge` `v1.1.3` introduces a multi-language registry (`index.json`), INT8 lazy token embeddings (`TokEmbeddings::Int8`), batched Metal SWA SDPA, per-language `max_len` and `threshold`, an `embed` subcommand (`384-d` L2-normalised vectors), and a persistent `serve` pipe that routes `"language"` per request line.

### 1.1 `engram-judge` v1.1.3 Benchmarks (Apple M3 Metal, `f16` compute)

| Language | Checkpoint | Disk (MB) | Peak RSS (MB) | p50 (ms/pair) | p95 (ms/pair) | `max_len` | `threshold` | Quality Metrics |
|---|---|---|---|---|---|---|---|---|
| `python` | `engram/python-6l` | `30.74` | `125.8` | `9.6` | `22.8` | `512` | `0.52` | `s1_multilang` AUC `0.9893`, F1 `0.9417` |
| `rust` | `engram/rust-6l` (`KD-6L-BI`) | `29.28` | `124.6` | `41.4` | `59.4` | `2048` | `0.53` | `s1_balanced` AUC `0.9414`, F1 `0.8841`; `s4_rust_control` AUC `0.9985`; `s2_rust_mutants` AUC `0.6573` |

### 1.2 `engram` v1.3.9 Corpus Sizing Baseline

- `engram` self-index: `239` files, `2,498` symbols, `1,262` production functions/methods (`is_test = 0`).
- Storage cost for `384-d` `f16` vectors: `768 B/symbol` (~`0.97 MB` for `1,262` symbols; ~`3.8 MB` for `5,000` symbols).

---

## 2. Current Integration Gaps

| Gap | Location | Current Behaviour | Impact with `v1.1.3` |
|---|---|---|---|
| Binary version drift | `~/.cargo/bin/eg-judge` | Local binary is `v1.1.2` | Lacks `TokEmbeddings::Int8` and per-language `max_len=2048` |
| Legacy model path | `src/query/reuse/judge.rs:224-243`, `scripts/install.sh:96-135` | Hardcodes `$EG_JUDGE_MODEL` / `~/.engram/judge/model/lazy.json` | `eg reuse --judge` fails with `judge unavailable` on `~/.engram/judge/models/index.json` |
| Missing language routing | `src/query/reuse.rs:84-100`, `src/query/reuse/judge.rs:293-297` | `ReuseCandidate` drops `LangFamily`; spawns 1 checkpoint with `--recipe` | Rust/TS/JS pairs are mis-scored by the Python checkpoint or rejected |
| Cold-start subprocesses | `src/query/reuse/judge.rs:281-306` | One-shot `eg-judge similarity --stdin` per `reuse --judge` call | Pays Metal cold-start on every MCP `reuse` call and spawns per language |
| Narrow arbitration & silent scores | `src/query/reuse/judge.rs:182-190`, `src/query/reuse/judge/verdict.rs:64-76` | Excludes `Medium` (D1/D2/D4); discards `similarity`; caps batch at `40` / `256 KiB` | Misses false positives in `Medium`; `--explain` omits `judge_sim` |
| Incomplete cache key | `src/query/reuse/judge.rs:386-399` | Hashes `model_dir + lazy.json + text_a + text_b` | Changing `threshold`/`max_len` in `index.json` or swapping `model.safetensors` serves stale verdicts |
| No Type-4 clone recall | `src/query/reuse/detectors.rs` | D1–D4 rely solely on callee and identifier-token overlap | Semantically identical functions with renamed identifiers and distinct callees go undetected |
| Zero operational diagnostics | `src/doctor.rs:79-126` | `eg doctor` does not inspect `eg-judge` binary, registry, or cache | Users cannot diagnose stale binaries or missing language checkpoints |

---

## 3. Non-Negotiable Invariants & Locked Decisions

### 3.1 Repository Invariants (`AGENTS.md`)

- **Local-First & Zero Network**: Zero outbound network calls, zero sockets, zero background daemons, zero file watchers, zero Git hooks, zero Python runtime dependencies.
- **Write Confinement**: Filesystem writes/deletes live strictly in `src/db.rs`, `src/doctor.rs`, `src/journal.rs`, `src/build.rs` (`db_new_path`), and `src/db/memory_store.rs`, enforced by `tests/scripts/write_path_check.sh`.
- **Rust & Hygiene**: MSRV `1.90` (`edition = "2021"`), zero `unsafe` in `src/` or `tests/`, hard `500` LOC cap per `.rs` file, zero new crates without `tests/scripts/allowlist.txt` sync, zero personal paths or emojis (`tests/scripts/hygiene_check.sh`).
- **Clean-Break Schema**: `SCHEMA_VERSION` bump `15 -> 16` in `schema/index.sql` and `src/extract.rs` exits `5` on skew with zero in-place migration or legacy adapters.

### 3.2 Locked Architecture Decisions

| Decision | Choice | Summary |
|---|---|---|
| Scope | **B3 (Opt-in `eg build --embed` + D5)** | `SCHEMA_VERSION = 16` adds `symbol_embeddings` (`f16`, `768 B/symbol`). Unlocks repo-wide D5 Type-4 clone detection in `eg reuse --judge` while keeping default `eg build` (`< 1 ms` incremental) untouched. |
| Embedding Lifecycle | **Carry-Forward + Lazy On-the-Fly** | Default `eg build` never spawns `eg-judge`; it carries forward unchanged rows from `prep.old`. `eg reuse --judge` embeds missing/edited target functions on the fly. `eg build --embed` fills all missing/stale Python+Rust vectors. |
| Process Transport | **A3 (Unified `eg-judge serve`)** | One `JudgeSession` (`eg-judge serve`) handles both `embed` and `similarity` and switches `python`/`rust` per line. CLI runs open-use-close per command; `eg mcp` holds `Option<JudgeSession>` lazily and closes on EOF. |
| Arbitration & Tiering | **C1+ (Expanded Gray Zone, `Medium` Ceiling)** | Judge `Low`, `Provisional`, and `Medium` across D1–D4 (never `High`). Cap promotion at `Medium` (preserving `reuse-allow/` suppression, especially given `s2_rust_mutants` AUC `0.6573`). Emit `D5` at `Medium`. Show `judge_sim=<score>` in `--explain`. |
| Query Surface | **D5 Only (YAGNI)** | Use `symbol_embeddings` strictly for `D5` in `eg reuse --judge` and `eg build --embed` (`hidden` in `eg mcp --compact`). |
| Registry & Migration | **Clean-Break** | Replace `$EG_JUDGE_MODEL` / `~/.engram/judge/model/lazy.json` and auto-`--recipe` with `$EG_ENGRAM_MODELS` -> `~/.engram/judge/models/index.json`. Skip `TsJs`/`Other` explicitly. |

### 3.3 Explicit Non-Goals

- **No `eg mem` semantic scoring**: `python-6l` and `rust-6l` are code-to-code bi-encoders, not natural-language prose encoders. Keep FTS5 + token overlap for memory retrieval.
- **No `eg search --semantic`**: Natural-language queries to code embeddings are out of distribution for `python-6l`/`rust-6l`.
- **No out-of-distribution language scoring**: Do not route `TsJs` or `Other` files to `python-6l`. Report skipped unsupported-language counts explicitly on stderr.

---

## 4. Detailed Technical Design

### 4.1 Registry Resolution & Cache Key Contract

1. **Registry root resolution** (`src/query/reuse/judge/registry.rs`):
   - Resolve `EG_ENGRAM_MODELS` if non-empty, else `$HOME/.engram/judge/models`.
   - Require `<root>/index.json` (`schema == 1`, non-empty `languages` map).
   - Parse each entry:
     ```rust
     pub(super) struct LanguageSpec {
         pub(super) dir: String,
         pub(super) checkpoint: Option<String>,
         pub(super) threshold: Option<f32>,
         pub(super) max_len: Option<usize>,
     }
     ```
   - Resolve relative `dir` under `<root>` and verify `<dir>/model.safetensors` (or `<dir>/config.json`) exists before marking that language available.
   - `is_available()` reads `index.json` directly in Rust without spawning `eg-judge`.

2. **Language mapping**:
   - `LangFamily::Python` -> `Some("python")`
   - `LangFamily::Rust` -> `Some("rust")`
   - `LangFamily::TsJs | LangFamily::Other(_)` -> `None` (unsupported)

3. **Model stamp & cache key** (`pair_key` and `symbol_embeddings.model_stamp`):
   - Compute `model_stamp(root, lang_name, spec)` from:
     - `lang_name`
     - `checkpoint` (or `dir`)
     - `threshold` (4 decimal places) and `max_len` (default `512`)
     - `(len, mtime_nanos)` of `<root>/index.json` and `<lang_dir>/model.safetensors` (plus `<lang_dir>/lazy.json` if present)
   - Hash `model_stamp` with `text_a` and `text_b` using `fnv1a64` for `.engram/judge-cache.jsonl` keys. Store `similarity` and `threshold` alongside `decision` in cached JSON lines so `--explain` works on cache hits.

### 4.2 Unified `JudgeSession` (`eg-judge serve`)

Implement in `src/query/reuse/judge/client.rs`:

1. **Spawn configuration**:
   - Binary discovery: `EG_JUDGE_BIN` -> `PATH` -> `~/.cargo/bin/eg-judge`.
   - `env_clear()`, preserving `HOME` and `EG_ENGRAM_MODELS` (set to resolved registry root).
   - Unix `process_group(0)` so timeouts terminate the entire child group via `kill_group`.
   - Command: `eg-judge serve` (inherits `v1.1.3` defaults: `--dtype f16`, `--device auto`, per-language `max_len` and `threshold` from `index.json`).

2. **Wire protocol (NDJSON, `256 KiB` line cap)**:
   - Similarity request: `{"language":"python","text_a":"...","text_b":"..."}`
   - Similarity response: `{"decision":"duplicate|distinct|error","similarity":0.842,"threshold":0.52,"latency_ms":8.3,"device":"metal","language":"python"}`
   - Embed request: `{"language":"rust","text":"..."}`
   - Embed response: `{"dim":384,"device":"metal","checkpoint":"engram/rust-6l","embedding":[...],"language":"rust"}`
   - Pre-flight guard: if serialized line length `> 256 * 1024` bytes, skip sending that item (`skipped_oversized += 1`) instead of triggering a pipe error.

3. **Lifecycle & fault tolerance**:
   - **CLI**: `JudgeSession` is created lazily only when at least one uncached `similarity` or `embed` request is needed, and dropped (closing stdin -> EOF -> child `wait()`) before the command returns.
   - **MCP (`eg mcp`)**: `McpState` (`src/mcp.rs`) owns `judge: Option<JudgeSession>`, passed through `service::execute` / `QueryCtx` (or a thin `&mut Option<JudgeSession>` parameter on `build` and `reuse`).
   - **Timeouts**: `20 s` deadline on the first request for a language (covers lazy Metal shader compilation and weight load), `5 s` on subsequent warm requests.
   - **Auto-respawn**: On broken pipe, unexpected EOF, or timeout, `JudgeSession` kills the child group, clears state, respawns once, and retries the current line once; if the retry fails, it returns `None` and degrades gracefully to static output.

```mermaid
sequenceDiagram
    participant Caller as "CLI / McpState"
    participant Session as "JudgeSession (client.rs)"
    participant Pipe as "eg-judge serve (stdio)"
    Caller->>Session: "embed(lang, body) or similarity(lang, a, b)"
    alt "Not yet spawned"
        Session->>Pipe: "spawn eg-judge serve (env_clear + EG_ENGRAM_MODELS)"
    end
    Session->>Pipe: "NDJSON line (<= 256 KiB) + flush"
    Pipe-->>Session: "NDJSON verdict / embedding (20s cold / 5s warm)"
    alt "Broken pipe or timeout (1st attempt)"
        Session->>Pipe: "kill_group + respawn once + retry line"
    end
    Note over Caller,Pipe: "CLI drops Session at end of command; MCP drops Session on EOF"
```

### 4.3 Schema v16 (`symbol_embeddings`) & IEEE-754 `f16` Codec

1. **Schema updates** (`schema/index.sql`, `schema/indexes.sql`, `src/extract.rs`):
   - Bump `SCHEMA_VERSION` from `15` to `16`.
   - Add table to `schema/index.sql`:
     ```sql
     CREATE TABLE symbol_embeddings(
         symbol_id INTEGER PRIMARY KEY REFERENCES symbols(id),
         lang TEXT NOT NULL,
         model_stamp TEXT NOT NULL,
         body_hash INTEGER NOT NULL,
         dim INTEGER NOT NULL,
         vec BLOB NOT NULL
     );
     ```
   - Add secondary index to `schema/indexes.sql`:
     ```sql
     CREATE INDEX symbol_embeddings_lang ON symbol_embeddings(lang, model_stamp);
     ```

2. **Body hashing & carry-forward across atomic rebuilds**:
   - Critical constraint: `eg build` replaces `.engram/index.db` atomically (`index.db.new` -> rename), assigning fresh `symbols.id` values on every non-no-op build.
   - Therefore, carry-forward MUST join `prep.old` rows by stable identity `(file_path, qualname, lang, body_hash, model_stamp)`, NOT by `symbol_id`.
   - `body_hash`: FNV-1a 64-bit hash (`crate::hash::fnv1a64`) of the exact extracted source slice `lines[line_start..=line_end]` (with `\n` normalization).
   - **Carry-forward order in `src/build/plan.rs`**: `finish_index` currently drops `prep.old` before calling `write_index` (required on Windows before `publish_new_index`). Read carried-forward embedding rows from `prep.old` into memory (`Vec<CarriedEmbedding>`) *before* `drop(prep.old.take())`, then match them against newly inserted `(file_path, qualname)` symbols during `write_index`.
   - **No-op fast path (`src/build/plan.rs:no_op_line`)**:
     - When `--embed` is `false`: unchanged (no-op fast path behaves identically to `v1.3.9`).
     - When `--embed` is `true`: if any eligible Python/Rust production symbol (`is_test = 0`, `kind IN ('function', 'method')`, effective lines `>= 5`) lacks a row in `symbol_embeddings` matching the current `model_stamp`, bypass the no-op fast path and run incremental embedding fill.

3. **Pure-Rust `f16` codec (`src/query/reuse/judge/f16.rs`)**:
   - ~35 LOC, zero `unsafe`, zero external crates (`tests/scripts/allowlist.txt` unchanged).
   - `encode_f16_le(vec: &[f32]) -> Vec<u8>` (768 bytes for 384-d).
   - `dot_f16_le(a: &[u8], b: &[u8]) -> f32` (computes dot product directly from little-endian `u16` pairs without allocating intermediate `Vec<f32>`).
   - Unit test verifying round-trip cosine error `< 1e-3` on L2-normalised 384-d vectors.

### 4.4 `D5` Semantic Clone Detector & Upgraded D1–D4 Arbitration

1. **`ReuseCandidate` & `DetectorId` updates** (`src/query/reuse.rs`, `src/query/reuse/detectors.rs`):
   - Add `pub lang: LangFamily` and `pub judge_similarity: Option<f32>` to `ReuseCandidate`.
   - Add `DetectorId::D5` (`"D5"`).
   - `hint_line()` for `D5`: `"symbol '{}' is semantically similar to existing '{}' {}"` (with `([callers=N] in file:line)` tail).
   - `sort_rank()` for `D5`: `judge_similarity.map(|s| (s * 100.0).round() as u64).unwrap_or(0)`.
   - `format_text(explain = true)`: append `judge_sim={sim:.3}` when `judge_similarity` is `Some(sim)`.

2. **D1–D4 Arbitration Expansion** (`src/query/reuse/judge.rs`, `verdict.rs`):
   - `MAX_JUDGED = 100` (up from `40`).
   - `is_judgeable(c)`: `c.confidence != ReuseConfidence::High && matches!(c.confidence, ReuseConfidence::Low | ReuseConfidence::Provisional | ReuseConfidence::Medium)`.
   - Partition judgeable pairs into:
     - Supported languages (`python`, `rust` present in registry `index.json`) -> judged via `.engram/judge-cache.jsonl` + `JudgeSession`.
     - Unsupported / uninstalled languages -> untouched, counted in `skipped_lang`.
   - `apply_verdicts`:
     - `Distinct` -> reject candidate (`reject_indices`).
     - `Duplicate` -> store `judge_similarity = Some(sim)`; if canonical is fresh (`!StaleIndex && !UnsafePath`) and `confidence.rank() < Medium.rank()`, promote to `Medium` (never `High`).

3. **`D5` Semantic Clone Pipeline** (`src/query/reuse/detectors/d5.rs`):
   - Runs inside `judge::apply` *after* D1–D4 verdicts (and only when `opts.judge == true` and `symbol_embeddings` has rows or target symbols are eligible).
   - **Target eligibility**:
     - Target is in `scope`, `is_test == 0`, `kind IN ('function', 'method')`, `line_end - line_start + 1 >= 5`.
     - Target language (`python` or `rust`) is installed in `index.json`.
     - Target does not already have a surviving `High`-confidence candidate from D1–D4.
   - **Target vector acquisition**:
     - Read `(body_hash, vec)` from `symbol_embeddings` if present and `body_hash` + `model_stamp` match current disk source; otherwise compute on the fly via `JudgeSession::embed(lang, body)`.
   - **Vector scan & guards**:
     - Load all `symbol_embeddings` rows for `(lang, model_stamp)` joined with `symbols` (`id, qualname, file_path, line_start, line_end, inbound_callers`).
     - Apply standard guards before scoring: `cand.id != target.id`, non-overlapping same-file spans, `!GUARD-COMP` (neither calls the other in `edges`), `is_more_canonical(cand, target)`, and not in `reuse-allow/` allowlist.
     - Compute `raw_cos = dot_f16_le(target_vec, cand_vec)`. Filter `raw_cos >= lang_threshold` and take top `K = 3` per target.
   - **Authoritative verification**:
     - Send top-`K` pairs `(target_body, cand_body)` through `JudgeSession::similarity(lang, ...)` (using `.engram/judge-cache.jsonl` first). This guarantees `engram-judge`'s exact `syntax_factor` and calibrated `threshold` govern the verdict without duplicating `syntax_factor` in `engram`.
     - Accept the highest-`similarity` verified `duplicate` (with `freshness` check applied) as a `DetectorId::D5` candidate at `ReuseConfidence::Medium`.

### 4.5 `eg doctor` & `scripts/install.sh`

1. **`eg doctor` (`src/doctor.rs`)**:
   - Add read-only `judge_report_line(root, &conn) -> String` (never aborts `eg doctor`):
     - Reports binary path + version (`eg-judge --version`, warning if `< 1.1.3` or missing).
     - Reports registry root (`index.json`), installed languages (`python [max_len=512, t=0.52]`, `rust [max_len=2048, t=0.53]`).
     - Reports `symbol_embeddings` coverage (`N/M` eligible Python+Rust functions embedded in `index.db`).
     - Reports `.engram/judge-cache.jsonl` size if present.
2. **`scripts/install.sh`**:
   - Replace `~/.engram/judge/model/lazy.json` checks with `~/.engram/judge/models/index.json`.
   - Export `EG_ENGRAM_MODELS="$HOME/.engram/judge/models"` (and `EG_JUDGE_BIN`) in shell rc files and MCP host `env` maps; remove `EG_JUDGE_MODEL` emission.

---

## 5. Phased Implementation Plan

### Phase 0 — Local Binary Upgrade
- Build/install `eg-judge` `v1.1.3` into `~/.cargo/bin/eg-judge` (from `engram-judge` release commit `ee13817`).
- Verify `eg-judge --version` reports `1.1.3` and `eg-judge languages` lists `python` and `rust` from `~/.engram/judge/models/index.json`.

### Phase 1 — P0: Registry, Multi-Language Routing, Cache Key & Clean-Break
- **Files**:
  - Create `src/query/reuse/judge/registry.rs` (`RegistrySpec`, `LanguageSpec`, `model_stamp`).
  - Update `src/query/reuse.rs` (`ReuseCandidate::lang`, `judge_similarity`), `src/query/reuse/detectors.rs` (`make_candidate`), `src/query/reuse/judge.rs`, `src/query/reuse/judge/verdict.rs`.
  - Update `scripts/install.sh`.
- **Tests**:
  - Update `tests/cli/judge_batch.rs` and `tests/mcp/reuse_phase.rs` to use `index.json` registry layout instead of `model/lazy.json` + `recipe.json`.
  - Add mixed-language test (`a.py` + `b.rs` + `c.ts`) verifying `python`/`rust` routing and explicit skipping of `c.ts`.
  - Add cache-invalidation test when `threshold` or `max_len` changes in `index.json`.

### Phase 2 — P1: Unified `JudgeSession`, Expanded Arbitration & `eg doctor`
- **Files**:
  - Create `src/query/reuse/judge/client.rs` (`JudgeSession` over `eg-judge serve`, `256 KiB` cap, `20s`/`5s` timeouts, 1x respawn, `kill_group`).
  - Update `src/mcp.rs` (`McpState::judge: Option<JudgeSession>`), `src/service.rs`, `src/query.rs` (`QueryCtx` or session handle).
  - Update `src/query/reuse/judge.rs` (`MAX_JUDGED = 100`, `is_judgeable` including `Medium`, `judge_sim` in `--explain`).
  - Update `src/doctor.rs` (`judge_report_line`).
- **Tests**:
  - Pipe protocol unit tests (valid `similarity`, valid `embed`, oversized line skip, broken pipe 1x respawn, MCP EOF cleanup).
  - `eg doctor` test covering present/missing/outdated `eg-judge` and registry.

### Phase 3 — P2: Schema v16, `eg build --embed`, Carry-Forward & `D5`
- **Files**:
  - Update `schema/index.sql` (`SCHEMA_VERSION = 16`, `symbol_embeddings`), `schema/indexes.sql`, `src/extract.rs` (`SCHEMA_VERSION = 16`).
  - Create `src/query/reuse/judge/f16.rs` (IEEE-754 `f32 <-> f16` codec + dot product).
  - Create `src/build/embed.rs` (incremental embedding fill + carry-forward matching).
  - Update `src/db.rs`, `src/db/inserts.rs`, `src/build.rs`, `src/build/plan.rs`, `src/build/write.rs`.
  - Update `src/cli.rs` (`Cmd::Build { embed: bool }`), `src/service/tools.rs` (`hidden(p_bool!("embed", ...))`), `src/service/args.rs`, `src/service/run.rs`.
  - Create `src/query/reuse/detectors/d5.rs` (`DetectorId::D5` scan + `JudgeSession::similarity` verification).
- **Tests**:
  - Schema skew `exit 5` test for `v15 -> v16`.
  - Carry-forward test: `eg build --embed` -> `eg build` (no `--embed`, no `eg-judge` binary) preserves unchanged vectors.
  - Type-4 clone detection test: two semantically identical Python functions with different names and callees detected by `D5` under `eg reuse --judge`.
  - Live smoke test against real `eg-judge` `v1.1.3` on `bench/corpus/python` and `bench/corpus/rust`.

### Phase 4 — Cross-Surface Sync & Final Gate (`AGENTS.md` §5, §7)
- Update `README.md`, `docs/cli-reference.md`, `docs/usage.md`, `docs/agent-integration.md`, `docs/architecture/code-index.md`, and `skills/engram-first/SKILL.md` in the same commit as CLI/MCP changes.
- Verify all `.rs` files remain `<= 500` LOC (split submodules if any file approaches `450` LOC).

---

## 6. Verification & Acceptance Criteria

Run all 6 repository gates before committing:

```sh
cargo fmt --all -- --check
cargo clippy --all-targets -- -D warnings
cargo test --locked
bash tests/scripts/allowlist_check.sh Cargo.lock
bash tests/scripts/write_path_check.sh
bash tests/scripts/hygiene_check.sh
```

### Critical Pitfalls to Guard Against
1. **`prep.old` handle lifetime on Windows**: Always extract carried-forward `symbol_embeddings` rows *before* `drop(prep.old.take())` in `src/build/plan.rs`.
2. **Write confinement (`write_path_check.sh`)**: Do not add `fs::write` or `Connection::open` outside `src/db.rs`, `src/doctor.rs`, `src/journal.rs`, `src/build.rs`, and `src/db/memory_store.rs`. All `symbol_embeddings` SQLite writes belong in `src/db.rs` / `src/db/inserts.rs`.
3. **Sub-500 LOC limit (`hygiene_check.sh`)**: `src/query/reuse/judge.rs` is already `484` lines; extract `registry.rs`, `client.rs`, `f16.rs`, and `detectors/d5.rs` cleanly from Phase 1 onward.
