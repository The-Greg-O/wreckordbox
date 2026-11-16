#!/bin/bash
# Linux build hook for scripts/release/release.mjs: builds the aarch64 Linux
# release programs inside a Lima VM, from the source archive the release
# script made. Point the release at it with
#   WBX_LINUX_BUILD_HOOK=scripts/release/linux-build-lima.sh
#
#   linux-build-lima.sh <source.tar.gz> <out-dir>
#
# The hook contract (any other hook must keep it): build release binaries of
# wreckordbox, wreckordbox-mcp and wreckordbox-desktop (front end embedded,
# no installer bundle) from <source.tar.gz>, and leave them in <out-dir>,
# with `version.txt` (what `wreckordbox --version` prints) and `build-env.txt`
# (the distribution and library versions built against). Exit 3 when no
# Linux build environment is available, so a dry run can skip it.
#
# Settings (the machine's own; none has a default):
#   WBX_LIMA_VM          the VM's name (limactl list)
#   WBX_LIMA_SHARE       <host dir>:<the same dir as the build sees it>, a folder
#                        shared read-write with the VM, for the source and the output
#   WBX_LIMA_BUILD_DIR   a writable folder inside the build environment, for the
#                        unpacked source and target/ (removed afterwards)
#   WBX_LIMA_RUN         optional command prefix inside the VM that enters the
#                        build environment (e.g. a container or nspawn wrapper)
#   WBX_LIMA_TARGET_DIR  optional cargo target folder inside the build environment
#                        kept between releases (faster; cargo rebuilds what changed)
# CARGO_BUILD_JOBS (set by the release script) limits the build.
set -euo pipefail
src="${1:?usage: linux-build-lima.sh <source.tar.gz> <out-dir>}"
out="${2:?usage: linux-build-lima.sh <source.tar.gz> <out-dir>}"
unavailable() { echo "linux-build-lima: unavailable: $*" >&2; exit 3; }

for name in WBX_LIMA_VM WBX_LIMA_SHARE WBX_LIMA_BUILD_DIR; do
  [ -n "${!name:-}" ] || unavailable "$name is not set"
done
command -v limactl >/dev/null || unavailable "limactl is not installed"
status="$(limactl list --format '{{.Status}}' "$WBX_LIMA_VM" 2>/dev/null || true)"
[ "$status" = Running ] || unavailable "the VM $WBX_LIMA_VM is not running (status: ${status:-unknown})"
share_host="${WBX_LIMA_SHARE%%:*}"; share_guest="${WBX_LIMA_SHARE#*:}"
[ -d "$share_host" ] && [ -w "$share_host" ] || unavailable "$share_host is not a writable folder"

name="wbx-release-$(date +%Y%m%d%H%M%S)-$$"
stage="$share_host/$name"
mkdir -p "$stage/out"
trap 'rm -rf "$stage"' EXIT
cp "$src" "$stage/src.tar.gz"
cat > "$stage/build.sh" <<'GUEST'
#!/bin/bash
# Runs inside the Linux build environment.
set -euo pipefail
stage="$1"; build="$2/$3"; jobs="$4"; target="${5:-}"
export PATH="/usr/local/bin:$HOME/.local/bin:$PATH"
export CARGO_PROFILE_RELEASE_DEBUG=0 CARGO_BUILD_JOBS="$jobs" CI=true
# Nothing from a test shell reaches the release build.
unset RBXPORT_TEST RB_LITE_TEST RBL_MOCK RBXPORT_PERF RBX_REAL_USB RBX_USB_STICK CARGO_TARGET_DIR \
  CARGO_PROFILE_RELEASE_DEBUG_ASSERTIONS CARGO_PROFILE_RELEASE_OVERFLOW_CHECKS
for v in $(compgen -e | grep -E '^(RBXPORT_TEST|WRECKORDBOX_TEST)' || true); do unset "$v"; done
mkdir -p "$2"
free_gb=$(df -Pk "$2" | awk 'NR==2 {print int($4/1048576)}')
echo "linux: ${free_gb} GB free in $2"
[ "$free_gb" -ge 20 ] || { echo "linux: under 20 GB free in $2; not building" >&2; exit 1; }
rm -rf "$build"; mkdir -p "$build"
trap 'cd /; rm -rf "$build"' EXIT
tar -xzf "$stage/src.tar.gz" -C "$build" --strip-components=1
cd "$build"
if [ -n "$target" ]; then export CARGO_TARGET_DIR="$target"; else target="$build/target"; fi
mise trust -q mise.toml && mise install -q
mise exec -- pnpm install --frozen-lockfile
mise exec -- cargo build --release -p wreckordbox -p wreckordbox-mcp
# The window, with the front end embedded and no installer bundle (release profile).
mise exec -- pnpm tauri build --no-bundle
for bin in wreckordbox wreckordbox-mcp wreckordbox-desktop; do cp "$target/release/$bin" "$stage/out/"; done
"$target/release/wreckordbox" --version > "$stage/out/version.txt"
{
  if [ -r /etc/os-release ]; then . /etc/os-release; echo "${PRETTY_NAME:-$ID} ($(uname -m))"; fi
  ldd --version 2>&1 | head -1 || true
  if command -v pacman >/dev/null; then pacman -Q glibc webkit2gtk-4.1 gtk3 2>/dev/null || true; fi
} > "$stage/out/build-env.txt"
echo "linux: built $(cat "$stage/out/version.txt")"
GUEST

guest_stage="$share_guest/$name"
# WBX_LIMA_RUN is a prefix such as "nspu": split on spaces on purpose.
# shellcheck disable=SC2086
limactl shell "$WBX_LIMA_VM" -- ${WBX_LIMA_RUN:-} bash "$guest_stage/build.sh" "$guest_stage" "$WBX_LIMA_BUILD_DIR" "$name" "${CARGO_BUILD_JOBS:-4}" "${WBX_LIMA_TARGET_DIR:-}"
cp "$stage/out/"* "$out/"
echo "linux-build-lima: done"
