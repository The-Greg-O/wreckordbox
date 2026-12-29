# Start here (macOS Apple silicon)

[Documentation](../README.md) · [Getting started](getting-started.md) · [Contributing](../../CONTRIBUTING.md)

`wreckordbox` is a rekordbox-compatible DJ library and USB Stick export app (Tauri 2 + React window, Rust crates, `wreckordbox` CLI, `wreckordbox-mcp` MCP server, and a Sidecar beside `master.db`).
Read the [README](../../README.md) for how the parts fit together and [`CONTEXT.md`](../../CONTEXT.md) for the exact project terms (`Library`, `Stick`, `Sidecar`, `Fact`, `Projection`, `Run`, `Ledger`, `Intake`, `Mutant`).

## Prerequisites on macOS

Use an Apple silicon (`arm64`) Mac. Install nothing with `sudo`. Install Xcode Command Line Tools and [`mise`](https://mise.jdx.dev/) under your user account:

```sh
xcode-select --install
curl https://mise.run | sh
```

Add `~/.local/bin` to `PATH` (or activate `mise` in your shell).

## Clone and install

Clone with tags (`scripts/sync-version.mjs` reads merged `v*` tags; run `git fetch --tags` if you used `--depth 1`), trust and install the pinned toolchain from [`mise.toml`](../../mise.toml) (Node 24, pnpm 10.17.1, Rust 1.99.0), and install frontend dependencies:

```sh
git clone https://github.com/The-Greg-O/wreckordbox.git
cd wreckordbox
mise trust
mise install
mise exec -- pnpm install --frozen-lockfile
```

Prefix commands below with `mise exec --` unless `mise` is activated in your shell.

## Run in development and build

`pnpm dev` syncs workspace versions from git tags and runs `tauri dev` (`pnpm tauri dev` skips the version sync). Always set `RBXPORT_TEST=1` to refuse writes to any real rekordbox Library — or run against the sandbox in the next section:

```sh
RBXPORT_TEST=1 mise exec -- pnpm dev
```

Build a standalone desktop binary with `dist/` embedded (`target/release/wreckordbox-desktop`), or build the desktop shell, CLI, and MCP server (`--debug` skips LTO during local iteration):

```sh
mise exec -- pnpm tauri build --no-bundle
mise exec -- cargo build --release -p rbxport -p wreckordbox -p wreckordbox-mcp
```

## Run against a throwaway or copied Library

Never develop against your real `~/Library/Pioneer/rekordbox` Library or a mounted USB Stick. Redirect every path with environment variables:

- `RBXPORT_OPTIONS`: path to an `options.json` (`db-path` and `dp`). When set, `rekordbox3.settings` and `~/Library/Pioneer` are never read or written.
- `RBXPORT_TEST=1`: refuses `master.db` writes unless `RBXPORT_TEST_FIXTURE` also names an `e2e_fixture` folder under `$TMPDIR` in a debug build.
- `RBXPORT_STATE_DIR`: isolates backup state, recovery journals, USB settings, and Stick locks.
- `WRECKORDBOX_RUNTIME_DIR`: Unix socket directory for `wreckordbox-service`. On macOS, Unix socket paths must stay under **104 bytes** (`<16-hex>.sock` uses 21 bytes), so use a short folder such as `/tmp/wbx-rt`, not `$TMPDIR`.
- `WRECKORDBOX_SIDECAR_DIR` and `RBXPORT_LOG_DIR`: isolate `sidecar.db` and desktop logs.

Build a throwaway 40-track fixture under `$TMPDIR` (editable in debug builds while `RBXPORT_TEST=1` still blocks real-Library writes) and launch:

```sh
export SANDBOX="${TMPDIR%/}/wbx-dev"
mise exec -- cargo run -q -p rbl-db --example e2e_fixture -- "$SANDBOX/lib" "$SANDBOX/lib"
export RBXPORT_TEST=1 RBXPORT_TEST_FIXTURE="$SANDBOX/lib" RBXPORT_OPTIONS="$SANDBOX/lib/options.json"
export RBXPORT_STATE_DIR="$SANDBOX/state" WRECKORDBOX_SIDECAR_DIR="$SANDBOX/sidecar"
export RBXPORT_LOG_DIR="$SANDBOX/logs" WRECKORDBOX_RUNTIME_DIR=/tmp/wbx-rt
mise exec -- pnpm dev
```

Just want to try the app on your own music? The released app offers to **work on a copy** of your Library on first start, and changes nothing outside that copy; no setup below is needed. For development against a copy by hand, quit rekordbox and `rekordboxAgent`, copy `~/Library/Pioneer/rekordbox` to `/tmp/wbx-copy/lib`, and write `/tmp/wbx-copy/options.json` with your wrapped `dp` key:

```sh
mkdir -p /tmp/wbx-copy && cp -R ~/Library/Pioneer/rekordbox /tmp/wbx-copy/lib
mise exec -- node -e '
  const fs = require("fs"), p = process.env.HOME + "/Library/Application Support/Pioneer/rekordboxAgent/storage/options.json";
  const dp = JSON.parse(fs.readFileSync(p, "utf8")).options.find(([k]) => k === "dp")[1];
  fs.writeFileSync("/tmp/wbx-copy/options.json", JSON.stringify({ options: [["db-path", "/tmp/wbx-copy/lib/master.db"], ["dp", dp]] }, null, 2));
'
```

Set `RBXPORT_OPTIONS=/tmp/wbx-copy/options.json` along with separate `RBXPORT_STATE_DIR`, `WRECKORDBOX_SIDECAR_DIR`, `RBXPORT_LOG_DIR`, and `WRECKORDBOX_RUNTIME_DIR=/tmp/wbx-rt`. Keep `RBXPORT_TEST=1` for read-only `master.db` browsing; unset `RBXPORT_TEST` and `RBXPORT_TEST_FIXTURE` only to test `master.db` edits on the copy (its track paths still reference your real audio files, so do not run audio tag writes).

## Run the mock-backed front end

To work on React and CSS without compiling Rust or opening any Library:

```sh
mise exec -- pnpm dev:mock
```

## Run tests

Frontend typecheck, lint, and Vitest unit tests (also run `mise exec -- pnpm build && mise exec -- pnpm budget` when changing UI code or bundles):

```sh
mise exec -- pnpm typecheck
mise exec -- pnpm lint
mise exec -- pnpm test
```

Browser specs against the mock bundle (install Chromium once; set `E2E_PORT` if port `1420` is busy):

```sh
mise exec -- pnpm exec playwright install chromium
mise exec -- pnpm build:mock
mise exec -- pnpm exec playwright test --project chromium --trace off
```

Rust checks — run **one crate at a time** with `RBXPORT_TEST=1` (avoid full `--workspace` runs; `CARGO_PROFILE_DEV_DEBUG=0 CARGO_PROFILE_TEST_DEBUG=0` keeps `target/` small):

```sh
RBXPORT_TEST=1 mise exec -- cargo test -p wreckordbox-sidecar
RBXPORT_TEST=1 mise exec -- cargo clippy -p wreckordbox-sidecar --all-targets -- -D warnings
mise exec -- cargo fmt -p wreckordbox-sidecar --check
```

**Linux-only parts and CI:** `aarch64` Linux (Omarchy / Arch) is the reference platform, and GitHub Actions CI runs **only on Ubuntu Linux**. Most crates and all three binaries build and pass tests on macOS, while `#[cfg(target_os = "linux")]` paths run only on Linux: Omarchy live theme watching (`omarchy_theme` and `theme_file` tests), Linux `/proc/self/mountinfo` + `statx` Stick checks and `udisksctl` eject, `SO_PEERCRED` socket identity and `XDG_DATA_HOME` shell identity tests, AppImage Wayland hooks, and the Xvfb native-window smoke check. State plainly in your PR what you ran on macOS and what was left to Linux CI or physical hardware.

## Point an AI agent at the repo

Instruct any coding agent to read [`CLAUDE.md`](../../CLAUDE.md) and [`AGENTS.md`](../../AGENTS.md) **first** and obey every safety rule there (never touch a real Library or mounted Stick, always set `RBXPORT_TEST=1`, never run real stem separation, never run DJ-only commands). [`docs/agents/guide.md`](../agents/guide.md) is for an agent **driving** the app on a DJ's Library through `wreckordbox` or `wreckordbox-mcp`, not for developing the codebase (update it only when adding or changing a CLI command).

## Branch, commit, and open a pull request

`main` changes only through pull requests, and CI must be green before merge. Branch off `origin/main`, commit focused changes, push your branch, and open a **draft** PR against `main`. Drafts get the quick checks; mark it ready when it is finished to run the full ones ([test tiers](test-tiers.md)):

```sh
git fetch origin
git switch -c fix/short-description origin/main
git add <files>
git commit -m "Describe what changed and why"
git push -u origin fix/short-description
```

No formal approval review is required, but reviewers check: Library and Stick safety (`RBXPORT_TEST=1`, edits routed through `rbl-library` / `wreckordbox-service`, Ledger recording, Library Protection), [ADR](../adr/0001-library-stays-in-rekordbox-format.md) alignment ([ADR 0003](../adr/0003-hard-fork-with-a-protected-core.md) adds beside `rbl-pdb`, `rbl-onelibrary`, `rbl-export`, `rbl-anlz`, and `rbl-db` without reshaping them; [ADR 0005](../adr/0005-the-library-service-stays-offline.md) keeps the service offline), clean Clippy (`-D warnings`, no production `unwrap`/`expect`/`panic!`), role tokens (`--role-*`) and `pnpm budget` (345 KB gz startup ceiling) for UI changes, [`docs/agents/guide.md`](../agents/guide.md) coverage for CLI subcommands, and an honest validation summary.

## What never goes in the repo

Never commit or include in issues or PRs: audio files, rekordbox databases, model weights, virtual environments, logs, screenshots, personal filesystem paths or hostnames, or anyone's real track, artist, playlist, or tag names.
