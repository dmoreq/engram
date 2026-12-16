# Handoff: Parallel `engram` Remediation, Native Near-Miss Veto & CI Stability (`P1`–`P3` + Gated `P4`)

- **Date**: `2026-12-14`
- **Target Repository (Active Parallel Zone)**: `.` (`engram`, branch `chore/release-v1.4.0`, HEAD `c398bda`, version `1.4.0`, `SCHEMA_VERSION = 16`, `MEMORY_SCHEMA_VERSION = 5`)
- **Frozen / Do-Not-Touch Zone**: `../engram-judge/**` (another live agent is concurrently executing training remediation `RM-01..RM-07`)
- **Kaggle AI Quota Budget**: **`$0.00`** (strictly offline; preserve remaining `$1.12` daily quota for `RM-04`)

> [!CAUTION]
> **Hard Conflict-Isolation Lock (Non-Negotiable)**
> 1. **ZERO writes, ZERO `git` commands, and ZERO script executions inside `../engram-judge/`** while `RM-01..RM-07` is running.
> 2. **ZERO Kaggle API calls** in Tracks `P1`–`P3`. Every check and re-benchmark in `P1`–`P3` runs 100% locally at `$0.00`.
> 3. Track `P4` (`../engram-judge` post-`RM-07` micro-patch) is **strictly locked** until the owner confirms `RM-01..RM-07` has finished and no process is writing to `../engram-judge/`.

---

## 1. Execution Contract & Safe Defaults

```mermaid
sequenceDiagram
    participant Reuse as eg reuse --judge
    participant Cache as .engram/judge-cache.jsonl
    participant Veto as veto::is_single_site_veto
    participant Pipe as ServeProcess (eg-judge serve)

    Reuse->>Cache: lookup (model_stamp, text_a, text_b)
    alt cache miss
        Reuse->>Pipe: NDJSON similarity request
        Pipe-->>Reuse: raw similarity score
        Reuse->>Cache: append verdict
    end
    Reuse->>Veto: check 1..=3 operator/literal/negation edits
    alt single-site behavioral change
        Veto-->>Reuse: distinct (vetoed)
    else semantic match preserved
        Veto-->>Reuse: surface candidate
    end
```

Read `AGENTS.md` in `engram` before the first edit. Maintain all binding invariants: MSRV `1.90` (`edition = "2021"`), zero `unsafe`, hard `<= 500` LOC per `.rs` file, zero new crates (`allowlist_check.sh`), write confinement (`write_path_check.sh`), zero personal paths/emojis (`hygiene_check.sh`), and zero runtime Python dependencies.

Execute Tracks `P1` -> `P2` -> `P3` sequentially without stopping between phases unless blocked by a failing build/test or a required branch-protection decision.

### Open Choices & Safe Defaults (Override Before Starting If Needed)

| # | Decision | Options | Safe Default if Unspecified |
|---|---|---|---|
| 1 | `engram` version on `chore/release-v1.4.0` | **A**: Fold D5/veto/benchmark entries into `## [1.4.0]` in `CHANGELOG.md` (keep `Cargo.toml`/`Cargo.lock` at `1.4.0`).<br>**B**: Bump `Cargo.toml` + `Cargo.lock` + `CHANGELOG.md` together to `1.4.1`. | **Option A** (`v1.4.0` verified by `bash tests/scripts/version_check.sh v1.4.0`) |
| 2 | Branch isolation for Track `P3` (CI Toolchain) | **A**: Land `P1` + `P2` on `chore/release-v1.4.0`; run `P3` on its own branch `chore/ci-toolchain-stability` per `docs/designs/2026-12-14-ci-toolchain-stability-handoff.md`.<br>**B**: Apply `P1` + `P2` + `P3` together on `chore/release-v1.4.0` so release CI turns green immediately. | **Option A** (clean PR boundaries; rebase `chore/release-v1.4.0` after CI PR merges) |
| 3 | Unrelated `assets/{icon,logo,hero}.svg` changes | **A**: Commit separately as `docs(assets): update brand svgs`.<br>**B**: Stash/keep out of the release branch. | **Option A** (atomic commit isolated from code/benchmark commits) |

```mermaid
flowchart LR
    subgraph LOCKED["Active Concurrent Agent (DO NOT TOUCH)"]
        RM["../engram-judge: RM-01..RM-07"]
    end
    subgraph SAFE["Parallel Zone: engram only ($0 quota)"]
        P1["Track P1: Audit Fixes & Diff Hygiene"] --> P2["Track P2: Native Rust Near-Miss Veto + B1 Re-Bench"]
        P3["Track P3: CI & Toolchain Stability (1.100.1)"]
    end
    RM --> P4["Track P4 (LOCKED until RM-07 done): engram-judge Micro-Patch + v2 Re-Bench"]
    P2 --> P4
```

---

## 2. Track P1 — `engram` Acceptance-Audit Cleanup (`$0`, ~15 min)

Fix the 3 audit defects recorded during the `2026-12-14` acceptance review of `engram`:

1. **`CHANGELOG.md` version parity** (`CHANGELOG.md#L18` vs `Cargo.toml#L3`):
   - Under Option A: merge the `## [1.4.1]` bullets (scoped `eg reuse <file>` asymmetry, D5 `f16` prefilter margin, Track B benchmarks, 7-era consolidation) cleanly into `## [1.4.0]` (and add the Track P2 native veto bullet after P2 completes). Verify `bash tests/scripts/version_check.sh v1.4.0`.
   - Under Option B: bump `Cargo.toml` and `Cargo.lock` to `1.4.1` and verify `bash tests/scripts/version_check.sh v1.4.1`.
2. **Seeded total count typo** (`bench/kaggle-eval/REPORT_V3_JUDGE.md#L87`):
   - Change `"The seeded slice is 36 duplicates and 20 decoys"` -> `"The seeded slice is 28 duplicates and 20 decoys"` (`20` Python + `8` Rust = `28` duplicates; `16` Python + `4` Rust = `20` decoys, matching line 18 and Result 1).
3. **Evaluation matrix sync** (`docs/evaluation.md#L44-L46`, `README.md#L238-L239`):
   - Era 5 (`docs/evaluation.md#L44`, `README.md#L238`): change `Rust memory +40 pp` -> `Rust memory +10..+30 pp` (matching `bench/kaggle-eval/REPORT_V2_SCALE.md#L111`).
   - Era 7 (`docs/evaluation.md#L46`): change Models column `5` -> `4 (agentic) / 3-family panel (field)` (matching `REPORT_V3_JUDGE.md#L59`: `408` episodes across `4` models).
4. **Commit hygiene**:
   - Isolate `assets/icon.svg`, `assets/logo.svg`, and `assets/hero.svg` into their own commit (or stash under Option B) so runtime/benchmark commits contain zero unrelated brand diffs.

**Acceptance Criterion (P1)**:
- `bash tests/scripts/version_check.sh v1.4.0` (or `v1.4.1` under Option B) PASS.
- `git diff --check` and `bash tests/scripts/hygiene_check.sh` PASS.

---

## 3. Track P2 — Native Rust Deterministic Near-Miss Veto (`$0`, ~45–60 min)

### Problem & Empirical Motivation
- In `bench/kaggle-eval/REPORT_V3_JUDGE.md` Result 1, `D5` recovers `12/20` Python and `7/8` Rust Type-3/Type-4 clones where static `D1–D4` find `0`, **but** `eg-judge` alone also flags **`16/16` Python decoys and `4/4` Rust decoys** (single-operator/single-literal behavior-changed decoys), leaving detection precision at `0.429` Python / `0.636` Rust.
- `engram` currently has **no** deterministic near-miss veto in `src/query/reuse/` (`rg "veto|mutant"` returns 0 matches).
- A deterministic single-site operator/literal/negation veto (`O(n)`, pure stdlib, 0 crates) eliminates single-site mutant false positives in `< 0.1 ms` with `0` false vetoes on genuine Type-3/Type-4 clones.

### Exact Design & Files

#### 1. [NEW] `src/query/reuse/judge/veto.rs` (`<= 220` LOC, zero new crates, zero `unsafe`, `O(n)`)
Implement `pub(crate) fn single_site_veto(left: &str, right: &str, lang: &str) -> bool`:

1. **Language-aware lexical tokenization (`semantic_tokens(text: &str, lang: &str) -> Vec<String>`)**:
   - Strip comments before tokenizing:
     - `lang == "python"`: strip `#` to end-of-line (outside quoted strings).
     - `lang == "rust"`: strip `//` to end-of-line and `/* ... */` block comments (outside quoted strings).
   - Emit tokens in a single `O(n)` byte/char pass:
     - Quoted string literals (`"..."`, `'...'` respecting `\` escapes; keep each literal intact as one token so quotes/spaces inside strings never split into bogus operators).
     - Identifiers `[A-Za-z_][A-Za-z0-9_]*`.
     - Numeric literals `\d+(\.\d+)?`.
     - Two-char operators (`==`, `!=`, `<=`, `>=`, `&&`, `||`, `<<`, `>>`, `//`, `**`, `->`, `=>`).
     - Single non-whitespace punctuation characters, **dropping** structural delimiters `()[]{},;:.` (parentheses/brackets/braces/commas/dots/colons/semicolons must not count as behavioral edits).
   - **Identifier alpha-normalisation**:
     - Map every non-keyword identifier on each side independently to `v0`, `v1`, `v2`, ... by order of first appearance (preserving Python keywords `and`, `as`, `assert`, `async`, `await`, `break`, `class`, `continue`, `def`, `del`, `elif`, `else`, `except`, `False`, `finally`, `for`, `from`, `global`, `if`, `import`, `in`, `is`, `lambda`, `None`, `nonlocal`, `not`, `or`, `pass`, `raise`, `return`, `True`, `try`, `while`, `with`, `yield`, and Rust keywords `as`, `async`, `await`, `break`, `const`, `continue`, `crate`, `dyn`, `else`, `enum`, `extern`, `false`, `fn`, `for`, `if`, `impl`, `in`, `let`, `loop`, `match`, `mod`, `move`, `mut`, `pub`, `ref`, `return`, `self`, `Self`, `static`, `struct`, `super`, `trait`, `true`, `type`, `unsafe`, `use`, `where`, `while`).
     - Effect: pure variable/function renames collapse identically, while a single-site operator/literal edit remains visible even on renamed clones; reordered bindings yield multi-site diffs which fail safely (`false`, zero false vetoes).
2. **`O(n)` single-site diff decision (`single_site_veto`)**:
   - Let `a = semantic_tokens(left, lang)`, `b = semantic_tokens(right, lang)`.
   - Strip longest common prefix `p` and longest common suffix `s` (clamped so `p + s <= min(a.len(), b.len())`).
   - Slice `la = &a[p..a.len() - s]`, `rb = &b[p..b.len() - s]`.
   - If `la.is_empty() && rb.is_empty()` -> `false` (identical normalized token stream).
   - **Rule A (1-for-1 operator or numeric literal swap)**: `la.len() == 1 && rb.len() == 1` and either:
     - both are in `OPS` (`==`, `!=`, `<`, `<=`, `>`, `>=`, `&&`, `||`, `and`, `or`, `is`, `in`, `+`, `-`, `*`, `/`, `//`, `**`, `%`, `&`, `|`, `^`, `~`, `<<`, `>>`), OR
     - both are numeric literals (start with ASCII digit) or boolean literals (`true`/`false`/`True`/`False`).
   - **Rule B (Single negation insert/delete or `is`/`in` <-> `is not`/`not in`)**:
     - One side empty and the other is `["not"]` or `["!"]`.
     - Or `rb.len() == la.len() + 1` with `rb.last() in NEGATORS` and `la == &rb[..la.len()]` (and symmetric `la`/`rb` swap), OR `rb.len() == la.len() + 1` with `rb.first() in NEGATORS` and `la == &rb[1..]` (covers `in` -> `not in`!).
   - **Rule C (Uniform BoolOp connector swap across multiple sites)**:
     - If `a.len() == b.len()`, inspect every mismatching index `(a[i], b[i])`. Return `true` iff all mismatches are the exact same ordered pair in `{("and","or"), ("or","and"), ("&&","||"), ("||","&&")}`.
   - Otherwise return `false`.
3. **Unit tests inside `src/query/reuse/judge/veto.rs` (`>= 16` tests)**:
   - Positive (must return `true`): arithmetic (`+` vs `-`), comparison (`>=` vs `>`), equality (`==` vs `!=`), logical (`and` vs `or`, `&&` vs `||`), multi-clause uniform BoolOp (`a and b and c` vs `a or b or c`), `is` vs `is not`, `in` vs `not in`, leading negation (`if flag:` vs `if not flag:`, `if ok` vs `if !ok`), numeric literal (`+ 1` vs `+ 2`), boolean literal (`True` vs `False`), Rust alpha-renamed operator swap, extra redundant parentheses around comparison.
   - Negative (must return `false`): identical functions, pure alpha-rename without operator change, Type-4 structural rewrite (loop vs comprehension / iterator chain), two unrelated functions, different comments only.

#### 2. [MODIFY] `src/query/reuse/judge.rs` (`L9-L18`, `L68-L90`)
- Add `pub(crate) mod veto;`.
- Define `const VETOED_VERDICT: &str = r#"{"decision":"distinct","similarity":0.0}"#;`.
- At the top of `judge_pair_cached` (`L68-L90`, which serves **both** D1–D4 arbitration and `detectors/d5.rs::verify_top_k`):
  ```rust
  if veto::single_site_veto(left, right, lang) {
      return (Some(VETOED_VERDICT.to_string()), false);
  }
  ```
- **Why this placement is optimal**:
  - Covers BOTH D1–D4 gray-zone arbitration AND D5 top-K verification in one 3-line hook.
  - Zero IPC round-trip to `eg-judge` for vetoed pairs (`< 0.1 ms`).
  - Does NOT append to `newly_cached` -> zero `.engram/judge-cache.jsonl` pollution if veto rules ever evolve.
  - Preserves `src/query/reuse/judge.rs` `<= 445` LOC (safely below the `500` LOC hard gate in `hygiene_check.sh`).
- **Check `judge.rs#L122-L124`**: Ensure `cache.insert(...)` only runs when `newly_cached` actually grew (avoid re-inserting an older entry harmlessly; optionally guard with `let prev_len = newly_cached.len(); ... if newly_cached.len() > prev_len`).

#### 3. [MODIFY] `tests/cli/judge_d5.rs`
- Add two integration tests:
  1. `d5_near_miss_operator_mutant_is_vetoed`: A Python (or Rust) function differing by one operator (`>=` vs `>`) is NOT surfaced by `eg reuse --judge` even when the stub `eg-judge` binary always answers `"decision":"duplicate","similarity":0.95`.
  2. `d5_type4_semantic_clone_survives_veto`: Existing or new Type-4 renamed/restructured clone still surfaces cleanly under `D5` (confirming `build_embed_carries_forward_and_d5_detects_type4_clone` continues to pass).

#### 4. Re-Run Track B1 Seeded Benchmark (`$0` Quota) & Update Reports
> [!WARNING]
> **Critical Pitfall (`bench/kaggle-eval/scripts/track_b1_seeded.py#L56`)**
> `track_b1_seeded.py` invokes `"eg"` from `PATH` (`~/.cargo/bin/eg`), **NOT** `target/release/eg`!
> Before running `track_b1_seeded.py`, either run `cargo install --path . --locked` (updating `~/.cargo/bin/eg`) OR pass `PATH="$PWD/target/release:$PATH"` after verifying `track_b1_seeded.py#L45` respects it (note `L45` currently hardcodes `PATH` to `/usr/local/bin:...:$HOME/.cargo/bin` — so **reinstall `~/.cargo/bin/eg` via `cargo install --path . --locked`**, or parameterize `EG_BIN` in `track_b1_seeded.py`!).

1. Rebuild and install `eg`:
   ```sh
   cargo build --release --locked
   cargo install --path . --locked
   eg --version
   ```
2. Run Track B1 (`$0` quota, zero writes to `../engram-judge`):
   ```sh
   bench/kaggle-eval/.venv/bin/python bench/kaggle-eval/scripts/track_b1_seeded.py \
     --count 20 --arms static,judge,judge-embed
   ```
3. Record **both Pre-Veto and Post-Veto rows** honestly in:
   - `bench/kaggle-eval/REPORT_V3_JUDGE.md` (Result 1 table + Code Fixes table)
   - `docs/evaluation.md` (Era 7 section + Executive matrix)
   - `README.md` (Benchmarks & Empirical Evidence table)
   - `CHANGELOG.md` (add native deterministic near-miss veto bullet)

**Acceptance Criterion (P2)**:
- `veto.rs` `<= 220` LOC, `judge.rs` `<= 450` LOC, zero new crates, zero `unsafe`.
- All `>= 16` veto unit tests + new `judge_d5.rs` E2E tests PASS.
- Track B1 `judge-embed` decoy false positives drop sharply from `16/16` (Python) and `4/4` (Rust) toward `0/16` and `0/4` without losing `D5` clone recall (`12/20` Python, `7/8` Rust).

---

## 4. Track P3 — `engram` CI & Release Toolchain Stability (`$0`, ~30–45 min)

Execute Phases 0–5 of [`docs/designs/2026-12-14-ci-toolchain-stability-handoff.md`](2026-12-14-ci-toolchain-stability-handoff.md) verbatim (Option A: on branch `chore/ci-toolchain-stability` branched from `origin/main`, or Option B: directly on `chore/release-v1.4.0`):

1. **Phase 0**: Check required status checks on `main`:
   ```sh
   gh api repos/dmoreq/engram/branches/main/protection/required_status_checks
   ```
   (Decides whether `audit` moves cleanly to `weekly-check.yml` or stays in `ci.yml` with `continue-on-error: true`.)
2. **Phase 1**: Create `rust-toolchain.toml` (`channel = "1.100.1"`, `components = ["rustfmt", "clippy"]`, `profile = "minimal"`). Do **not** add `rust-toolchain.toml` to `Cargo.toml` `include`.
3. **Phase 2**: Fix the 5 Clippy `1.100.1` errors (keeping MSRV `1.90.0` compatibility):
   - `src/dashboard/tui/charts.rs:208` (`clippy::manual_checked_ops` -> `NonZeroUsize::new` / `checked_div`).
   - `src/query/reuse/judge/f16.rs:67,77,97` (4x `.chunks_exact(2)` -> `.as_chunks::<2>().0.iter()`, stable since Rust `1.88`).
   - Confirm `tests/cli/dashboard.rs` strips inherited `GIT_*` env vars if needed.
4. **Phase 3–4**: Update `.github/workflows/ci.yml` and `.github/workflows/release.yml` (remove floating `stable` from pinned jobs; keep explicit `RUSTUP_TOOLCHAIN: "1.90.0"` + version assertion in `msrv` job), and add `.github/workflows/weekly-check.yml` (`latest-stable-clippy` + `audit`).
5. **Phase 5**: Verify full pre-merge gate including `RUSTUP_TOOLCHAIN=1.90.0 cargo build --locked`.

**Acceptance Criterion (P3)**: `rustc 1.100.1` `cargo clippy --all-targets -- -D warnings` = 0 warnings, `RUSTUP_TOOLCHAIN=1.90.0 cargo build --locked` PASS, all 6 repo gates PASS.

---

## 5. Track P4 — Post-`RM-07` Queued Micro-Patch for `../engram-judge` (STRICTLY LOCKED)

**PRECONDITION**: Do **NOT** start Track `P4` until the owner confirms `RM-01..RM-07` in `../engram-judge` is 100% complete and `ps aux` / `git status` confirm zero active writers on `../engram-judge/`.

Once unlocked, execute these 4 surgical fixes that sit outside `RM-01..RM-07`:
1. **`../engram-judge/bench/scripts/analyze_results.py#L338-L346`**:
   - Fix point-estimate bug: compute and print actual `delta_f1_pp` and `delta_auc` instead of `lo` (`delta_f1_pp_ci[0]` / `delta_auc_ci[0]`).
   - Set `Disk MB = n/a` for `llm:*` arms (never stamp `57.24 MB` onto cloud LLMs).
   - Add `Peak RSS (MB)` column to satisfy `engram-judge/AGENTS.md` §3.
   - Format all float columns cleanly (`:.2f` / `:.3f`, zero `20.402999999999995` artifacts).
   - Document or normalize `gpt-oss-120b` confidence-vs-probability score semantics clearly.
2. **`../engram-judge/bench/scripts/build_datasets.py --verify`**:
   - Make `--verify` run read-only hash, count, schema, and length-AUC checks against existing `bench/datasets/*.jsonl` without failing with `"pass --overwrite to replace it"`.
3. **Cross-document metric reconciliation**:
   - Re-generate `docs/reports/2026-12-14_kaggle-llm-head-to-head-benchmark.md` from the single frozen `408`-pair suite (`2026-12-14b`) and reconcile `$/1k pairs` (`playbook.md` vs head-to-head report) and Metal-vs-CPU parity (`max |Δ similarity|`).
4. **Final Cross-Repo Re-Benchmark (`$0` Quota)**:
   - After `RM-07` ships the winning `engram-judge` v2 checkpoint into `~/.engram/judge/models/`, re-run `engram`'s `track_b1_seeded.py` (`$0`) with Track P2's native veto + `engram-judge` v2 to record final end-to-end numbers.

---

## 6. Verification Gate (`engram` — Run After P1–P3)

```sh
# Targeted iteration (P2)
cargo test --locked --lib reuse::judge::veto
cargo test --locked --test cli judge_d5
cargo test --locked --test cli reuse

# Final pre-merge gate (all 6 binding gates + MSRV + pointer bench)
cargo fmt --all -- --check
cargo clippy --all-targets -- -D warnings
cargo test --locked
RUSTUP_TOOLCHAIN=1.90.0 cargo build --locked   # after P3
bash tests/scripts/allowlist_check.sh Cargo.lock
bash tests/scripts/write_path_check.sh
bash tests/scripts/hygiene_check.sh
bash tests/scripts/version_check.sh v1.4.0     # or v1.4.1 under Option B
python3 -I bench/run.py target/release/eg
python3 -I bench/test_run.py
git diff --check
```

---

## 7. Copy-Ready Prompt for Executing Agent

> Hãy đọc `AGENTS.md` trong repo `engram` và thực hiện handoff tại `docs/designs/2026-12-14-engram-parallel-veto-ci-cleanup-handoff.md`.
>
> **Ràng buộc khóa cứng**: TUYỆT ĐỐI KHÔNG chạm, ghi, chạy git hay chạy script trong `../engram-judge/` (đang có agent khác chạy `RM-01..RM-07`), và KHÔNG gọi Kaggle API (`$0` quota). Bỏ qua Track `P4` cho tới khi tôi báo `RM-07` xong.
>
> Bước 1: Đăng ký checklist theo dõi tiến độ cho `P1`, `P2`, `P3` (dùng các mặc định an toàn trong §1 nếu tôi không ghi đè).
> Bước 2: Chạy tuần tự `P1` (dọn 3 lỗi nghiệm thu + tách `assets/`), `P2` (cài native `src/query/reuse/judge/veto.rs` pure Rust `O(n)` + nối vào `judge_pair_cached` + unit & E2E tests + reinstall `~/.cargo/bin/eg` + chạy lại `track_b1_seeded.py` `$0` và ghi rõ số liệu Pre-Veto vs Post-Veto), và `P3` (CI toolchain `1.100.1` theo `docs/designs/2026-12-14-ci-toolchain-stability-handoff.md`).
> Bước 3: Chạy đủ toàn bộ cổng xác minh ở §6 (`fmt`, `clippy -D warnings`, `cargo test --locked`, MSRV `1.90.0`, `allowlist`, `write_path`, `hygiene`, `version_check`, `bench/run.py`, `bench/test_run.py`, `git diff --check`) và báo cáo kết quả Pre-Veto vs Post-Veto cùng danh sách commit.
