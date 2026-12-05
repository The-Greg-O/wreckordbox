# Architecture

[Documentation](../README.md) · Next: [Development conventions](conventions.md)

One background Library service (`wreckordbox-service`) owns the rekordbox-format
Library (`master.db` and `USBANLZ`) and the Sidecar (`sidecar.db` and Stems) so
there is always a single writer ([ADR 0002](../adr/0002-library-service-owns-the-library.md)).
The desktop window (`wreckordbox-desktop`), the headless `wreckordbox` CLI, and
the `wreckordbox-mcp` stdio MCP server are clients of that service. While the
desktop window is open, it hosts the service in-process on its own
`LibraryCore`; when the window is closed, any CLI or MCP call starts the
service on demand and lets it exit after five idle minutes.

```mermaid
flowchart LR
    CLI["wreckordbox CLI"] --> Socket["Unix socket JSON-lines"]
    MCP["wreckordbox-mcp"] --> Socket
    Socket --> Service["wreckordbox-service"]
    UI["React views and hooks"] --> IPC["src/ipc"]
    IPC --> Shell["Tauri shell (wreckordbox-desktop)"]
    IPC --> Mock["Browser mock backend"]
    Shell --> Service
    Shell --> Core["rbl-library (LibraryCore)"]
    Service --> Core
    Service --> Sidecar["wreckordbox-sidecar (Facts, Ledger, Stems, Mutants)"]
    Core --> Index["rbl-index"]
    Core --> DB["rbl-db (SQLCipher master.db)"]
    Shell --> Services["rbl-deck, rbl-analysis, rbl-export, rbl-backup, rbl-link"]
```

## Repository layout

| Path | What is there |
| --- | --- |
| `src/` | The React interface. `views/` holds the screens (including `views/shell/` for the four-view shell), `store/` the state hooks, `ipc/` the only code allowed to call the backend, `i18n/` the strings, `styles/` the design and skin role tokens. |
| `src-tauri/` | The Tauri 2 desktop shell (Cargo package `rbxport`, binary `wreckordbox-desktop`): Tauri commands, `AppState`, `service_host.rs`, windows, menus, Omarchy theme watcher, logging. |
| `crates/` | Independent Rust crates: upstream's `rbl-*` library/format/audio/LINK crates and this fork's `wreckordbox*` service, CLI, MCP, Sidecar, rendering, Set plan, and Stick-safety crates. None depends on Tauri. |
| `separation-engine/` | Out-of-process Python stem-separation worker spoken to over JSON lines on stdio (`stems.separate`); tests use its fake worker. |
| `e2e/` | Playwright browser tests run against the mock bundle (`dist-mock/`). |
| `docs/` | ADRs (`adr/`), agent guides (`agents/`), window design (`design/`), developer guides (`development/`), user guides (`user/`), and format references (`reference/`). |
| `scripts/` | Build, locale, bundle-budget, CI lane-selection, and headless screenshot utilities. |
| `public/locales/` | Generated UI locale catalogs. |

> **Why crate and variable names mix `rbl-*` / `rbxport` and `wreckordbox*`:**
> Per [ADR 0003](../adr/0003-hard-fork-with-a-protected-core.md), the player-format
> crates stay close to upstream so compatibility fixes cherry-pick cleanly, and
> existing crate names (`rbl-*`, root package `rbxport`) plus `RBXPORT_*`
> environment variables keep upstream's names until a dedicated rename
> migration runs. User-facing binaries (`wreckordbox-desktop`, `wreckordbox`,
> `wreckordbox-mcp`), the bundle identifier (`com.wreckordbox.app`), and user
> data/config directories (`wreckordbox/`) already use wreckordbox's own names.

### The crates

Use the [crate guide](../../crates/README.md) to find each crate's README, code
map, safety contracts, and focused checks.

#### Fork crates (`wreckordbox*`)

| Crate | Job |
| --- | --- |
| `wreckordbox-service` | The Library service, its Unix-socket client, and the JSON-lines protocol between them; owns the Library lock and Sidecar. |
| `wreckordbox` | The headless `wreckordbox` CLI client and background service entry point (`serve`). |
| `wreckordbox-mcp` | Stdio Model Context Protocol server wrapping safe `wreckordbox-service` operations for AI assistants (omitting DJ-only destructive/unlock decisions). |
| `wreckordbox-sidecar` | The Sidecar store beside `master.db`: Facts, Judgements vs Measurements, audio fingerprints, Tag schema, Decisions, Runs, durable Ledger, Unwind, Stems, and Mutants. |
| `wreckordbox-intensity` | Measured continuous Intensity over a track's length, on one fixed scale, checked against Energy. |
| `wreckordbox-sound` | Sound profile: an audio model's vector for each ten seconds of a track and their mean, the model's log-mel front end, the stored shape and cosine similarity. No model runtime and no network: the Library service uses it. |
| `wreckordbox-sound-model` | The sound model itself, for the `wreckordbox` CLI and `wreckordbox-mcp` only (ADR 0010): the ONNX Runtime embedder, where the model file is fetched from and how it is checked, and the measuring a client does. |
| `wreckordbox-render` | Offline rendering of Stem/Mutant audio with key shift and tempo stretch via `rbl-deck`'s stretcher. |
| `wreckordbox-native-stems` | Writes separated Stems to a Spare stick in the published AZ-MODS Ogg Vorbis layout (implemented from specification only; no GPL-3.0 code). |
| `wreckordbox-setplan` | Builds ordered Set plans and transition notes from plain-text Recipes. |
| `wreckordbox-stick-protection` | Backend-enforced Stick lock/unlock state and volume identity checks. |
| `wreckordbox-stick-outline` | Reads and summarises what a mounted Stick already holds. |
| `wreckordbox-stick-write` | Shared Stick dry-run planning, plan-token binding, and load verification between the service and the window. |

#### Inherited library, audio, export, and LINK crates (`rbl-*`)

| Crate | Job |
| --- | --- |
| `rbl-core` | Shared IDs, time formats, path helpers, and durable file publication. |
| `rbl-db` | Opens rekordbox's SQLCipher `master.db` (protected core, ADR 0003). `write.rs` holds database mutations; `fixture.rs` builds throwaway test Libraries. |
| `rbl-index` | Loads the Library into memory as columns for fast sorting, filtering, and searching. |
| `rbl-library` | `LibraryCore`: holds the loaded index, open views, undo/redo history, Ledger recorder hook, and single edit path. |
| `rbl-anlz` | Reads and writes rekordbox ANLZ files (`.DAT`, `.EXT`, `.2EX`): beat grids, cues, phrases, waveforms (protected core, ADR 0003). |
| `rbl-audio` | Audio decoding and export format conversion (WAV, AIFF, MP3 via Symphonia, Rubato, and LAME). |
| `rbl-analysis` | Offline tempo, beat grid, key, and waveform DSP, plus extensible stage runner. |
| `rbl-deck` | Two-deck real-time playback, key-locked time stretching (Rubber Band / WSOLA), beat/key sync, and waveform scrubbing. |
| `rbl-export` | Orchestrates USB export and selective sync across `export.pdb` and `exportLibrary.db` (protected core, ADR 0003). |
| `rbl-pdb` | Legacy DeviceSQL `export.pdb` binary format (protected core, ADR 0003). |
| `rbl-onelibrary` | SQLCipher `exportLibrary.db` / Device Library Plus format (protected core, ADR 0003). |
| `rbl-devices` | Removable-volume discovery, inspection, and safe eject. |
| `rbl-backup` | Library + Sidecar backup archives and recoverable restore journals. |
| `rbl-link` | PRO DJ LINK orchestration: beacon, RemoteDB server, and NFSv2 audio delivery. |
| `rbl-prolink` | PRO DJ LINK announcement and status packet codecs. |
| `rbl-dbserver` | RemoteDB browsing protocol (TCP 12523). |
| `rbl-nfs` | Read-only NFSv2 audio server for players. |
| `rbl-fakecdj` | Loopback protocol test client (not a firmware emulator). |
| `rbl-difftool` | Read-only `master.db` snapshot diffing around rekordbox actions. |

## The view shell

The window defaults to a view shell
([ADR 0007](../adr/0007-the-window-is-four-views-in-the-omarchy-look.md)): one frame (top bar with view tabs, player, tree, status line)
whose working area changes between the Library, Intake, Review and Stick
views. The shell is `src/views/shell/ViewShell.tsx`; the views and their
keys are listed in `src/lib/shellViews.ts`. It is built beside the old
layout. The preference `view.viewShell` defaults to true for new installs
and existing preferences without an explicit value; a stored false keeps the
old layout. There is no Preferences control. Legacy browser tests explicitly
store false, while shell tests use
`enableViewShell` from `e2e/helpers.ts`. `AppBody` in `src/app/App.tsx`
makes the tree, the deck, the track list, the status bar and the dialogs
once and places them in whichever layout is on, so it remains the owner of
playback, the loaded track and the tree's selection in both. The shell has
its own tree (`src/views/shell/ShellTree.tsx`, rows from
`src/lib/shellTree.ts`): the Library with its Intake and Problems queues,
every playlist, Set plans and each mounted Stick, where choosing a row
opens it in the view it belongs to. The shell's
layout answers to the window's own width through a container query, with
the breakpoint from `docs/design/tokens.md` (`src/styles/tokens-shell.css`).
The old layout goes when every view has moved (ticket #77).

## How a request flows

1. A React view calls a typed method on `getBackend()` in `src/ipc/client.ts`
   (`invoke(...)` in Tauri, or `backend-mock.ts` in browser mode).
2. `src-tauri/src/` runs blocking work off the UI thread against `AppState`
   (`state.rs`) or the in-process hosted `wreckordbox_service::Service`
   (`service_host.rs`).
3. The frontend never materialises the full Library: it opens a sorted/filtered
   view on `rbl-index` and fetches visible row slices as the virtual table
   scrolls.

Every Library mutation — whether initiated from the window, `wreckordbox`,
`wreckordbox-mcp`, Projection, Review acceptance, Round-trip, or LINK — passes
through the single edit path on `rbl_library::LibraryCore`, honours Library
Protection, writes an attributed entry to the Sidecar's Ledger (`ledger-write-paths.md`),
refreshes affected index columns, and emits `library:changed` (or
`tag-list:changed`) so both the hosting window and subscribed socket clients
update immediately.

### The window and the Library service

While `wreckordbox-desktop` is open, it hosts [`wreckordbox-service`](../../crates/wreckordbox-service/README.md)
in its own process on the same `LibraryCore` (`src-tauri/src/service_host.rs`).
Before opening the Library, the window acquires the Library's lock (on the
folder holding `master.db`, with `.wreckordbox-service.lock` beside it where
writing is allowed; never a file on a locked Stick), asking any standalone background service to stop first so
there is never more than one writer. If another window already holds the lock
or the hosted service stops, writes are refused and `service:stopped` is sent to
the UI.

A Library on a locked Stick is read without a byte written to the Stick:
`LibraryCore::open_read_only` and a service by itself open it read-only and
immutable there, and refuse it (`stick_protected`) while a journal or a
write-ahead log beside `master.db` says a write was left unfinished
(`crates/rbl-library/src/locked_stick_read.rs`). The window's own first
load of the Library does not go that way yet.

### Library edit sequence

```mermaid
sequenceDiagram
    participant Caller as UI / CLI / MCP
    participant Host as AppState or Service
    participant Core as LibraryCore
    participant Ledger as Sidecar Ledger
    participant DB as rbl-db Writer
    participant Index as rbl-index snapshot
    Caller->>Host: Attributed edit request
    Host->>Core: Serialize; check Library Protection & recovery
    Core->>Ledger: Reserve write intent
    Core->>DB: Open guarded writer and apply edit
    DB-->>Core: Result
    alt Edit succeeds
        Core->>Ledger: Record before/after values in Run
        Core->>Index: Refresh affected columns
        Index-->>Core: New generation
        Core-->>Host: Emit library_changed / library:changed
        Host-->>Caller: Result + Run metadata
    else Edit fails
        Core->>Ledger: Settle refused intent (or retain barrier on crash)
        Core-->>Host: Contextual error
        Host-->>Caller: Typed error
    end
```

### Audio execution boundaries

Playback separates control, file decoding, and real-time rendering. See
[`rbl-deck`](../../crates/rbl-deck/README.md) for callback contracts.

```mermaid
flowchart LR
    Control[Control side] -->|Commands| Decode[Decode worker per deck]
    File[Audio file] --> Decode
    Decode -->|Generation-tagged blocks| Ring[Deck ring buffers]
    Ring --> Callback[Audio callback: mix and render]
    Callback --> Output[Audio sink]
    Callback -->|Publish positions| Clock[Atomic clocks]
    Clock -->|Read snapshots| Control
```

The real-time callback never performs file I/O, steady-state allocation, or
blocking lock acquisition.

## Where to start for a feature

| Feature | Main entry points |
| --- | --- |
| CLI & MCP agent tools | `crates/wreckordbox/src/main.rs`, `crates/wreckordbox-mcp/`, `crates/wreckordbox-service/`, `docs/agents/guide.md`. |
| Sidecar, Facts, Projection, Review, Ledger | `crates/wreckordbox-sidecar/`, `crates/wreckordbox-service/`, `src-tauri/src/review_view.rs`, `docs/development/ledger-write-paths.md`. |
| View shell, Intake, and Omarchy themes | `src/views/shell/`, `src-tauri/src/intake_*.rs`, `src-tauri/src/omarchy_theme.rs`, `src-tauri/src/theme_file.rs`, `docs/design/`. |
| Collection browsing | `src/store/useTrackView.ts`, `src-tauri/src/commands.rs`, `crates/rbl-index/`. |
| Library metadata and playlists | `src-tauri/src/commands.rs`, `src-tauri/src/details.rs`, `crates/rbl-library/`, `crates/rbl-db/src/write.rs`. |
| Analysis queue | `src/store/useAnalysis.ts`, `src-tauri/src/analysis.rs`, `crates/rbl-analysis/`. |
| Playback, Stems, and Mutants | `src/store/usePlayback.ts`, `src-tauri/src/player.rs`, `src-tauri/src/mutant_window.rs`, `crates/rbl-deck/`, `crates/wreckordbox-render/`, `separation-engine/`. |
| Stick protection, dry-run, and USB export | `crates/wreckordbox-stick-protection/`, `crates/wreckordbox-stick-write/`, `crates/rbl-export/`, `rbl-pdb`, `rbl-onelibrary`, `rbl-anlz`, `src-tauri/src/stick_*.rs`. |
| LINK | `src-tauri/src/link.rs`, `crates/rbl-link/`, `rbl-prolink`, `rbl-dbserver`, `rbl-nfs`. |
| Backups and restore | `src-tauri/src/backups.rs`, `crates/rbl-backup/`, `crates/wreckordbox-service/`. |
| Preferences and About | `src-tauri/src/preferences.rs`, `src/views/settings/`. (There is no updater; see `src-tauri/tests/it/upstream_pointers.rs`.) |
| macOS scripting | `src-tauri/src/scripting/`; see [AppleScript](../user/applescript.md). |

## Fixture-based tests

The fork’s public tests use generated audio and disposable SQLCipher fixtures.
Upstream-only proprietary firmware harness scripts have been removed. Physical
player verification remains a separate manual check by the DJ.
