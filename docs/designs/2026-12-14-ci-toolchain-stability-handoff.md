# Handoff: CI & Release Toolchain Stability (Option 3)

## Problem & Evidence

```mermaid
flowchart LR
    Pin[rust-toolchain.toml: 1.100.1] --> CI[ci.yml: fmt + clippy -D warnings + test]
    MSRV[RUSTUP_TOOLCHAIN=1.90.0] --> CI
    Weekly[weekly-check.yml: cargo audit + stable clippy] -. non-blocking .-> CI
```

All 5 consecutive GitHub Actions CI failures in `engram` share the same structural root cause rather than transient flakiness:

| Run / Release | Failing Job | Failing Step | Direct Cause |
|---|---|---|---|
| `v1.3.6` (`47251816905`) | `build-test` (macOS + Ubuntu) | `cargo clippy --all-targets -- -D warnings` | `clippy::manual_checked_ops` at `src/dashboard/tui/charts.rs:208` |
| `v1.3.7` (`48350031129`) | `build-test` + `audit` | `clippy` + `cargo audit` | `manual_checked_ops` + 3 `serde_json < 1.0.157` advisories (`RUSTSEC-2026-0649`, `0650`, `0659`) |
| `v1.3.9` (`49130839172`) | `build-test` (macOS + Ubuntu) | `cargo clippy --all-targets -- -D warnings` | `clippy::manual_checked_ops` at `src/dashboard/tui/charts.rs:208` |
| `v1.4.0` (`49200623666`) | `build-test` (macOS + Ubuntu) | `cargo clippy --all-targets -- -D warnings` | `manual_checked_ops` (`charts.rs:208`) + 4 `clippy::chunks_exact_to_as_chunks` (`src/query/reuse/judge/f16.rs:67,77,97`) |
| PR #41 (`49229361519`) | `build-test` (macOS + Ubuntu) | `cargo clippy --all-targets -- -D warnings` | Same 5 Clippy `1.100.1` errors inherited from `main` (all other 6 jobs passed) |

**Root Cause (Toolchain Drift + Blocking Advisory Gate):**
- Local development runs `rustc 1.94.1` (`clippy 0.1.94`) with no `rust-toolchain.toml`.
- `.github/workflows/ci.yml` and `.github/workflows/release.yml` use `dtolnay/rust-toolchain@b725eda525362e7cf34af9a7243cac1e3f01a7ec # stable`, which resolves to floating `stable` (`rustc 1.100.1`, 6 minor releases ahead).
- Local pre-commit hooks pass 100%, then GitHub Actions fails on newly introduced Clippy lints every ~6 weeks.
- `cargo audit` inside blocking `ci.yml` also blocks unrelated release/docs PRs whenever a new RustSec advisory is published.

## Goal & Contract

| Item | Contract |
|---|---|
| Single source of truth | `rust-toolchain.toml` (`channel = "1.100.1"`, `components = ["rustfmt", "clippy"]`, `profile = "minimal"`) |
| Blocking gates (`ci.yml`, `release.yml`) | Run strictly (`-D warnings`) on the pinned toolchain; never break from upstream 6-week Rust releases |
| MSRV enforcement (`ci.yml: msrv`) | Explicitly sets `RUSTUP_TOOLCHAIN: "1.90.0"` and verifies `rustc --version` starts with `rustc 1.90.0 ` so `rust-toolchain.toml` (rustup priority 4) cannot override `rustup default 1.90.0` (priority 5) |
| Early-warning monitor (`.github/workflows/weekly-check.yml`) | Runs weekly (`schedule` + `workflow_dispatch`) for latest `stable` Clippy (`RUSTUP_TOOLCHAIN: stable`) and `cargo audit` without blocking hotfix, docs, or release PRs |
| Packaging invariant | Do not add `rust-toolchain.toml` to `Cargo.toml` `include`; keep the published crate toolchain-agnostic |
| Branch protection check | Verify via `gh api` whether `audit` is a required status check on `main` before moving it out of `ci.yml`; if required, update branch protection or keep `audit` in `ci.yml` with `continue-on-error: true` |

## Phases

### Phase 0 — Sync Base Branch & Check Branch Protection

1. Fetch and branch cleanly from `origin/main` (`74d9861` or newer):
   ```sh
   git fetch origin
   git checkout -b chore/ci-toolchain-stability origin/main
   ```
2. Check required status checks on `main` before modifying `ci.yml`:
   ```sh
   gh api repos/dmoreq/engram/branches/main/protection/required_status_checks
   ```
   If `audit` is listed as required, either remove it from branch protection when adding `weekly-check.yml` or keep `audit` in `ci.yml` with `continue-on-error: true`.

### Phase 1 — Pin Toolchain (`rust-toolchain.toml`)

1. Create `rust-toolchain.toml` at the repository root:
   ```toml
   [toolchain]
   channel = "1.100.1"
   components = ["rustfmt", "clippy"]
   profile = "minimal"
   ```
2. Verify local resolution reproduces the exact CI errors:
   ```sh
   rustc --version
   cargo clippy --all-targets -- -D warnings
   ```
   Expected: `rustc 1.100.1` and the 5 Clippy errors in `src/dashboard/tui/charts.rs` and `src/query/reuse/judge/f16.rs`.

### Phase 2 — Fix Clippy `1.100.1` Errors (MSRV `1.90` Compatible)

1. `src/dashboard/tui/charts.rs:208` (`render_outcome_funnel`):
   - Rewrite the `total == 0` guard and divisions using `std::num::NonZeroUsize::new(total)` (or `checked_div`) so `clippy::manual_checked_ops` reports zero warnings on `1.100.1`.
2. `src/query/reuse/judge/f16.rs:67, 77, 97`:
   - Replace the 4 `.chunks_exact(2)` calls (`decode_f16_le`, `dot_f32_f16_le`, and `dot_f16_le`) with `.as_chunks::<2>().0.iter()` and `u16::from_le_bytes(*c)`.
   - `slice::as_chunks` stabilized in Rust `1.88`, so it remains compatible with MSRV `1.90.0`.
3. `tests/cli/dashboard.rs` (`dashboard_local_rejects_tracked_engram_dir`):
   - Confirm inherited `GIT_*` environment variables are stripped when running `git init` / `git add` in the temporary repo (cherry-pick `9995323` from `docs/brand-assets` if PR #41 is not yet merged).

### Phase 3 — Update `.github/workflows/ci.yml` and `.github/workflows/release.yml`

1. Remove floating `dtolnay/rust-toolchain@b725eda525362e7cf34af9a7243cac1e3f01a7ec # stable` from all pinned jobs:
   - `ci.yml`: `build-test`, `install-smoke`, `network-deny-macos`, `network-deny-linux`, `self-gt`
   - `release.yml`: `gate`, `build`
2. In those jobs, let `rustup` auto-install and activate `rust-toolchain.toml` via:
   - Workflow-level `env`: `CARGO_INCREMENTAL: 0` and `CARGO_TERM_COLOR: always`
   - Step `run: rustup show active-toolchain` (and `rustup target add ${{ matrix.target }}` in `release.yml: build`)
   - This avoids downloading both floating `stable` and `1.100.1` in every CI job.
3. In `ci.yml: msrv`:
   - Keep `dtolnay/rust-toolchain@b725eda525362e7cf34af9a7243cac1e3f01a7ec # stable` with `toolchain: "1.90.0"`.
   - Set job/step `env: RUSTUP_TOOLCHAIN: "1.90.0"`.
   - Add an explicit check before `cargo build --locked`:
     ```sh
     rustc --version | grep -q '^rustc 1\.90\.0 '
     cargo build --locked
     ```
4. Move the `audit` job out of blocking `ci.yml` into `.github/workflows/weekly-check.yml` (subject to Phase 0 branch protection check).

### Phase 4 — Add `.github/workflows/weekly-check.yml`

Create `.github/workflows/weekly-check.yml` with:
- Triggers:
  - `schedule: - cron: "0 2 * * 1"` (Monday 02:00 UTC)
  - `workflow_dispatch:`
- `permissions: contents: read`
- Job `latest-stable-clippy` (`runs-on: ubuntu-latest`, `timeout-minutes: 20`):
  - Install floating `stable` via `dtolnay/rust-toolchain@b725eda525362e7cf34af9a7243cac1e3f01a7ec # stable` with `components: clippy`.
  - Run with `env: RUSTUP_TOOLCHAIN: stable`:
    ```sh
    rustc --version
    cargo clippy --all-targets -- -D warnings
    ```
- Job `audit` (`runs-on: ubuntu-latest`, `timeout-minutes: 20`):
  - Install `cargo-audit` via `taiki-e/install-action@1919c4a95903d2c33e4a221102edca87309fc14b # v2` (`tool: cargo-audit`).
  - Run `cargo audit`.

### Phase 5 — Verify, Merge & Rebase PR #41

1. Run the full local pre-merge gate:
   ```sh
   cargo fmt --all -- --check
   cargo clippy --all-targets -- -D warnings
   cargo test --locked
   RUSTUP_TOOLCHAIN=1.90.0 cargo build --locked
   bash tests/scripts/allowlist_check.sh Cargo.lock
   bash tests/scripts/write_path_check.sh
   bash tests/scripts/hygiene_check.sh
   ```
2. Push `chore/ci-toolchain-stability`, open a PR to `main`, confirm all GitHub Actions jobs pass green, and merge.
3. Rebase PR #41 (`docs/brand-assets`) onto `origin/main` so its CI checks turn green and it can merge cleanly.

## Toolchain Upgrade Runbook (Future Bumps)

1. Update `channel` in `rust-toolchain.toml` to the target Rust version.
2. Run `cargo clippy --all-targets -- -D warnings` and `RUSTUP_TOOLCHAIN=1.90.0 cargo build --locked`, fixing any new lints while preserving MSRV `1.90`.
3. Open a dedicated PR to `main` (never bump toolchain mid-release).

## Pitfalls & Guardrails

- **Rustup precedence**: `rust-toolchain.toml` (priority 4) overrides `rustup default` (priority 5). `ci.yml: msrv` and `weekly-check.yml: latest-stable-clippy` must set `RUSTUP_TOOLCHAIN` explicitly (priority 2).
- **`dtolnay/rust-toolchain` default**: The pinned SHA `b725eda525362e7cf34af9a7243cac1e3f01a7ec` defaults `toolchain` to `stable`. Leaving it in pinned jobs causes CI to install `stable` alongside `1.100.1`.
- **Crate packaging**: Keep `rust-toolchain.toml` excluded from `Cargo.toml` `include` so downstream `cargo install` users are unaffected.
- **MSRV safety**: Verify any new Clippy suggestions (such as `slice::as_chunks`) exist in Rust `1.90.0` before accepting them.
- **Working-tree hygiene**: Leave unrelated local untracked files (`docs/designs/*`, `docs/reports/`) untouched when creating the clean branch from `origin/main`.
