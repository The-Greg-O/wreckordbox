# Test tiers

Which checks run, and when. [Testing](testing.md) says what each check proves;
this page says how validation lanes are organised so `scripts/ci/test-tiers.mjs`
and `scripts/ci/validation-plan.mjs` stay aligned.

> CI uses GitHub-hosted `ubuntu-latest` runners. The historical `release`
> tier means manual full validation, with no publishing. Windows, macOS and
> Nix lanes are disabled and excluded from planner outputs; a green gate
> does not claim those platforms were tested.

## Tiers

| Tier | Status | Trigger | Runs |
| --- | --- | --- | --- |
| `local` | active | While working, by a person or an agent | Scoped commands only: `cargo test -p <crate> [filter]`, `pnpm vitest run <paths>`, one Playwright spec. |
| `draft` | active | Each push to a draft pull request. A newer push cancels the older run. | The lanes the path plan selects, without `frontend_e2e` and `linux_window`. `rust` runs Clippy on the affected packages and the Stick and Library safety tests. |
| `pull-request` | active | A pull request targeting `main` (including fork PRs) marked ready, and each push after that. A newer push cancels the older run. | The lanes the path plan selects, with Rust limited to the affected packages. |
| `nightly` | active | Scheduled, only when `main` changed since the last green nightly | Every supported lane on Linux. |
| `release` | active | Full-gate validation (`ci.yml` manual `workflow_dispatch` with `--all`, or local pre-merge gate) | Every supported lane unconditionally. |

Hardware checks are manual in every tier.
See [Testing](testing.md#private-suites).

## Lanes

Each lane is one output of `scripts/ci/validation-plan.mjs`. Pull-request
validation enables a lane only when a changed path selects it; full validation
enables all of them.

A merge starts no run: the pull request ran the affected tests already. Two
pull requests that pass apart and break together are caught by the next nightly.
Run the full validation by hand (`release` above) before cutting a release.

| Lane | Check |
| --- | --- |
| `frontend_lint` | `pnpm lint` |
| `frontend_typecheck` | `pnpm typecheck` |
| `frontend_build` | `pnpm build` |
| `frontend_unit` | `pnpm test` |
| `frontend_e2e` | `pnpm e2e` in Chromium, split across four machines |
| `frontend_budget` | `pnpm budget` |
| `scripts` | `node --test` under `scripts/` |
| `rust` | Clippy, and `cargo test` on Linux in two halves (`scripts/ci/rust-test-shards.mjs`) |
| `windows_rust` (disabled) | Rust compile and backup checks on Windows |
| `windows_file_drop` (disabled) | Explorer file-drop path tests |
| `linux_window` | Native `wreckordbox-desktop` window smoke under Xvfb on Linux |
| `macos_intel` (disabled) | Intel macOS Rosetta launch smoke |
| `nix_source` (disabled) | Source-built Nix package smoke on Linux |

## Rules

- **Scope local checks while iterating.** Run focused crate tests, relevant
  Vitest files, and changed Playwright specs while building, then run full
  tests/Clippy/fmt on the crates whose `src/` changed before merging to `main`.
- **Open a pull request as a draft** and mark it ready when it is finished:
  the slow suites start then, and again on every later push.
- **A new lane is a deliberate change.** Add it to `validationKeys` in
  `scripts/ci/validation-plan.mjs`, map a path in `scripts/ci/test-tiers.test.mjs`,
  include it in `scripts/ci/test-tiers.mjs`, and list it in the table above;
  `node --test scripts/ci/test-tiers.test.mjs` enforces all four.
- **Cancel superseded PR runs.** `ci.yml` cancels in-progress validation runs on
  the same pull request when a newer push arrives.

CI builds without debug info (`CARGO_PROFILE_DEV_DEBUG=0 CARGO_PROFILE_TEST_DEBUG=0`), and `cargo test`
skips compiling examples because `cargo clippy --all-targets` already checks
them.
