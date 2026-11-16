#!/bin/bash
# Checks a built macOS wreckordbox.app carries the CLI and the MCP server,
# and that both run from inside it against a THROWAWAY Library.
#
#   scripts/macos/check-bundle.sh [path/to/wreckordbox.app]
#
# Default app: target/release/bundle/macos/wreckordbox.app (what
# `pnpm build:macos` makes). Checks:
#   1. Contents/MacOS holds wreckordbox-desktop, wreckordbox and
#      wreckordbox-mcp (no target-triple suffix), each an arm64 Mach-O.
#   2. Lists every executable file in the bundle (each one must be signed).
#   3. `wreckordbox --version` runs from the bundle.
#   4. With a fake HOME holding only a fixture Library (made with the
#      rbl-db example), set up the way rekordbox records one (the agent's
#      options.json) and NO wreckordbox variables: `wreckordbox status`
#      starts a service on the default socket path, `tracks list` reads the
#      fixture, and `wreckordbox-mcp` answers initialize and tools/list over
#      stdio and lists tracks through that service.
# Never touches the real ~/Library: everything lives under a /tmp folder
# (short, because a socket path on macOS must stay under 104 bytes), which
# is removed at the end. Needs the repo checkout (cargo) for the fixture.
set -euo pipefail

root="$(cd "$(dirname "$0")/../.." && pwd)"
app="${1:-$root/target/release/bundle/macos/wreckordbox.app}"
macos="$app/Contents/MacOS"
fail() { echo "FAIL: $*" >&2; exit 1; }
[ -d "$macos" ] || fail "no $macos"

echo "== programs in Contents/MacOS"
for name in wreckordbox-desktop wreckordbox wreckordbox-mcp; do
  [ -x "$macos/$name" ] || fail "$macos/$name missing or not executable"
  file "$macos/$name" | grep -q "Mach-O 64-bit executable arm64" || fail "$name is not an arm64 Mach-O: $(file "$macos/$name")"
  echo "ok  $name"
done
if ls "$macos" | grep -q -- '-aarch64-apple-darwin'; then fail "a program kept its target-triple suffix"; fi

echo "== executables in the bundle (sign each)"
(cd "$app" && find Contents -type f -perm +111 | sort)

scratch="$(mktemp -d /tmp/wbxchk.XXXX)"
service_pid=""
cleanup() {
  if [ -n "$home" ] && [ -x "$macos/wreckordbox" ]; then run "$macos/wreckordbox" stop >/dev/null 2>&1 || true; fi
  rm -rf "$scratch"
}
home="$scratch/home"
run() {
  env -i HOME="$home" CFFIXED_USER_HOME="$home" TMPDIR="$scratch/tmp/" PATH=/usr/bin:/bin \
    WRECKORDBOX_IDLE_EXIT_SECS=30 "$@"
}
trap cleanup EXIT
mkdir -p "$scratch/tmp" "$home"

echo "== wreckordbox --version"
run "$macos/wreckordbox" --version || fail "--version"

echo "== fixture Library in $scratch (fake HOME, no wreckordbox variables)"
(cd "$root" && CARGO_PROFILE_DEV_DEBUG=0 cargo run -q -p rbl-db --example e2e_fixture -- "$scratch/lib" "$scratch/lib" >/dev/null)
agent="$home/Library/Application Support/Pioneer/rekordboxAgent/storage"
mkdir -p "$agent"
cp "$scratch/lib/options.json" "$agent/options.json"

echo "== wreckordbox status (from the bundle)"
status="$(run "$macos/wreckordbox" status)" || fail "status: $status"
echo "$status"
grep -q "$scratch/lib" <<<"$status" || fail "status names another Library"
sock="$(sed -n 's/^Socket: *//p' <<<"$status")"
case "$sock" in "$home/Library/Caches/wreckordbox/"*.sock) ;; *) fail "socket not in the default folder: $sock";; esac
[ -S "$sock" ] || fail "no socket at $sock"
echo "socket path is ${#sock} bytes (limit 103)"

echo "== wreckordbox tracks list"
tracks="$(run "$macos/wreckordbox" tracks list)"
sed -n 1,3p <<<"$tracks"
grep -q "Fixture Track 0" <<<"$tracks" || fail "tracks list"

echo "== wreckordbox-mcp: initialize, tools/list, one read"
answers="$(printf '%s\n' \
  '{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"check-bundle","version":"0"}}}' \
  '{"jsonrpc":"2.0","method":"notifications/initialized"}' \
  '{"jsonrpc":"2.0","id":2,"method":"tools/list"}' \
  '{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"read_tracks","arguments":{}}}' \
  | run "$macos/wreckordbox-mcp")" || fail "wreckordbox-mcp exited with an error"
echo "${answers:0:300}..."
has() { grep -q -- "$1" <<<"$answers" || fail "$2"; }
has '"id":1' "no initialize answer"
has '"serverInfo"' "initialize answer has no serverInfo"
has '"id":2' "no tools/list answer"
has '"tools":\[' "tools/list answer has no tools"
has '"id":3' "no read_tracks answer"
has 'Fixture Track 0' "read_tracks did not read the fixture through the service"
grep -q '"id":3,"jsonrpc":"2.0","result":{[^}]*"isError":true' <<<"$answers" && fail "read_tracks answered an error"
echo "tools listed: $(grep -o '"inputSchema"' <<<"$answers" | wc -l | tr -d ' ')"

echo "PASS: $app"
