# engram-eval-bench

Offline evaluation harness for `engram` (`eg`) on Kaggle Benchmarks. It measures
whether a code-graph context pack beats a strong `ripgrep` baseline for the same
model, prompt template, output schema, and output-token cap.

- Corpus: [`python-attrs/cattrs`](https://github.com/python-attrs/cattrs) at
  `150d96fa9ed27bafd5e7be744e236e6e1efc214d` (MIT).
- Arms: `naive-grep` (ranked `rg` windows, ±15 lines, capped) and `engram-pack`
  (fixed `eg` command templates per category, `--no-journal`, isolated
  `ENGRAM_GLOBAL_DIR`), plus a `blind` arm for memorization probes.
- Scoring: deterministic only. Set F1 for impact, exact match for root cause and
  memory, `ast` validation for reuse. No LLM judge.
- Ground truth: independently authored from an `ast` oracle, failing tests on
  planted defects, measured helper call sites, and code-verified memory rules.
  It is never derived from `eg` output.

## Layout

| Path | Purpose |
| --- | --- |
| `scripts/fetch_corpus.sh` | Clone the corpus at the pinned commit |
| `groundtruth/CONTRACT.md` | Ground-truth schema and authoring rules |
| `groundtruth/parts/*.json` | 10 samples per category (40 total) |
| `groundtruth/memory_notes.json` | Persistent-memory notes loaded into `eg mem` |
| `groundtruth/DECISIONS.md` | Flat mirror for the baseline arm, with noise and stale entries |
| `scripts/build_engram_snapshot.py` | Build both arm contexts, retrieval ceiling, bundle |
| `tasks/engram_eval_bench.py` | Kaggle Benchmarks task (stratifed `SAMPLE_LIMIT`) |
| `scripts/summarize_runs.py` | `*.run.json` → `results/summary.md` |
| `scripts/failure_split.py` | Split misses into retrieval vs reasoning with the ceiling report |
| `REPORT.md` | v1 results, findings, and Definition-of-Done status |

## Run

```sh
./scripts/fetch_corpus.sh
python3 -m venv .venv && .venv/bin/pip install kaggle-benchmarks kaggle pytest hypothesis pytest-benchmark
.venv/bin/kaggle benchmarks init -y          # model proxy credentials -> .env

.venv/bin/python scripts/build_engram_snapshot.py
.venv/bin/python scripts/summarize_runs.py --root . --out results/summary.md
```

Smoke test (8 paired samples, 2 arms, ~$0.05):

```sh
set -a; . ./.env; set +a
SNAPSHOT_PATH=results/snapshot.json SAMPLE_LIMIT=8 ARMS=naive-grep,engram-pack \
  LLM=openai/gpt-5.4-nano-2026-03-17 .venv/bin/python tasks/engram_eval_bench.py
```

Remote run: push the task once (the push itself runs an 80-row validation on the
default model), then run per model with `kaggle b t run ... -m <slug> --wait` and
download with `kaggle b t download engram-eval-bench -o results/engram-eval-bench`.
Check `kaggle benchmarks quota --format json` before each batch and keep every
batch at or below $2.

## v1.1 result

After fixing Python `src/`-layout resolution in `eg` and eliminating the v1
harness defects (query leakage, root-cause retrieval deadness, memory key
formatting, pooled CI, and `blind` memorization probe), `engram-pack` cuts input
tokens **31–80%** and lowers `$/pass` across models while hitting parity or
gains on `memory` (`+0` to `+40 pp`), `reuse` (`-10` to `+20 pp`), and `impact`
(`-2.3 pp` on `gemini-3.8-flash`). The `+15 pp` core-group accuracy target
remains unmet in single-turn context packs (`-26.1` to `+6.0 pp`). See
`REPORT.md` for the full 5-model table, retrieval ceiling, `blind` probe, and
failure split.

## v2.1 harness (current)

`tasks/engram_eval_v2.py` advertises six core `eg_*` tools (`eg_search`, `eg_context`, `eg_callers`, `eg_impact` with `symbol` + `split_tests`, `eg_symbols`, `eg_mem_query`) and keeps `EG_TOOLS_DOC + ROUTING_DOC <= 750` characters. The older handlers (`eg_callees`, `eg_imports`, `eg_reuse`, `eg_mem_get`) stay dispatchable for hallucinated calls but are not advertised. Every assertion carries `seq=<tool,...>` so downloaded runs keep full tool trajectories; `summarize_runs_v2.py` reports per-arm exhaustion (`exh % (B/E)`) and `seq=` tool frequencies.

Local 16-row smoke (2 arms x 8 stratified samples, <= $0.10):

```sh
set -a; . ./.env; set +a
SAMPLE_LIMIT=8 ARMS=baseline-fs,engram-routed \
  LLM=openai/gpt-5.4-nano-2026-03-17 .venv/bin/python tasks/engram_eval_v2.py
```

Static Linux rebuild for the bundle:

```sh
docker run --rm -v "$PWD/..":/src:ro -v "$PWD/results":/out \
  -e CARGO_TARGET_DIR=/tmp/target -w /src rust:1-alpine \
  sh -c "cargo build --release --locked --target x86_64-unknown-linux-musl && cp /tmp/target/x86_64-unknown-linux-musl/release/eg /out/eg-linux-x86_64"
```

---

## Scale benchmark (multi-repo)

A second corpus lives under `groundtruth/scale/<repo>/` with its own `config.json`, `parts/`, memory notes, and decisions mirror. Build and run it parametrically:

```sh
.venv/bin/python scripts/build_v2_bundle.py --config groundtruth/scale/clap/config.json
V2_BUNDLE_DIR=results/v2-scale-clap.kaggle-dataset .venv/bin/python scripts/test_v2_scale_sandbox.py
V2_BUNDLE_DIR=results/v2-scale-clap.kaggle-dataset SAMPLE_LIMIT=8 \
  ARMS=baseline-fs,engram-routed LLM=openai/gpt-5.4-nano-2026-03-17 .venv/bin/python tasks/engram_eval_v2.py
```

`test_runner: "cargo"` in the config makes the builder capture real `cargo test` failure excerpts; the bundle then marks `reuse_scoring: "text"` so the reuse scorer checks the declared qualname and call text instead of parsing Python AST. Summaries accept multiple roots for pooled cross-repo confidence intervals:

```sh
.venv/bin/python scripts/summarize_runs_v2.py --root results/engram-eval-v2 --root results/v2-scale-clap --out results/summary_scale.md
```

---

## Rules

- `corpus/`, `results/`, `.venv/`, and `*.run.json` are gitignored; only ground
  truth, scripts, and the task file are tracked.
- `SAMPLE_LIMIT=N` takes `max(1, N//4)` paired samples per category, never a raw
  prefix slice.
- Context caps are 16,000 characters (~4,000 tokens) per arm.
- The engram arm always runs with `--no-journal` and an empty
  `ENGRAM_GLOBAL_DIR`, so personal memory and `usage.log` never leak into the
  evaluation.

---

## v3: `engram` + `eg-judge` anti-reinvention (current)

| Path | Purpose |
| --- | --- |
| `scripts/track_b1_seeded.py` | Injects verified Type-3/Type-4 clones and behaviour-changed decoys into isolated `cattrs`/`clap` copies; scans one proposal at a time; scores `static`, `judge`, `judge-embed`; honours `EG_BIN` so pre/post binaries can be compared |
| `scripts/track_b1_fieldscan.py` | Unmodified `eg build --embed` + `eg reuse --judge --explain` scan on `cattrs`, `clap`, `engram`, audited by a blind three-family panel |
| `scripts/track_b2_agentic.py` | Multi-turn anti-reinvention benchmark: `baseline-fs`, `engram-static`, `engram-judge` |
| `scripts/llm_client.py` | Local copy of the Kaggle Model Proxy client (retries, telemetry, quota deltas) |
| `REPORT_V3_JUDGE.md` | Results, measured precision floor, and the code fixes this campaign confirmed |

```sh
.venv/bin/python scripts/track_b1_seeded.py --count 20 --arms static,judge,judge-embed
PYTHONPATH=scripts .venv/bin/python scripts/track_b1_fieldscan.py --limit 20
.venv/bin/python scripts/track_b2_agentic.py --per-language 4 --arms baseline-fs,engram-static,engram-judge
```

Both scripts read the proxy credentials from `bench/kaggle-eval/.env` (refresh with `kaggle benchmarks init -y`; tokens are short-lived).
