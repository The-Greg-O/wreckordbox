# Releases and packaging

[Documentation](../README.md) · [Contributing](../../CONTRIBUTING.md)

wreckordbox releases are GitHub releases on this repository: a signed and
notarised macOS app (Apple silicon) and a Linux aarch64 tarball, with
checksums and release notes. They start as **pre-releases** (test builds).
There is no updater, no download index and no app store: the app never looks
for a newer version (`src-tauri/tests/it/upstream_pointers.rs`). Upstream
`rbxport`'s release automation (R2 CDN, Nix AppImage seeding, Microsoft Store)
was removed and is not used.

One script makes a release: `scripts/release/release.mjs`. It runs on the
owner's Mac, which holds the signing identity and the notarisation
credentials in its keychain; they never leave it (moving signing to GitHub
Actions is a later, separate decision). Anyone can run it with `--dry-run`,
which builds and checks everything but signs, notarises and publishes
nothing.

## Version numbers

`YEAR.MONTH.RELEASE`, counted from 1 in each month: `2026.12.1` is the first
build given out in December 2026. The month has no leading zero, so a version
is also a valid semantic version (the build tools need one), and a later one
always sorts higher. Every build that leaves the build machine gets a new
number, a test build included. The numbers say when, not what changed: that is
the release notes' job.

The window shows the version at the left of the status line; Preferences ›
About adds the build's date and commit. `wreckordbox status` gives all three.

What decides whether two builds can share a Library is not the version but the
Sidecar's `schema_version` (`crates/wreckordbox-sidecar/src/store.rs`).

## Updating in place

A build is only programs: the Library, the Sidecar, preferences and offline
copies are elsewhere, so an update replaces the programs and nothing else.
Nothing is uninstalled.

- On Linux each build has its own folder, `~/.local/opt/wreckordbox/<version>/`,
  and `current` is a link to the one in use. The launcher and the commands go
  through the link. An update adds a folder and moves the link; going back
  moves it again.
- On macOS, replacing `wreckordbox.app` does the same.
- A newer build may bring the Sidecar to a newer schema the first time it
  opens a Library, in one transaction. An older build then refuses that
  Library (`SidecarError::Newer`) rather than damage it. So take a snapshot
  or a backup of the Library before an update; to go back across a schema
  change, restore it too.

## What needs what

| Step | Where | Needs |
|---|---|---|
| Set the version, merge to `main` by pull request | anywhere | write access |
| Tag the version on `main` and push the tag | anywhere | write access (the owner decides when) |
| Build and check the macOS app | an Apple silicon Mac | Xcode command-line tools, mise |
| Sign, notarise, staple | **the owner's signing Mac** | the Developer ID identity, a notary profile, the build keychain |
| Build the Linux aarch64 programs | a Linux aarch64 build environment (on the owner's Mac: a Lima VM) | a Linux build hook |
| Publish the GitHub release | anywhere `gh` is signed in | write access |

## Cutting a release

1. **Version.** On a branch, set the version everywhere the app takes it from
   and open a pull request to `main`:

   ```sh
   mise exec -- node scripts/sync-version.mjs --version 2026.12.1
   ```

   That writes `package.json`, `src-tauri/tauri.conf.json`, the Cargo
   workspace version and the workspace crates in `Cargo.lock`.
2. **Tag.** After the pull request is merged, run the full validation on
   `main` by hand (Actions, Validate, Run workflow: a merge starts none) and
   wait for it to pass. Then tag that commit of `main` and
   push the tag. Release tags are `v` and the version (`v2026.12.1`) and are never moved
   or replaced; a broken release gets a new version.

   ```sh
   git fetch origin && git tag -a vX.Y.Z -m "wreckordbox X.Y.Z" origin/main && git push origin vX.Y.Z
   ```

   **Upstream's tags.** This repository still carries upstream `rbxport`'s
   own tags, `v0.1.0` to `v1.10.0`, on commits that are in `main`'s history.
   A wreckordbox release must not reuse one of those names (a tag is never
   moved), and the script refuses a tag whose tree has no `crates/wreckordbox`.
   They also make `pnpm dev` (`sync-version.mjs` without arguments) set the
   version to upstream's newest, `1.10.0`, in any checkout that has them.
   wreckordbox's own numbers start with the year, so they are above all of
   upstream's, and the newest tag is wreckordbox's once there is one.
3. **Notes.** Write the human part of the release notes in a file outside the
   checkout: a short summary first, then `## What is new` and `## Known
   issues` (any other `## ` section is kept after them):

   ```markdown
   The first wreckordbox test build.

   ## What is new
   - ...

   ## Known issues
   - ...
   ```

4. **Dry run**, from a clean checkout (any branch; the script builds the tag,
   not the checkout; to set one up on a Mac, see [Start here](start-here.md)):

   ```sh
   node scripts/release/release.mjs v0.1.0 --dry-run --notes ~/notes-0.1.0.md
   ```

   Read what it prints: the artifacts and their sizes, `check-bundle.sh`'s
   output, the Linux tarball's contents, and the release notes in full. Bead
   and pull-request titles are copied into the notes as they are, and the
   notes are public: nothing private (track, playlist or tag names) may be in
   them.
5. **Release**, on the signing Mac, with the signing settings in the
   environment (below):

   ```sh
   node scripts/release/release.mjs v0.1.0 --notes ~/notes-0.1.0.md
   ```

   It prints what it will publish and asks for the tag to be typed before it
   runs `gh release create` (`--yes` skips the question, for a script).
   `--draft` publishes a draft to look at on GitHub first; `--no-prerelease`
   makes a full release.

The artifacts stay in `target/releases/<tag>/` (`--out` changes it):
`wreckordbox-<version>-macos-arm64.dmg`, `wreckordbox-<version>-linux-aarch64.tar.gz`,
`SHA256SUMS`, `release-notes.md`, `check-bundle.log` (and `check-bundle-signed.log`
after signing), `macos-contents.txt` and `linux-contents.txt`. Do not pass a dry
run's `release-notes.md` back as `--notes`: the script refuses it (it carries the
"Dry run" banner).

## What the script checks and does

Before building, it refuses when:

- the checkout it runs from has uncommitted or untracked files;
- the tag is not on the remote (it never creates, moves or pushes a tag), the
  tag is not on the remote's `main`, a local tag of that name points
  elsewhere, or the tag's tree has no `crates/wreckordbox` (one of upstream's
  tags);
- the shell is set up for tests or mocks: `RBXPORT_TEST` (or any
  `RBXPORT_TEST_*`), upstream's `RB_LITE_TEST`, `RBL_MOCK`, `RBXPORT_PERF`,
  `RBX_REAL_USB`, `RBX_USB_STICK`, `WRECKORDBOX_TEST*`, or release-profile
  overrides of debug assertions or overflow checks. It refuses rather than
  unsetting them;
- the `--notes` file is a dry run's generated notes;
- `--previous` names a tag that is not below this one on the remote, or one of
  upstream's tags;
- (unless `--dry-run`) no notes file, no signing settings, or no Linux build
  hook is given (`--skip-linux` publishes without Linux on purpose); or the
  signing keychain is missing or unreadable, or does not hold the identity
  (`sign-macos.sh --preflight`, after `WBX_KEYCHAIN_UNLOCK`), so a keychain
  the session cannot read stops it before the long build;
- (unless `--dry-run`) `gh release list` fails, so the previous release
  cannot be known. Later, `gh pr list` failing, or `bd` failing in a
  `--beads-dir` that was given, stops a real release too; a dry run warns and
  carries on.

Then, in a temporary `git worktree` at the tag (removed at the end;
`--keep-worktree` keeps it):

1. **Version.** `package.json`, `tauri.conf.json`, the Cargo workspace version
   and `Cargo.lock`'s `wreckordbox`, `wreckordbox-mcp` and `rbxport` must all
   say the tag's version. After the build the app's `Info.plist` and the
   bundled `wreckordbox --version` (and the Linux one) must say it too.
2. **No test features.** `cargo tree -e normal,build,features --target all`
   over the shipped packages must show no workspace crate with a test-only
   feature (`testing`, `test-faults` and the like); those are only ever
   enabled by tests (dev-dependencies). The builds are release builds
   (`tauri build` without `--debug`, `cargo build --release`), so the
   debug-only test port is not in them, and the front end is the production
   bundle (`pnpm build`, never the mock).
3. **macOS.** `pnpm install --frozen-lockfile`, `pnpm build:macos` (the window
   with the `wreckordbox` CLI and `wreckordbox-mcp` inside it, in
   `Contents/MacOS`), then `scripts/macos/check-bundle.sh` (layout, versions,
   the CLI and MCP running from the bundle against a throwaway fixture
   Library). Then `scripts/release/sign-macos.sh`: every Mach-O inside is
   signed with the hardened runtime, then the app with
   `src-tauri/entitlements.plist`; a strict deep verify; notarisation (waits
   for Apple; refuses unless accepted); stapling; and `spctl --assess` must
   report a notarised Developer ID app (each tool's output is printed in full
   when it fails). The signed app is then checked again: its `Info.plist`,
   the bundled `wreckordbox --version` and `check-bundle.sh`, so the hardened
   runtime is known not to stop the programs. Then
   `scripts/release/make-dmg.sh` packs the app, a link to Applications and a
   `Licences` folder (`LICENSE`, `LICENSING.md` and Rubber Band's `COPYING`,
   the GPL text) into a disk image, which is signed, notarised and stapled
   too. A dry run packs the unsigned app (the output folder holds a
   `DRY-RUN` file).
4. **Linux.** A source archive of the tag goes to the Linux build hook, which
   builds `wreckordbox`, `wreckordbox-mcp` and `wreckordbox-desktop` in the
   release profile. They must be aarch64 ELF programs, and the hook's
   `version.txt` must say the tag's version; they are packed with a
   `README.md` (how to run them, what they were built on), `LICENSE`,
   `LICENSING.md` and `COPYING`.
5. **Notes and checksums.** `SHA256SUMS` for the artifacts, and
   `release-notes.md`: the notes file, how to install on macOS and Linux
   (Applications first, the first-start copy of the Library, Library
   Protection), the pull requests merged into `main` since the previous
   release (`gh pr list`), the closed beads named in the commits since then
   (`--beads-dir`: a folder where `bd` finds the beads, read with
   `--readonly`), and the checksums. The previous release is the newest lower
   version tag on `main` whose tree has `crates/wreckordbox` and that has a
   GitHub release here (in a dry run against a remote that is not on GitHub,
   any such tag), so upstream's own tags never count; `--previous` overrides
   it, and `--previous none` covers everything up to the tag.
6. **Publish** (not in a dry run): `gh release create <tag> --verify-tag
   --prerelease --title ... --notes-file release-notes.md <artifacts>
   SHA256SUMS`. `--verify-tag` makes `gh` stop rather than create a missing
   tag.

Cargo uses 4 build jobs (`--jobs`), so a release can share the machine.

## Signing settings

All three are required to sign, and none has a default. They live on the
signing Mac, for example in a file outside the repository that the operator
sources before a release:

| Variable | What |
|---|---|
| `WBX_SIGN_IDENTITY` | the codesign identity, `Developer ID Application: <name> (<team id>)` |
| `WBX_SIGN_KEYCHAIN` | path of the keychain holding that identity and the notary profile |
| `WBX_NOTARY_PROFILE` | the `xcrun notarytool store-credentials` profile name in that keychain |
| `WBX_KEYCHAIN_UNLOCK` | optional: a command that unlocks that keychain (the script never handles a password) |

Over SSH the login keychain is not readable on macOS; run the release from a
desktop session or one that can read it.

`scripts/release/sign-macos.sh --preflight` checks these settings, the
keychain and the identity without signing anything.

## Changing the script

`node --test scripts/release/*.test.mjs` (CI runs every `scripts/**/*.test.mjs`):
`lib.test.mjs` checks the logic; `release.test.mjs` runs `release.mjs` and
`sign-macos.sh` against a throwaway local remote and clone and checks every
refusal that happens before a build. Neither needs the network, a build or a
keychain. A refusal you add belongs in `release.test.mjs`.

## The Linux build hook

`--linux-hook <program>` or `WBX_LINUX_BUILD_HOOK` names a program called as
`<hook> <source.tar.gz> <out-dir>`. It must leave the three release programs
in `<out-dir>` with `version.txt` (what `wreckordbox --version` prints; the
release refuses without it), and should leave `build-env.txt` (distribution, glibc, webkit2gtk-4.1 and gtk3
versions, copied into the tarball's README). It exits 3 when no Linux build
environment is available: a dry run then skips Linux with a message, a real
release refuses. The Linux build should match the distribution the programs
are for (glibc, webkit2gtk-4.1, gtk3): build on the oldest one you support.

`scripts/release/linux-build-lima.sh` is such a hook for a Lima VM. It needs
`WBX_LIMA_VM` (the VM), `WBX_LIMA_SHARE` (`<host folder>:<the same folder as
the build sees it>`, shared read-write), `WBX_LIMA_BUILD_DIR` (a writable
folder in the build environment; the unpacked source and its `target/` are
removed afterwards), optionally `WBX_LIMA_RUN` (a command prefix that enters
the build environment inside the VM) and `WBX_LIMA_TARGET_DIR` (a cargo target
folder kept between releases). It refuses to build with under 20 GB free, and
unsets test and release-profile override variables inside the build
environment.

## Building for yourself

Without a release, build release programs from a checkout:

```sh
mise exec -- pnpm install --frozen-lockfile
mise exec -- cargo build --release -p wreckordbox -p wreckordbox-mcp
mise exec -- pnpm tauri build --no-bundle      # the window, with the front end embedded
mise exec -- pnpm build:macos                  # macOS: the app with the CLI and MCP inside
```

This produces `target/release/wreckordbox-desktop` (the window),
`target/release/wreckordbox` (the CLI and on-demand Library service) and
`target/release/wreckordbox-mcp` (the stdio MCP server), or on macOS
`target/release/bundle/macos/wreckordbox.app`, unsigned.

## Versions and `sync-version.mjs`

`node scripts/sync-version.mjs --version X.Y.Z` updates the three version
files plus the workspace crate entries in `Cargo.lock`, leaving third-party
versions alone. `pnpm dev` runs it with no arguments, which sets the version
from the newest `v*` tag merged into `HEAD`: review any incidental
version-file changes before committing.

Production front-end builds (`pnpm build`) obfuscate application JavaScript
chunks (excluding `vendor`) and omit source maps, as upstream's Vite
configuration does; development and mock builds stay readable.

## Inherited Linux AppImage notes

No AppImage is released now, but two AppImage workarounds from upstream remain
tested in `scripts/` and `src-tauri/`:

### Linux AppImage GTK hook

An AppImage's `AppRun` hook exports `GTK_THEME=Adwaita:light` or
`Adwaita:dark`. `scripts/appimage-gtk-hook.mjs` installs and verifies the
pinned plugin in `packaging/appimage/linuxdeploy-plugin-gtk.sh`, which queries
the desktop color-scheme portal first. Keep `scripts/appimage-gtk-hook.test.mjs`
passing if touching `packaging/appimage/`.

### Linux AppImage blank window

Bundled `libwayland-client` inside an AppImage can conflict with rolling-release
host Mesa drivers (`EGL_BAD_PARAMETER`). `src-tauri/src/appimage_wayland.rs`
re-executes an AppImage launch once with the host's `libwayland-client` in
`LD_PRELOAD` and `DESKTOPINTEGRATION=1` unless `RBXPORT_WAYLAND_PRELOAD=1` is
set.
