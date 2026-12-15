# engram evaluation report (v3: v1.4.0 + `eg-judge` v1.1.5)

Date: 2026-12-14. Binary: `eg 1.4.0` (`SCHEMA_VERSION = 16`), `eg-judge 1.1.5` (`python-6l` `t=0.52`, `rust-6l` `t=0.53`). Hardware: Apple M3 (Metal + CPU).

## Question

On real repositories with seeded Type-3/Type-4 duplicates and hard non-duplicate decoys:

1. What do the deterministic detectors (`D1`–`D4`) find, and what does `D5` semantic recall add?
2. Does `eg_reuse(judge=true)` improve a multi-turn agent's anti-reinvention decisions over a filesystem-only agent and over `eg` without the judge?

## Method

| Item | Value |
|---|---|
| Corpora | `python-attrs/cattrs` @ `150d96fa` (MIT); `clap-rs/clap` @ `275db34e` (MIT OR Apache-2.0) |
| Isolation | Fresh copy per run, empty `ENGRAM_GLOBAL_DIR`, `--no-journal`, `EG_AUTO_BUILD=0` |
| Seeds | Python: `20` verified clones + `16` behaviour-changed decoys. Rust: `8` clones + `4` decoys |
| Clones | Renamed identifiers + restructured body, inserted as `a_probe_*.py` / `z_probe_*.py` (half sort *before* their canonical file) |
| Decoys | Same shape with one operator or literal changed, so they look similar but must not be reported |
| Arms | `static` (`eg reuse`), `judge` (`eg reuse --judge`, no `--embed`), `judge-embed` (`eg build --embed` + `eg reuse --judge`) |
| Scoring | A duplicate counts as found only when the reported canonical file *and* symbol name match the injected source |

Script: `scripts/track_b1_seeded.py`. Raw rows: `results/track-b1/seeded.jsonl`.

## Result 1 — D1–D4 versus D5 on seeded duplicates

The native single-site veto (`src/query/reuse/judge/veto.rs`) rejects a judge verdict when the two bodies differ by exactly one operator, numeric/boolean literal, negation, or a uniform `and`/`or` connector swap. Pre-veto and post-veto rows below come from the same harness, the same corpora, and the same seeds; only the binary differs. Each proposal is scanned in isolation, so decoy-vs-decoy hits are not counted as this proposal's false positive.

| Corpus | Arm | Recall (pre -> post) | Canonical-pair FP (pre -> post) | Decoy FP (pre -> post) | F1 (pre -> post) |
|---|---|---|---|---|---|
| Python | `judge` (no `--embed`) | `5/20 -> 5/20` | `5/16 -> 0/16` | `6/16 -> 1/16` | `0.323 -> 0.385` |
| Python | `judge-embed` | `16/20 -> 16/20` | `16/16 -> 3/16` | `16/16 -> 16/16` | `0.615 -> 0.615` |
| Rust | `judge` (no `--embed`) | `8/8 -> 8/8` | `4/4 -> 0/4` | `4/4 -> 0/4` | `0.800 -> 1.000` |
| Rust | `judge-embed` | `8/8 -> 8/8` | `4/4 -> 0/4` | `4/4 -> 3/4` | `0.800 -> 0.842` |

Reading:

1. The veto never costs recall: every duplicate that surfaced pre-veto still surfaces post-veto.
2. It removes the single-site false positives that the model alone accepts, in both the D1–D4 arbitration path and the D5 verification path.
3. Python `judge-embed` decoy FP stays at `16/16` because those hits are *semantic neighbours* (e.g. `is_mutable_sequence` proposed against `is_mapping`), not single-site edits of the proposal's own canonical. A lexical veto cannot judge a different function, and the embedding threshold is what admits it. That residual is a D5 precision limit, not a veto defect, and the same run's canonical-pair FP shows the veto working (`16/16 -> 3/16`).


| Corpus | Arm | Recall | Decoy false positives | Detection ratio (TP/(TP+FP)) | p50 |
|---|---|---:|---:|---:|---:|
| Python | `static` | `0/20` | `0/16` | n/a | `6 ms` |
| Python | `judge` (no `--embed`) | `0/20` | `0/16` | n/a | `5 ms` |
| Python | `judge-embed` | `12/20` | `16/16` | `0.429` | `244 ms` |
| Rust | `static` | `0/8` | `0/4` | n/a | `8 ms` |
| Rust | `judge` (no `--embed`) | `0/8` | `0/4` | n/a | `8 ms` |
| Rust | `judge-embed` | `7/8` | `4/4` | `0.636` | `200 ms` |

Reading:

1. `D1`–`D4` find nothing on this slice by construction: renaming identifiers and restructuring the body removes the interface-token, callee-footprint, raw-client, and wrapper signals. `D5` is the only detector that recovers these clones (`12/20`, `7/8`).
2. The same semantic signal also accepts every behaviour-changed decoy. At threshold `0.52`/`0.53` the judge is a recall instrument: a maintainer still needs the deterministic operator/literal veto before acting on a `duplicate` verdict. This is the measured precision floor, not an inference.

## Result 2 — Unmodified field scan

`eg build --embed` + `eg reuse --judge --explain --limit 50` on `cattrs`, `clap`, and `engram`. Surfaced pairs are audited by a blind three-family panel (`claude-sonnet-5`, `gemini-3-flash`, `gpt-5.4-nano`) and reported as **panel-audited precision**, never as ground truth. Script: `scripts/track_b1_fieldscan.py`; rows: `results/track-b1/fieldscan.jsonl`.

| Repository | Indexed files | Surfaced pairs (limit 20) | Panel-confirmed duplicates | Panel-audited precision |
|---|---:|---:|---:|---:|
| `cattrs` | 126 | 19 | 2 | `10.5%` |
| `clap` | 345 | 20 | 0 | `0.0%` |
| `engram` | 251 | 20 | 1 | `5.0%` |
| **Total** | 722 | 59 | 3 | `5.1%` |

No pair split the panel; every vote was unanimous. Read the number as a **field precision probe**, not as a defect count: the panel is three hosted models, not ground truth, and a repo-wide scan deliberately surfaces gray-zone candidates for a human to review. The result still says something concrete: at the calibration thresholds (`0.52` Python, `0.53` Rust), a repo-wide `--judge` scan is a triage list, not a work queue. Recall-oriented surfacing plus a deterministic veto (as in `Hybrid`) is the honest combination.

## Result 3 — Multi-turn anti-reinvention (`MAX_TURNS=8`)

Each episode shows a proposed helper in the sandbox and asks for `{"has_duplicate", "canonical_file", "canonical_symbol"}`. The prompt names no canonical symbol. Arms: `baseline-fs` (`grep_search`, `find_files`, `read_file`), `engram-static` (same + `eg_search`, `eg_context`, `eg_symbols`, `eg_reuse`), `engram-judge` (`eg_reuse --judge` over an embedded index). Script: `scripts/track_b2_agentic.py`; rows: `results/track-b2/episodes.jsonl`.

`34` tasks (`20` Python: `14` verified duplicates + `6` authored controls; `14` Rust: `8` duplicates + `6` authored controls) x `3` arms x `4` models = `408` episodes, `0` transport errors.

| Arm | Python exact | Rust exact | Pooled exact | Mean turns | `eg_share` | Tokens / episode |
|---|---:|---:|---:|---:|---:|---:|
| `baseline-fs` | `0.125` | `0.321` | `0.206` | `5.6` | `0.00` | `1566` |
| `engram-static` | `0.212` | `0.393` | **`0.287`** | `5.4` | `0.84` | `1380` |
| `engram-judge` | `0.200` | `0.321` | `0.250` | `5.3` | `0.80` | `1493` |

Paired deltas over `(model, task)` pairs, 10,000-resample bootstrap 95% CI:

- `engram-static - baseline-fs`: `+8.1 pp [+2.9, +14.0]`, W/T/L `18/111/7`.
- `engram-judge - baseline-fs`: `+4.4 pp [-2.2, +11.0]`, W/T/L `13/116/7`.

Reading, revised at full size: the `eg` tool surface helps (`+8.1 pp`, CI excludes zero) and cuts tokens per episode by `12%`, but the `--judge` variant does **not** add over the static arm at this scale (`+4.4 pp`, CI includes zero, and it is below `engram-static` on both languages). The earlier 2-model `96`-episode slice pointed the other way; that direction did not survive the larger sample. The honest conclusion is that semantic arbitration is not yet earning its cost inside an agent loop, even though it recovers `D5` clones (`Result 1`).

`eg_share` of `0.8` means agents did use the graph tools; they simply do not convert that use into a duplicate decision here. Per-model detail is in `results/track-b2/episodes.jsonl`.

## Code fixes confirmed by this campaign

| Fix | Evidence |
|---|---|
| Scoped `eg reuse <file>` ignored a canonical that sorts after the target | `a_probe_*.py` scans returned `0` before the fix and `1` after; repo-wide scans still report each pair once. Regression tests: `tests/cli/judge_d5.rs::d5_scoped_scan_reports_clone_that_sorts_after_the_target`, `d5_scoped_scan_ignores_unrelated_file` |
| D5 `f16` prefilter could drop a true clone at the threshold | Prefilter now admits `cos >= threshold - 0.005`; the authoritative `eg-judge` call still decides |
| `eg-judge` crate description claimed memory verdicts | `Cargo.toml` description corrected to code similarity and embedding tasks |
| Judge accepted single-site mutants as duplicates | Native deterministic veto in `src/query/reuse/judge/veto.rs`; pre/post table above; unit tests `reuse::judge::veto`, E2E `d5_near_miss_operator_mutant_is_vetoed`, `d5_type4_semantic_clone_survives_veto` |

## Limits

- Two corpora per language, one commit each. Nothing here generalises to other languages or corpora without re-running the suite.
- The seeded slice is `28` duplicates and `20` decoys; report those exact counts with any rate.
- `D5` costs a checkpoint call per candidate; `judge-embed` p50 is `~25–40x` the static scan.
