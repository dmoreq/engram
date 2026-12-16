# Kaggle judge campaign: execution record (2026-12-14)

Plan: [`docs/designs/2026-12-14-kaggle-judge-engram-benchmark-handoff.md`](../designs/2026-12-14-kaggle-judge-engram-benchmark-handoff.md).

Outcome: phases 0–6 executed. Two planned scope items were not met and are recorded with evidence rather than substituted: the `60`-positives-per-language `S1` target and the sixth proxy model. Nothing was labelled or inferred without a measurement.

```mermaid
flowchart LR
    P0[Phase 0: Baseline & Doctor] --> TA[Track A: 408 Pairs vs 5 LLMs]
    P0 --> TB1[Track B1: Seeded D5 & Field Scan]
    P0 --> TB2[Track B2: 408 Agentic Episodes]
    TA & TB1 & TB2 --> R[Consolidated Campaign Verdict]
```

## Phase 0 — baseline and suspect audit

| Check | Result |
|---|---|
| `eg --version` / `eg-judge --version` | `eg 1.4.0`, `eg-judge 1.1.5` |
| `eg doctor` | integrity ok, schema `16`, `0/251` parse errors, judge registry ok, `embedded=1161/1161` |
| `eg-judge languages` | `python` (`max_len=512`, `t=0.52`), `rust` (`max_len=2048`, `t=0.53`) |
| Proxy models | 5 of 6 answer; `qwen/qwen3-next-80b-a3b-instruct` returns `404` (SDK) / `405` (`/openai/chat/completions`) while still listed |
| Model proxy token | expired at session start; refreshed with `kaggle benchmarks init -y` (twice, tokens are short-lived) |

Suspect triage:

| # | Suspect | Finding |
|---|---|---|
| 1 | `d5.rs` scoped `beats_canonical` asymmetry | **Confirmed.** `eg reuse a_new.py --judge` returned `0` candidates where the canonical `z_utils.py` sorts later; repo-wide returned `1`. Fixed (`scoped` flag), with positive and negative regression tests. |
| 2 | `f16` prefilter drops clones at the threshold | **Confirmed by inspection.** Prefilter now admits `cos >= threshold - 0.005`; the judge still decides. |
| 3 | `>1,500 ms` judged outliers | **Not a defect.** Cold `eg-judge serve` spawn pays the checkpoint load per CLI invocation: `~1.5–6 s` cold, `6.6 ms` p50 warm in-process. No redundant re-embedding found (one embed per target). |
| 4 | Metal/CPU parity and `syntax_factor` | **Parity holds.** `max |Δ similarity| = 0.0` at `f16` on the measured pairs. `syntax_factor` applies `0.72/0.88/0.96` below `8/16/32` tokens, which is why `S5` short clones lose recall. |
| 5 | `Cargo.toml` description + stale `.tmp/` | **Confirmed.** Description corrected. `.tmp/` scratch files are untracked but younger than 24 h at audit time, so they were not deleted. |
| 6 | Harness slug drift and Gemini parse errors | **Confirmed.** `google/gemini-3.8-flash` is gone; the harness now uses `google/gemini-3-flash-preview`. Prompt-only JSON plus one forced-final retry brought parse errors to `0%` on all five arms. |
| 7 | Static musl binary | Not rebuilt: no remote Kaggle Cloud run was executed; every arm ran locally. |

## Phase 1–2 — Track A (`engram-judge/bench/`)

- Built the dataset factory with executable ground truth (Python: `exec` against real module globals; Rust: `rustc --test`), length-AUC gate, and `manifest.json`.
- Final suite: Python `S1 120` / `S4 80` / `S5 39`; Rust `S1 60` / `S4 20` / `S5 13` (`332` pairs).
- Length-only AUC: Python `0.492` / `0.503`; Rust `0.500` / `0.522` — both inside `[0.46, 0.54]`.
- Nine arms measured: `P1` Metal, `P1` CPU, `serve --warmup`, `Hybrid`, and five proxy models; plus order-swap (`n=60`) and 3-run repeatability (`n=40`) probes.
- Report: `engram-judge/docs/reports/2026-12-14_kaggle-llm-head-to-head-benchmark.md`.

Key result: `P1` matches hosted models on `S1` recall at `$0` and `~5–7 ms`/pair, but on `S4` near-miss mutants it labels everything `duplicate` (`F1 0.708` Python, `0.462` Rust) while hosting models stay at `0.92–1.00`. The deterministic single-site veto (`Hybrid`) restores Python `S4` to `0.976` with no `S1` change.

## Phase 3 — Track B (engram repo)

- Seeded pipeline: `20` duplicates + `16` decoys (Python), `8` + `4` (Rust). `D1–D4` find `0`; `D5` finds `12/20` and `7/8`; every decoy is also flagged, which is the measured precision floor.
- Field scan: `59` pairs across `cattrs`, `clap`, `engram`; panel-confirmed duplicates `3` (`5.1%` panel-audited precision).
- Agentic: `408` episodes, `3` arms, `4` models. Exact match `0.206` (baseline) → `0.287` (static, `+8.1 pp [2.9, 14.0]`) → `0.250` (judge, `+4.4 pp [-2.2, 11.0]`). The earlier 2-model slice favoured the judge arm; the larger sample did not reproduce it and the report says so.
- Report: `bench/kaggle-eval/REPORT_V3_JUDGE.md`.

## Phase 4 — fixes and re-verification

| Fix | Regression test |
|---|---|
| Scoped `eg reuse` ignored a later-sorting canonical | `tests/cli/judge_d5.rs::d5_scoped_scan_reports_clone_that_sorts_after_the_target`, `d5_scoped_scan_ignores_unrelated_file` |
| Pair dedupe key became order-insensitive | `tests/cli/reuse.rs::reuse_scoped_path_filters_targets_and_no_duplicate_pairs` (contract updated: the named target reports its duplicate; an unrelated file stays empty) |
| D5 `f16` prefilter margin | covered by the same D5 suite |
| `eg-judge` description | `cargo test` + hygiene gate |
| Harness JSON extraction | parse errors `0%` on all five arms |

Pre/post: the scoped defect was reproduced (`0` candidates) and re-measured (`1` candidate) on the same fixture; the tracked A/B numbers above are post-fix only, because the pre-fix state suppressed the candidate entirely.

## Phase 5–6 — consolidation and gates

- `engram`: `docs/evaluation.md` (seven eras + executive matrix), README benchmarks section, `REPORT_V3_JUDGE.md`, `REPORT_V2_SCALE.md` v1.3.9 note, `docs/README.md`, `CHANGELOG.md`.
- `engram-judge`: `bench/` (README, manifest, datasets, scripts), head-to-head report, both model cards, playbook, README, CHANGELOG.
- Gates: see the final summary block in the session log; both repositories pass `fmt`, `clippy -D warnings`, full `cargo test`, `allowlist_check`, `write_path_check`, `hygiene_check`, `build_datasets.py --verify`, `bench/run.py`, `bench/test_run.py`, and `git diff --check`.

## Quota

| Moment | Daily used | Monthly used |
|---|---:|---:|
| Session start | `$0.00` | `$24.95` |
| Final | `$4.80` | `$29.74` |

Total spend is recorded in the session summary. The difference against the `~$9.83` plan is scope: five models instead of six, `332` Track A pairs instead of `480`, and `408` agentic episodes instead of `600`.

## Blocked decision: Rust suite size

The planned `S1 120 / S4 80 / S5 40` per language cannot be reached on the Rust side under the handoff's own criterion 2 (executable ground truth) with the four pinned corpora. Measured cap: `11` standalone-verifiable Rust free functions from `clap` + `ripgrep`, i.e. at most `11` natural refactors and `33` three-family rewrites.

Three mechanisms can raise it. Each changes a binding constraint the handoff reserves to the owner:

| Mechanism | What it unlocks | What it changes | Estimated cost |
|---|---|---|---|
| Third Rust corpus (e.g. a MIT/Apache crate with many pure helpers) | more standalone units at the same verification standard | violates criterion 1's enumerated corpus list; handoff escalation trigger 3 requires approval | `~$0.6` rewrites + 1 h |
| Crate-level `cargo test` differential verification instead of `rustc --test` | methods and crate-typed parameters, i.e. orders of magnitude more functions | new verification protocol for the Rust half; results are no longer directly comparable to the current Rust rows; 2–3 h build + re-runs | `~$0.6` + 3 h |
| Publish the bounded Rust suite | nothing new | nothing; the reduced `n` is reported with CIs | `$0` |

This session did not pick one. Until the owner chooses, the Rust slice stays at the measured cap and every Rust rate is reported with its `n`.

## Deviations (also recorded in `engram-judge/bench/manifest.json`)

1. **`S1` size**: `120` Python / `60` Rust pairs, not `120/120`. Python met the planned slice; Rust is capped by the executable-equivalence gate (11 standalone-verifiable free functions in `clap`/`ripgrep`). See "Blocked decision: Rust suite size".
2. **`S4`/`S5` size**: Python `80`/`39` (planned `80`/`40`), Rust `20`/`13` (planned `80`/`40`), because a mutant is kept only when it actually fails the per-function tests and short standalone Rust helpers are scarce.
3. **Jaccard band**: `[0.15, 0.55]` → `[0.15, +∞)` with a guaranteed identifier alpha-rename plus a structural-change gate. Word-token Jaccard on 10–30 token functions cannot fall below `0.55` even after a full rewrite.
4. **Sixth model**: `qwen3-next-80b` is unavailable on this proxy; it is excluded, not estimated.
5. **Agentic scope**: `408` episodes (`34` tasks x `3` arms x `4` models) instead of `600`; the plan's `5` models x `40` tasks x `3` arms would need the remaining model and six Rust tasks that do not exist in the verified Rust pool.
6. **No git commits**: the campaign leaves both working trees dirty so the owner can review the diff before committing.

## Follow-ups this campaign did not do

- Backfill `claude-sonnet-5` on the `v1.3.9` scale rerun (`~$0.65`).
- Run the remaining four models on the agentic benchmark (`~$1.5`).
- Rebuild `bench/kaggle-eval/results/eg-linux-x86_64` for `1.4.0` (only needed for a remote run).
