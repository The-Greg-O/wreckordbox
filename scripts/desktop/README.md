# macOS desktop regression tests

Run `pnpm desktop:test` in a logged-in macOS 14+ GUI session. Requires Rust, Node/pnpm, the Swift compiler,
Finder, an audio output, and Accessibility/event-posting permission for the
runner. Missing input permission fails the suite; native cases are never
silently skipped.

No CI lane runs this suite: run it by hand on a Mac before trusting a Mac
build. It drives the default window (the view shell), not the old layout.

`pnpm desktop:test --no-build` reuses the exact test binary checked by a SHA-256
stamp. `--expanded-only` is a development filter; a result counts only from the full suite.
The main WKWebView is asserted to be **1200 × 800 logical pixels**, with the
normal app's overlay title bar. Test-only sizing and non-resizability do not
change the normal app configuration. Native drags put Finder beside the test
window; targets are measured from the current DOM and native window bounds.
An exclusive per-user lock prevents two desktop suites competing for input.
Answer any system dialog on the screen first: a drag whose start or target is
covered fails and names the app in the way, and the cancelled drag presses
Escape, which an open dialog could take as its answer.

The embedded production frontend runs in a **debug Tauri shell**. Ordinary UI
cases dispatch DOM events through the existing debug-only loopback bridge, then
use real IPC/Rust/SQLCipher. Native drag cases use Accessibility to locate the
generated file in Finder and CoreGraphics to post mouse drags. They require
trusted native drag events, check the original imported path independently in
SQLCipher, and save event evidence. No DOM `File` or `DataTransfer` is fabricated.
Finder windows opened by the helper are closed; a reused existing window is
left open and its previous bounds are restored.

The full suite has 30 scenarios. Coverage includes:

- Library Protection by default; hot cues set and cleared on the Intake pads,
  with undo/redo, waveform markers, repeated edits, edits during playback, the
  Track Filter, and full-process cue persistence.
- Playlist creation/rename and undo/redo; Energy writes and undo/redo checked
  independently in the encrypted database.
- Finder drops of Unicode filenames, multiple files and nested folders;
  duplicate handling, cancelled drags, invalid targets and unsupported files.
- Missing audio refusal; analysis of deterministic 120 BPM audio with saved
  analysis artifacts; beat jumps on the analysed grid.
- Stick Protection: no export until the Stick is unlocked by its name and the
  write is held for. The destination carries the test-only marker that makes a
  temporary folder count as a Stick.
- Desktop-menu export and repeat export to a temporary volume directory, with
  independent parsing/verification of Device Library and OneLibrary.
- Preferences backup creation and ZIP integrity, cross-window Library Protection,
  and persistence of imported tracks, playlists, metadata and analysis.

Every run owns an encrypted fixture library, generated audio, state/backups and
export destination under a fresh temporary directory. `RB_LITE_TEST=1` and
`RBXPORT_TEST=1` remain enabled. Only the explicitly named, canonical temporary
fixture with the fixture key can write in a debug build. `RB_LITE_FAKE_VOLUMES`
replaces the device list with the temporary destination; no real disk is used.
A fresh UUID WebKit store is shared by test windows and reused across process
restarts. The first launch asserts that its preference store is empty.

Evidence goes to `desktop-test-results/<run>/`: scenario results, process logs,
native drag event JSON, parsed export read-back, and page HTML on failure when
the webview responds. The printed temporary fixture is retained for inspection.

Not covered: memory cues set by hand, loops and the two-deck player, which the
default window has no controls for, and cue keys.

Boundaries: DOM cases do not test physical pointer hit-testing or OS keyboard
accelerators. Native drags require an unlocked GUI session and exclusive input.
Signing, installers, physical USB/player behavior, RBXport Restore, large-library
endurance and the exact issue #486 freeze remain separate validation work.
