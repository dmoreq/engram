# Handoff Plan: Scientific Benchmark, Defect Remediation & Report Consolidation (`engram-judge` v1.1.5 + `engram` v1.4.0 via Kaggle AI Quota)

- **Date**: `2026-12-14`
- **Target Repositories**:
  - `engram-judge`: sibling repo `../engram-judge` (branch `main`, HEAD `7e4e107`, version `1.1.5`)
  - `engram`: current repo `.` (branch `chore/release-v1.4.0`, HEAD `c398bda`, version `1.4.0`, `SCHEMA_VERSION = 16`, `MEMORY_SCHEMA_VERSION = 5`)
- **Installed Runtime Baseline**: `eg 1.4.0`, `eg-judge 1.1.5`, `~/.engram/judge/models/index.json` (`python-6l`: `max_len=512, threshold=0.52`; `rust-6l`: `max_len=2048, threshold=0.53`)
- **Kaggle Benchmarks AI Quota Baseline (`2026-12-14`)**:
  - Daily: **`$10.00` remaining** / `$10.00` (`$0.00` used)
  - Monthly: **`$75.05` remaining** / `$100.00` (`$24.95` used, refills `2027-01-08`)
- **Live Kaggle Benchmarks Proxy Models (`kaggle_benchmarks.llms`)**:
  - `anthropic/claude-sonnet-5@default`
  - `google/gemini-3-flash-preview`
  - `google/gemini-3.1-flash-lite-preview`
  - `openai/gpt-5.4-nano-2026-03-17`
  - `openai/gpt-oss-120b`
  - `qwen/qwen3-next-80b-a3b-instruct`
  - *(Additional available on proxy: `deepseek-ai/deepseek-r1-0528`, `ibm/granite-4.0-h-small`)*

> [!IMPORTANT]
> **Handoff Execution Contract (Binding for Receiving Agent)**
> 1. Execute Phases `0` through `6` sequentially without stopping between phases unless blocked by: (a) daily Kaggle quota exhaustion (`remaining < $0.50`), (b) missing credentials, or (c) an architectural decision with multiple defensible trade-offs.
> 2. Read `AGENTS.md` in **both** repositories before the first edit. Enforce all non-negotiable invariants: MSRV `1.90` (`edition = "2021"`), zero `unsafe`, hard `<= 500` LOC per `.rs` file, zero runtime Python dependencies, zero outbound network in Rust runtime, write-path confinement, allowlist sync, and zero personal paths/usernames/emojis.
> 3. **Never** print `.env` values or commit secrets, workstation paths, or internal spec labels (`P1`–`P8`, `WP-*`, `CUJ*`, `R6d`, `Amendment N`) into user-facing docs (exception: `P1` / `P2` scoring protocol definitions in `engram-judge` tables per `engram-judge/AGENTS.md` §3).
> 4. **Never** run full paid Kaggle batches before passing `$0` deterministic gates and a stratified smoke test (`<= $0.25`). Run `bench/kaggle-eval/.venv/bin/kaggle benchmarks quota --format json` before every paid batch and cap every single batch at `<= $2.00`.

---

## User Review Required

> [!NOTE]
> Confirm or adjust these two defaults before executing the handoff:
> 1. **Kaggle Quota Ceiling**: Default planned spend is **`~$9.80`** across 1–2 daily `$10.00` windows (`~$4.40` Track A `engram-judge` vs 6 LLMs + dataset build, `~$4.20` Track B `engram` v1.4.0 + `eg-judge` end-to-end & agentic eval, `~$1.20` fix-and-reverify buffer). For a strict single-day `<= $8.50` cap, run 4 models (skip `qwen3-next-80b`) in Track B2 while keeping all 6 models in Track A.
> 2. **Scope of `engram` Historical Backfill**: Phase 5 consolidates all 7 historical-to-current eras into `docs/evaluation.md` and updates `README.md` to cite bounded multi-model Kaggle evidence alongside historical Grok/OpenCode results. Confirm if `v1.3.9` `clap` should stay 4-model as recorded or spend `~$0.65` to backfill the missing `claude-sonnet-5@default` run.

---

## 1. Research Questions & Goals

This campaign prioritizes **`engram-judge` v1.1.5** first, then **`engram` v1.4.0 + `engram-judge` integration**, then full historical-to-current benchmark consolidation:

1. **RQ1 (`engram-judge` Standalone vs Kaggle Frontier & Open-Weights LLMs)**:
   On an independent, public, zero-leakage, length-deconfounded Python & Rust benchmark (`S1` semantic clones, `S4` single-site near-miss mutants, `S5` boilerplate/short controls), how does **`eg-judge` v1.1.5** (`~30 MB` INT8 on-device, `$0/call`, Apple M3 Metal + CPU) compare against **6 Kaggle-hosted LLMs** on F1, ROC-AUC, MCC, Precision, Recall, order-swap symmetry, repeatability, p50/p95 latency, Peak RSS, Disk MB, and `$/1,000 pairs`?
2. **RQ2 (`engram` v1.4.0 + `eg-judge` v1.1.5 Deterministic Repo Pipeline)**:
   On real Python (`cattrs`) and Rust (`clap`) repos with seeded Type-3/Type-4 duplicates and hard non-duplicate decoys, what precision, recall, F1, latency, RSS, and index-size deltas does **`eg build --embed` + `eg reuse --judge` (D1–D4 arbitration + D5 semantic recall)** deliver over static `eg reuse` (D1–D4 only)?
3. **RQ3 (`engram` v1.4.0 + `eg-judge` v1.1.5 Multi-Turn Agentic Anti-Reinvention)**:
   In multi-turn PR/code-authoring review via Kaggle AI quota, does `engram-judge` (`eg_reuse(judge=true)` + D5 embeddings) beat `baseline-fs` (`grep_search`/`read_file`) and `engram-static` (no `--judge`) when detecting renamed Type-3/Type-4 duplicates with zero symbol-name leakage?
4. **RQ4 (Defect Remediation & Complete Benchmark Consolidation)**:
   Fix every confirmed bug in `engram-judge`, `eg`, and the eval harness with regression tests and honest pre/post re-verification; integrate all new results into `engram-judge` (filling missing `P1` `Python S4` cells) and consolidate **all 7 historical-to-current benchmark eras** into `engram/docs/evaluation.md` and `engram/README.md`.

---

## 2. Scientific Standard & Non-Negotiable Quality Gates

Every dataset, run, and table MUST satisfy all 9 scientific criteria below. Any failure invalidates the affected slice and triggers a fix-and-rerun.

| # | Criterion | Binding Enforcement Rule |
|---|---|---|
| 1 | **Zero Data Leakage** | Extract source functions solely from pinned MIT/Apache-2.0 repos outside `engram-judge` training (`python-attrs/cattrs` + `psf/requests` for Python; `clap-rs/clap` + `BurntSushi/ripgrep` for Rust). Assert `0` raw-hash and `0` normalized-token-hash collisions against any known training/eval files. |
| 2 | **Mechanical Ground Truth** | `S1` positives MUST pass executable equivalence unit tests (`>= 5` diverse inputs/edge cases via `pytest` / `rustc --test` or `cargo test`). `S4` near-miss mutants MUST fail real unit tests while the pristine function passes. Never derive gold labels from `eg-judge` or an unverified LLM. |
| 3 | **Length Deconfounding (`engram-judge` Playbook §3)** | Compute token-length-only ROC-AUC (`abs(len_a - len_b)` and `min/max(len)`) on Python `S1` and Rust `S1`. Hard gate: **`AUC_len in [0.46, 0.54]`**. Exit non-zero and rebalance if violated. |
| 4 | **Generator Self-Preference Control** | Split `S1` positives (`60`/lang) into `natural_refactor` (`20`, zero-LLM) and `cross_family_rewrite` (`40`, generated evenly across 3 families: Anthropic, Google, OpenAI). Gate every rewrite on: (a) 100% test pass, (b) token Jaccard overlap in `[0.15, 0.55]` (genuine Type-3/Type-4, not copy-paste), (c) token length ratio `>= 0.65`. Report subgroups separately AND publish a **self-preference audit table** (each judge family's F1 on own-family vs other-family rewrites). |
| 5 | **Strict Language & Protocol Separation (`engram-judge/AGENTS.md` §3)** | Report **Python and Rust in separate columns** (never pool them into one headline average). Keep protocol labels (`P1 = cosine * syntax_factor`, `Hybrid = static veto + P1`, `LLM-Direct`) in every table header; never mix arms with different thresholds/veto rules. Mark unmeasured cells `not measured`. |
| 6 | **Statistical Inference** | Report paired **10,000-resample bootstrap 95% CIs** for F1, ROC-AUC, and paired deltas (`pp`), plus **exact McNemar's test p-values** with Holm-Bonferroni correction across multi-model comparisons. |
| 7 | **Symmetry & Repeatability Probes** | Measure **Order-Swap Flip Rate** (`(A, B)` vs `(B, A)` on stratified `n=60`: 30 Python + 30 Rust) and **3-Run Repeatability Flip Rate** (`n=40`: 20 Python + 20 Rust) across `eg-judge` and LLMs. |
| 8 | **Hardware, Cost & Runtime Honesty** | Measure `eg-judge` p50/p95 ms/pair on **both** Apple M3 Metal (`--device metal`) and CPU (`--device cpu`), both `--stdin` and persistent `serve --warmup`, Peak RSS via `/usr/bin/time -l`, and checkpoint disk MB. Log exact LLM API latency, input/output tokens, and Kaggle nanodollar cost (`$/1k pairs`). Never infer unmeasured cells. |
| 9 | **Pre/Post Fix Transparency** | If benchmarking exposes a bug in `eg-judge`, `eg`, or the harness, fix it with a regression test, re-run affected slices, and report both pre-fix and post-fix results honestly. Never tune thresholds on the benchmark test split. |

```mermaid
flowchart LR
    P0["Phase 0: Baseline Audit & Suspect Triage"] --> P1["Phase 1: Track A Zero-Leakage Py+Rs Datasets"]
    P1 --> P2["Phase 2: Track A eg-judge Metal/CPU vs 6 Kaggle LLMs"]
    P2 --> P3["Phase 3: Track B engram v1.4.0 + eg-judge D1-D5 & Agentic"]
    P3 --> P4["Phase 4: Root-Cause Fixes & Re-Verification"]
    P4 --> P5["Phase 5: Consolidate Docs & Benchmarks (Both Repos)"]
    P5 --> P6["Phase 6: 6-Gate Verification (Both Repos)"]
```

---

## 3. Kaggle AI Quota Budget Plan

Run `bench/kaggle-eval/.venv/bin/kaggle benchmarks quota --format json` before **every** paid batch. Keep every batch `<= $2.00` and save JSONL checkpoints every `20` items so interrupted runs resume cleanly without re-paying completed items.

| Phase / Experiment | Scope | Est. Calls | Est. Spend | Window |
|---|---|---:|---:|---|
| Phase 1: Cross-family `S1` rewrite generation | 3 families x 40 short functions (`max_tokens=1024`) | 120 | `$0.50` | Day 1 |
| Phase 2a: Track A smoke test | Stratified `n=16` (8 Py + 8 Rs) x 2 models | 32 | `$0.08` | Day 1 |
| Phase 2b: Track A fast/open LLMs (`480` pairs x 5 models) | `gemini-3-flash-preview`, `gemini-3.1-flash-lite-preview`, `gpt-5.4-nano-2026-03-17`, `gpt-oss-120b`, `qwen/qwen3-next-80b-a3b-instruct` | 2,400 | `$1.60` | Day 1 |
| Phase 2c: Track A frontier (`480` pairs x 1 model) | `anthropic/claude-sonnet-5@default` | 480 | `$1.70` | Day 1 |
| Phase 2d: Symmetry (`n=60` x 6) + Repeatability (`n=40` x 2 x 3) | Order invariance + determinism | 600 | `$0.55` | Day 1 |
| Phase 3a: Track B1 unmodified field-scan audit panel | `<= 60` novel D5/gray-zone pairs x 3 families | 180 | `$0.40` | Day 1 |
| Phase 3b: Track B2 `engram-eval-v3` anti-reinvention | `40` tasks (20 Py + 20 Rs) x 3 arms x 5 models (`claude-sonnet-5` on Day 2 if daily remaining `< $2.50`) | 600 | `$3.80` | Day 1–2 |
| Phase 4: Fix-and-reverify buffer (+ optional v1.3.9 `claude` fill) | Targeted post-fix re-runs | ~200 | `$1.20` | Day 2 |
| **Total Planned Spend** | **All Tracks + Probes + Re-verification** | **~4,612** | **`~$9.83`** | **<= 2 daily windows (`~$65` monthly left)** |

---

## 4. Phased Execution Plan

### Phase 0 — Environment, Baseline Sanity & Pre-Triaged Suspect Audit (`$0` Quota)

1. **Verify binaries, models, and quota**:
   ```sh
   eg --version && eg-judge --version && eg doctor
   eg-judge languages
   eg-judge device-info --language python
   eg-judge device-info --language rust
   bench/kaggle-eval/.venv/bin/kaggle benchmarks quota --format json
   ```
   - Rebuild `cargo build --release --locked` in `engram` and `../engram-judge` if release binaries lag `HEAD`.
   - Confirm all 6 target model slugs respond cleanly via a 1-prompt ping (`<= $0.02`) using `set -a; . bench/kaggle-eval/.env; set +a`.
2. **Audit 7 pre-triaged code/harness suspects** (log findings; reproduce with minimal tests before fixing in Phase 4):
   - **Suspect 1 (`engram/src/query/reuse/detectors/d5.rs#L195`) — `beats_canonical` scoped asymmetry**: When `eg reuse a_new.py --judge` checks a newly added file (0 callers) against an existing helper in `z_utils.py` (0 callers), `beats_canonical` orders by `(callers DESC, file ASC, line ASC, qualname ASC)` and skips `z_utils.py` because `"z_utils.py" > "a_new.py"`. Verify how D1–D4 handle scoped targets vs D5, and test whether scoped D5 should allow any out-of-scope canonical candidate regardless of lexical path order.
   - **Suspect 2 (`engram/src/query/reuse/detectors/d5.rs#L199`) — f16 prefilter boundary drop**: `dot_f32_f16_le` has `~1e-3` quantization error; filtering strictly at `cos >= target.threshold` can drop true clones right at the threshold (`0.5194` f16 vs `0.5202` f32) before authoritative `eg-judge` verification. Test `target.threshold - 0.005` prefilter margin.
   - **Suspect 3 (`engram/src/query/reuse/judge/client.rs` & `d5.rs`) — `> 1,500 ms` latency outliers**: In `docs/reports/2026-12-14_feature-value-audit.md`, 2 `judged=True` runs took `1,719.6 ms` and `5,710.0 ms`. Profile cold CLI vs warm `eg mcp` `JudgeSession` (`serve --warmup` vs non-warmup) and check whether `d5.rs` re-embeds unchanged targets unnecessarily.
   - **Suspect 4 (`../engram-judge/src/bi_encoder.rs` & Metal/CPU parity)**: Verify `|sim_metal - sim_cpu| <= 2e-3` across Python (`max_len=512`) and Rust (`max_len=2048`), and inspect `syntax_factor` on true short clones (`10–32` tokens) vs boilerplate.
   - **Suspect 5 (`../engram-judge/Cargo.toml#L5` & `.tmp/`)**: `Cargo.toml` still says `"and memory verdicts"` (explicit non-goal in `engram-judge-v113-integration.md` §3.3); `../engram-judge/.tmp/` holds untracked stale scratch binaries (`eg-old`, `eg-new`, `pairs.jsonl`).
   - **Suspect 6 (`bench/kaggle-eval/tasks/engram_eval_v2.py`)**: `google/gemini-3.8-flash` is replaced on proxy by `google/gemini-3-flash-preview`, and `REPORT_V2_SCALE.md` had `30–50%` JSON parse errors on Gemini Flash. Audit JSON extraction and forced-final fallback.
   - **Suspect 7 (`bench/kaggle-eval/results/eg-linux-x86_64`)**: Rebuild static musl binary from `engram` v1.4.0 if any remote Kaggle Cloud run is performed.

**Phase 0 Acceptance Criterion**: `eg doctor` clean, `eg-judge languages` returns `python` + `rust`, 6 proxy models verified live, suspect triage log written.

---

### Phase 1 — Track A Dataset Factory: Zero-Leakage Python & Rust Suite (`~$0.50` Quota)

Create a permanent, reproducible offline benchmark suite under `../engram-judge/bench/` (outside `src/`, keeping zero runtime Python and `write_path_check.sh` intact; add `bench/results/` to `../engram-judge/.gitignore`).

```text
../engram-judge/bench/
├── README.md
├── manifest.json                   # Pinned corpus commits, SHA-256, slice counts, length-AUC audit
├── datasets/
│   ├── python_s1_semantic.jsonl    # n=120 (60 pos [20 natural + 40 3-family] + 60 hard neg)
│   ├── python_s4_nearmiss.jsonl    # n=80  (40 killed AST mutants + 40 verified clone controls)
│   ├── python_s5_boilerplate.jsonl # n=40  (20 unrelated short/boilerplate + 20 true short clones)
│   ├── rust_s1_semantic.jsonl      # n=120 (60 pos [20 natural + 40 3-family] + 60 hard neg)
│   ├── rust_s4_nearmiss.jsonl      # n=80  (40 killed AST mutants + 40 verified clone controls)
│   └── rust_s5_boilerplate.jsonl   # n=40  (20 unrelated short/boilerplate + 20 true short clones)
├── scripts/
│   ├── build_datasets.py           # Deterministic extraction, test verification, length-AUC gate
│   ├── run_judge_bench.py          # Runs eg-judge (Metal/CPU, stdin/serve, Hybrid) + Kaggle LLMs
│   └── analyze_results.py          # Bootstrap CIs, McNemar p-values, symmetry, bias audit, Pareto
└── results/                        # Gitignored raw JSONL outputs & checkpoints
```

#### Dataset Construction Rules
1. **Pinned Corpora (MIT / Apache-2.0 only)**:
   - **Python**: `python-attrs/cattrs` @ `150d96fa9ed27bafd5e7be744e236e6e1efc214d` (MIT) + `psf/requests` (pin exact commit SHA, Apache-2.0).
   - **Rust**: `clap-rs/clap` @ `275db34ea9ac56b0f07bba784ab77a535bb492cc` (MIT OR Apache-2.0) + `BurntSushi/ripgrep` (pin exact commit SHA, MIT OR Unlicense).
2. **Row Schema (`*.jsonl`)**:
   ```json
   {
     "pair_id": "py-s1-001",
     "language": "python",
     "slice": "s1_semantic",
     "subgroup": "natural_refactor | cross_family_rewrite | hard_negative | mutant_arithmetic | ...",
     "generator_family": "none | anthropic | google | openai",
     "label": 1,
     "source_repo": "python-attrs/cattrs",
     "source_commit": "150d96fa...",
     "test_verified": true,
     "token_jaccard": 0.34,
     "text_a": "...",
     "text_b": "..."
   }
   ```
3. **Slice Gates (`build_datasets.py --verify`)**:
   - **`S1_semantic`** (`120` Python, `120` Rust): `20` zero-LLM `natural_refactor` + `40` `cross_family_rewrite` (`14` Anthropic, `13` Google, `13` OpenAI) positives, all `100%` passing executable unit tests (`>= 5` inputs/edge cases each), `token_jaccard in [0.15, 0.55]`, length ratio `>= 0.65`; paired with `60` same-domain, length-matched hard negatives. **Hard Gate**: length-only baseline ROC-AUC MUST lie in `[0.46, 0.54]` for BOTH Python and Rust.
   - **`S4_near_miss`** (`80` Python, `80` Rust): `40` deterministic single-site AST mutants (`+ <-> -`, `>= <-> >`, `<= <-> <`, `== <-> !=`, `and/&& <-> or/||`, constant `±1`, negated guard) confirmed to **fail** real unit tests while pristine passes (`label = 0`), plus `40` length-matched verified positive clone controls (`label = 1`, zero overlap with `S1` pairs if feasible, or explicitly noted).
   - **`S5_boilerplate`** (`40` Python, `40` Rust): `20` unrelated short/boilerplate helpers (`< 32` word tokens, `label = 0`) + `20` verified true short clones (`10–32` word tokens, `label = 1`).

**Phase 1 Acceptance Criterion**: `python3 bench/scripts/build_datasets.py --verify` exits `0` (`480` verified pairs, `0` hash collisions, `AUC_len in [0.46, 0.54]` on Python & Rust `S1`, `manifest.json` written with SHA-256 digests).

---

### Phase 2 — Track A Execution: `engram-judge` v1.1.5 vs 6 Kaggle LLMs (`~$3.93` Quota)

1. **Arms & Protocol Labeling** (never mix protocols in one unlabelled table):
   - **`eg-judge v1.1.5 (INT8, Metal, P1)`**: Default `f16` compute, `python-6l` (`max_len=512, t=0.52`), `rust-6l` (`max_len=2048, t=0.53`). Benchmark both `similarity --stdin` and persistent `serve --warmup`.
   - **`eg-judge v1.1.5 (INT8, CPU, P1)`**: `--device cpu` across all `480` pairs; assert Metal-vs-CPU parity (`max |delta|`).
   - **`eg-judge v1.1.5 + Static Typed Veto (Metal, Hybrid)`**: Clearly separated protocol row combining `P1` with deterministic single-site operator/literal veto (`engram` near-miss boundary), proving how the hybrid stack behaves on `S4` without disguising `P1`'s standalone pooling floor.
   - **6 Kaggle Proxy LLMs (`LLM-Direct`)**: `anthropic/claude-sonnet-5@default`, `google/gemini-3-flash-preview`, `google/gemini-3.1-flash-lite-preview`, `openai/gpt-5.4-nano-2026-03-17`, `openai/gpt-oss-120b`, `qwen/qwen3-next-80b-a3b-instruct`.
     - Run locally via `bench/kaggle-eval/.venv/bin/python` + `kaggle_benchmarks` SDK (`set -a; . bench/kaggle-eval/.env; set +a`), `reasoning="low"`, `max_output_tokens=256`, identical prompt template, strict JSON response `{"decision": "duplicate" | "distinct", "score": <float 0..1>}`.
     - Log per-pair: `decision`, `score`, `latency_ms`, `input_tokens`, `output_tokens`, `cost_nanodollars`, `parse_error`.
2. **Execution Sequence**:
   - Step 2.1 (`$0`): Run `eg-judge` Metal (`--stdin` + `serve --warmup`), `eg-judge` CPU, and `Hybrid` on all `480` pairs; measure Peak RSS via `/usr/bin/time -l` and checkpoint directory disk MB.
   - Step 2.2 (`<= $0.10`): Smoke test stratified `n=16` (`8` Py + `8` Rs) on `gpt-5.4-nano` and `gemini-3-flash-preview`; verify `0%` parse errors and valid cost telemetry.
   - Step 2.3 (`~$3.30`, batched `<= $2.00`/batch with 20-row JSONL checkpoints): Run all 6 LLMs on all `480` pairs.
   - Step 2.4 (`~$0.55`):
     - **Order-Swap Symmetry Probe**: Re-run stratified `n=60` (`30` Py + `30` Rs) with `(text_b, text_a)` swapped across `eg-judge` + all 6 LLMs.
     - **Repeatability Probe**: Run 2 additional passes on stratified `n=40` (`20` Py + `20` Rs) for `eg-judge` + 3 LLMs (`claude-sonnet-5`, `gemini-3-flash-preview`, `gpt-5.4-nano`).
   - Step 2.5 (`$0`): Run `bench/scripts/analyze_results.py` to produce:
     - Main comparison matrix (separate Python & Rust columns per `engram-judge/AGENTS.md` §3: `Python S1`, `Python S4`, `Python S5`, `Rust S1`, `Rust S4`, `Rust S5`, `p50/p95 ms`, `Peak RSS`, `Disk`, `$/1k pairs`).
     - 10,000-resample paired bootstrap 95% CIs + Holm-Bonferroni corrected McNemar p-values (`eg-judge` vs each LLM).
     - `Natural` vs `Cross-Family Rewrite` subgroup breakdown + **Generator Self-Preference Audit Table**.
     - Symmetry flip rate & repeatability flip rate table.

**Phase 2 Acceptance Criterion**: `480/480` pairs scored across all arms, `< 2%` JSON parse errors, zero crashes, all statistical/symmetry/bias tables generated cleanly.

---

### Phase 3 — Track B Execution: `engram` v1.4.0 + `engram-judge` v1.1.5 End-to-End & Agentic Benchmark (`~$4.20` Quota)

#### Track B1 — Deterministic Repo-Scale `eg reuse` Pipeline (`$0.40` Quota)
1. **Controlled Seeded Benchmark (`cattrs` Python + `clap` Rust, `$0` quota)**:
   - On isolated copies (`--no-journal`, empty `ENGRAM_GLOBAL_DIR`), inject `20` verified Type-3/Type-4 duplicates (renamed identifiers + distinct callees so static D1–D4 miss them) + `20` hard non-duplicate decoys into new files (deliberately placing half in paths sorting *before* canonical files like `a_probe_new.py` / `a_probe_new.rs` to test Suspect #1 `beats_canonical`!).
   - Measure 3 arms on identical scoped and repo-wide scans:
     - **Arm 1**: `eg reuse` (static D1–D4 only)
     - **Arm 2**: `eg reuse --judge` (D1–D4 arbitration, without `eg build --embed`)
     - **Arm 3**: `eg build --embed` + `eg reuse --judge` (full v1.4.0 D1–D4 + D5 semantic clone recall)
   - Measure separately for Python (`cattrs`) and Rust (`clap`): Precision, Recall, F1, D1–D4 gray-zone FP reject rate, D5 Type-4 recall, `eg build` vs `eg build --embed` wall time, incremental carry-forward build time, `.engram/index.db` size delta (MB), `symbol_embeddings` coverage (`N/M`), cold vs warm `eg mcp` `JudgeSession` latency, warm `.engram/judge-cache.jsonl` latency, and Peak RSS.
2. **Unmodified Real-Repo Field Scan (`cattrs`, `clap`, `engram`, `~$0.40` quota)**:
   - Run `eg build --embed` + `eg reuse --judge --explain --limit 50` on unmodified `cattrs`, `clap`, and `engram`.
   - Independently audit up to `60` newly surfaced `D5` and D1–D4 judge-arbitrated pairs using a blind **3-family Kaggle LLM majority-vote panel** (`claude-sonnet-5`, `gemini-3-flash-preview`, `gpt-5.4-nano`) + manual spot-check of all split votes. Report strictly as **panel-audited field precision**.

#### Track B2 — Multi-Turn Agentic Anti-Reinvention Benchmark (`engram-eval-v3`, `~$3.80` Quota)
1. Create `bench/kaggle-eval/tasks/engram_eval_v3_reuse.py` (leave `engram_eval_v2.py` untouched) + ground-truth bundle (`20` Python `cattrs` + `20` Rust `clap` tasks = `40` total: `14` true Type-3/Type-4 duplicates with non-overlapping names + `6` clean novel helpers per repo).
2. Each episode gives the agent a newly proposed helper in a diff (zero leakage of canonical name/file) and asks for `{"has_duplicate": bool, "canonical_file": str|null, "canonical_symbol": str|null}`.
3. Compare **3 matched arms** (`MAX_TURNS=8`, `MAX_OUTPUT_TOKENS=2048`, `reasoning="low"`, identical sandbox caps, running locally with real Apple M3 Metal `eg 1.4.0` + `eg-judge 1.1.5` against the Kaggle Model Proxy):
   - `baseline-fs`: `grep_search`, `find_files`, `read_file`
   - `engram-static`: `baseline-fs` + compact `eg_*` tools (`eg_search`, `eg_context`, `eg_symbols`, `eg_reuse` without `--judge`)
   - `engram-judge`: `baseline-fs` + compact `eg_*` tools with **`eg_reuse(judge=true)`** on pre-embedded v1.4.0 index (`D1–D4` + `D5`)
4. Run a `16`-row smoke test (`<= $0.15`) first (`0%` crashes, `< 2%` parse errors).
5. Run full `40 x 3 = 120` episodes/model across 5 models (`gemini-3.1-flash-lite-preview`, `gpt-5.4-nano-2026-03-17`, `gpt-oss-120b`, `gemini-3-flash-preview`, `anthropic/claude-sonnet-5@default`), respecting the `$2.00`/batch cap and `$10.00`/day ceiling.
6. Compute exact-match accuracy, paired 95% bootstrap CIs, W/T/L, cumulative input tokens, turns, `eg_share`, `$/pass`, and exhaustion rate, reported **separately for Python (`cattrs`) and Rust (`clap`)** plus pooled 2-repo CIs.

**Phase 3 Acceptance Criterion**: Track B1 seeded + field-scan tables and Track B2 `600`-run multi-turn summary complete with `0%` sandbox crashes and `< 2%` parse errors.

---

### Phase 4 — Root-Cause Bug Fixes & Re-Verification (`~$1.20` Buffer)

1. **Fix confirmed `engram` v1.4.0 defects**:
   - Remediate any confirmed bug from Phase 0 / Phase 3 (e.g., `d5.rs` scoped `beats_canonical` asymmetry, f16 prefilter margin, `JudgeSession` warmup/latency outliers).
   - Add positive AND negative regression tests in `tests/cli/` or `tests/mcp/`.
2. **Fix confirmed `engram-judge` v1.1.5 defects**:
   - Update `../engram-judge/Cargo.toml` line 5 description (`"Offline semantic judge for engram gray-zone code similarity and embedding tasks."`).
   - Remediate any confirmed parity, `syntax_factor`, or `serve` edge-case bug with unit + synthetic E2E tests.
   - Clean up expired untracked scratch files in `../engram-judge/.tmp/` (confirm untracked + `> 24h` before deleting).
3. **Fix confirmed `bench/kaggle-eval/` harness defects**:
   - Harden JSON extraction / forced-final parsing to keep Gemini Flash parse errors `< 2%`.
   - Rebuild `bench/kaggle-eval/results/eg-linux-x86_64` for `engram` v1.4.0 if any remote Kaggle Cloud run is executed.
4. **Re-Verify Affected Slices**:
   - Re-run every benchmark slice impacted by a code fix; record both pre-fix and post-fix metrics transparently in the reports.

**Phase 4 Acceptance Criterion**: Every confirmed bug has a minimal fix, passing regression tests, and re-verified post-fix benchmark numbers.

---

### Phase 5 — Benchmark & Documentation Consolidation (Both Repositories)

#### 5.1 `engram-judge` (`../engram-judge`)
1. **`bench/`** (`[NEW]`): Commit `README.md`, `manifest.json`, `datasets/*.jsonl`, and `scripts/*.py` (keep `bench/results/` gitignored).
2. **`docs/reports/2026-12-14_kaggle-llm-head-to-head-benchmark.md`** (`[NEW]`): Full scientific report following `engram-judge/AGENTS.md` §3 verbatim (Python & Rust separate columns, `S1`/`S4`/`S5`, 95% CIs, McNemar p-values, symmetry & repeatability, self-preference audit, Metal + CPU p50/p95, Peak RSS, Disk MB, `$/1k pairs` Pareto frontier, pre/post fix log).
3. **`docs/models/python-6l.md`** (`[MODIFY]`): Fill `Python S4` under `P1` (replacing `not measured`), refresh v1.1.5 metrics, link to the head-to-head report.
4. **`docs/models/rust-6l.md`** (`[MODIFY]`): Refresh v1.1.5 metrics (`S1`, `S4`, `S5`, Metal + CPU), link to the head-to-head report.
5. **`docs/reports/2026-12-14_model-engineering-playbook.md`** (`[MODIFY]`): Update baseline header `v1.1.4 -> v1.1.5`, fill `Python S4` in §1.1, add **§1.3 Head-to-Head vs Kaggle Frontier & Open-Weights LLMs**.
6. **`README.md` & `CHANGELOG.md`** (`[MODIFY]`): Add concise `eg-judge` v1.1.5 vs Kaggle LLMs summary table (separate Python & Rust columns) + links to `bench/README.md` and the report; document fixes in `CHANGELOG.md`.

#### 5.2 `engram` (`.`) — Consolidating ALL 7 Historical-to-Current Eras
1. **`bench/kaggle-eval/REPORT_V2_SCALE.md`** (`[MODIFY]`): Append the `v1.3.9` scale rerun results (`results/engram-eval-scale-v139/summary.md`, explicitly noting 4-model scope or 5-model if `claude-sonnet-5` was backfilled).
2. **`bench/kaggle-eval/REPORT_V3_JUDGE.md`** (`[NEW]`): Full Track B1 (deterministic `cattrs`/`clap`/`engram` D1–D5 seeded + field-scan panel audit) and Track B2 (`engram-eval-v3` 3-arm x 5-model multi-turn anti-reinvention) report.
3. **`docs/evaluation.md`** (`[MODIFY]`): Consolidate **all 7 eras** chronologically with strict protocol/corpus separation:
   - **Top-Level Executive Matrix**: One summary table indexing all 7 eras (date, version, corpus, models, protocol, verified wins, verified limits).
   - **Era 1 (2026-11-01–03)**: Historical private Grok Build / OpenCode navigation & feature utility (preserve existing §1–§4).
   - **Era 2 (2026-11-12–14)**: Local 5,000-note memory parity/latency baselines (`docs/baselines/memory-parity-*.json`) & initial reuse field scan (`reuse-field-scan-20261114.json`).
   - **Era 3 (2026-12-13)**: Public Kaggle Benchmarks v1.1 single-turn context packs (`cattrs`, 400 runs x 5 models, blind probe, retrieval ceiling — `bench/kaggle-eval/REPORT.md`).
   - **Era 4 (2026-12-13)**: Public Kaggle Benchmarks v2 & v2.1 multi-turn tool-use (`cattrs`, 840 runs x 5 models, routing ablation, compact schema impact — `bench/kaggle-eval/REPORT_V2.md`).
   - **Era 5 (2026-12-13)**: Public Kaggle Benchmarks v2-scale & v1.3.9 Rust workspace (`clap` 345 files, 400 + 320 runs, pooled 2-repo CIs `n=80` — `bench/kaggle-eval/REPORT_V2_SCALE.md` + `engram-eval-scale-v139`).
   - **Era 6 (2026-12-14)**: Production telemetry feature-value audit (`4,873` lifetime / `717` 14d calls across 24 repos — `docs/reports/2026-12-14_feature-value-audit.md`).
   - **Era 7 (2026-12-14)**: `engram` v1.4.0 + `engram-judge` v1.1.5 integration (`D1–D4` arbitration + `D5` Type-4 clone recall + multi-turn anti-reinvention — `bench/kaggle-eval/REPORT_V3_JUDGE.md`).
4. **`README.md`** (`[MODIFY]`):
   - Add a concise **Benchmarks & Empirical Evidence** section summarizing the reproducible multi-model Kaggle Benchmarks (v1.1 token savings, v2.1/scale memory & multi-turn findings, and v1.4.0 + `eg-judge` D5 results) with honest static-resolution caveats.
   - Align USP 1/2/3 bullet metrics so they do not rely solely on one historical Grok Build run.
   - Add `[Evaluation & Benchmarks](docs/evaluation.md)` under `## Documentation`.
5. **`docs/README.md` & `CHANGELOG.md`** (`[MODIFY]`): Index all updated benchmark docs and log any v1.4.0 fixes cleanly.

---

## 5. Phase 6 — Final Dual-Repository Verification Gate

Run all binding gates in **both** repositories before finishing:

```sh
# 1. ../engram-judge
cd ../engram-judge
cargo fmt --all -- --check
cargo clippy --all-targets -- -D warnings
cargo test --locked
bash tests/scripts/allowlist_check.sh Cargo.lock
bash tests/scripts/write_path_check.sh
bash tests/scripts/hygiene_check.sh
python3 bench/scripts/build_datasets.py --verify
git diff --check

# 2. engram
cd ../engram
cargo fmt --all -- --check
cargo clippy --all-targets -- -D warnings
cargo test --locked
bash tests/scripts/allowlist_check.sh Cargo.lock
bash tests/scripts/write_path_check.sh
bash tests/scripts/hygiene_check.sh
python3 -I bench/run.py target/release/eg
python3 -I bench/test_run.py
git diff --check
```

Also verify:
- Every relative Markdown link in modified docs resolves to an existing file.
- Every documented `eg ...` and `eg-judge ...` flag matches `--help`.
- Final `bench/kaggle-eval/.venv/bin/kaggle benchmarks quota --format json` spend matches the sum of logged run costs.

---

## 6. Escalation / Re-Plan Triggers (For the Executing Agent)

Stop and escalate to the owner only if:
1. Kaggle daily quota drops below `$0.50` before finishing a paid batch (flush JSONL checkpoints, report completed vs remaining runs, and pause for daily refill).
2. Any target Kaggle proxy model is deprecated or exceeds `10%` 5xx/parse errors even after prompt hardening.
3. `S1` length-deconfounding cannot reach `AUC_len in [0.46, 0.54]` on the two pinned corpora and needs approval for a third MIT/Apache-2.0 corpus.
4. Track A or Track B reveals a breaking architectural/model-retraining requirement beyond localized runtime fixes.
