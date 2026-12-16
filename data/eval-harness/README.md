# Engram Prevent-Reinvent Evaluation Harness

Controlled multi-arm empirical benchmark suite evaluating anti-reinvention and pre-write code discovery across Python (`cattrs`), Rust (`clap`, `engram-snap`), and TypeScript (`engram-snap`).

## Directory Layout

- `scripts/harness_common.py`: Shared subprocess runner, RSS sampler, parser, and isolated `ENGRAM_GLOBAL_DIR` wiring.
- `scripts/suite1_cases.py`: N=120 clone + hard-decoy cases and N=9 YAGNI diff hygiene controls (with N=9 Facade negatives -> 18-case YAGNI slice).
- `scripts/run_suite1_clones.py`: Executes Suite 1 across specified arms.
- `scripts/run_suite2_field_and_search.py`: Executes build footprint, 15 historical PR diff scans, 3 full-repo latency audits, and 40 pre-write search queries.
- `scripts/prepare_suite3_sandboxes.py`, `scripts/run_suite3_workflow.py`, `scripts/score_suite3.py`: Prepares, executes (via Antigravity `run_workflow`), and scores the isolated 5-turn organic coding sandboxes (6 chains x 5 arms including `opt-d3`, or 4 arms in the frozen snapshot).
- `specs/suite3_spec.json`: 6 multi-turn feature chains across Python, Rust, and TypeScript.
- `results/`: Recorded JSON outputs (`suite1.json`, `suite2.json`, `suite3.json`) and rendered Markdown summary (`suite1.md`).

Generated runtime artifacts (`bin/`, `corpora/`, `sandboxes/`, `tmp_work/`, `tmp_global/`) are gitignored.

## Recorded Summary (`results/suite1.json` & `results/suite2.json`)

| Arm | Clone F1 (`N=120`) | Clone Precision | Clone Recall | Type-4 Recall | YAGNI Diff F1 | Build `engram-snap` | Search Recall@5 (`N=40`) |
|---|---:|---:|---:|---:|---:|---:|---:|
| `baseline` | `0.0909` | `0.2500` | `0.0556` | `0.0833` | `0.3333` | `289.7 ms` / `49.4 MiB` | `0.8500` |
| `opt-a` | `0.2093` | `0.6429` | `0.1250` | `0.0000` | `0.4000` | `338.3 ms` / `49.3 MiB` | `0.8500` |
| `opt-b` | `0.2143` | `0.7500` | `0.1250` | `0.3333` | `0.0000` | `10,558.4 ms` / `210.1 MiB` | `0.6500` |
| `opt-c` | `0.2093` | `0.6429` | `0.1250` | `0.0000` | `0.4000` | `341.7 ms` / `51.5 MiB` | `0.6000` |
| `opt-d3` | `0.3043` | `0.7000` | `0.1944` | `0.3333` | `0.4000` | `391.7 ms` / `51.0 MiB` | `0.8500` |

## Re-Running Locally

Place compiled binaries at `data/eval-harness/bin/eg-<arm>` and corpus snapshots at `data/eval-harness/corpora/{cattrs,clap,engram-snap}`, then run:

```sh
python3 data/eval-harness/scripts/run_suite1_clones.py --arms baseline,opt-d3 --dry-run
python3 data/eval-harness/scripts/run_suite2_field_and_search.py --arms opt-d3
python3 data/eval-harness/scripts/prepare_suite3_sandboxes.py --arms baseline,opt-a,opt-b,opt-c,opt-d3
# Execute Suite 3 inside Antigravity's `run_workflow` runtime (`ScriptPath`: data/eval-harness/scripts/run_suite3_workflow.py), then score:
python3 data/eval-harness/scripts/score_suite3.py --arms baseline,opt-a,opt-b,opt-c,opt-d3 --dry-run
```

`run_suite3_workflow.py` relies on Antigravity `run_workflow` globals (`WORKSPACES`, `agent`, `parallel`, `pipeline`, `phase`, `log`) and cannot be invoked directly with standalone `python3`.

## Historical Results Caveat

Frozen files under `results/` (`suite1.json`, `suite2.json`, `suite3.json`) are preserved as historical campaign snapshots rather than regenerated outputs:

- **`results/suite1.json` (`py_yagni_2` / `py_yagni_3`)**: Scored `0` (`predicted=false`) under the prior `REUSE_CANDIDATE_RE`, which only matched two-symbol clone lines (`symbol 'A' ... 'B'`) and missed single-symbol YAGNI lines (`YAGNI-ORPHAN`, `YAGNI-SINGLE-IMPL`).
- **`results/suite3.json` (`total_residual_bloat_count` & `intra_session_dup_query_rate`)**: Recorded `total_residual_bloat_count = 0` across all 4 arms (because `score_suite3.py` omits `--explain` while the old regex required `detector=...` and two symbols) and `intra_session_dup_query_rate` around `0.96` (`0.9474–0.9778`) because `_parse_usage_log` previously read `"cmd"`/`"arg"` instead of `"tool"`/`"args"`.

`scripts/harness_common.py`, `scripts/score_suite3.py`, and `scripts/run_suite3_workflow.py` now carry the fixed parsers and `opt-d3` arm wiring for future runs.
