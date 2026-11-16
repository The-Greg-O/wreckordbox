#!/bin/bash
# Signs, notarises and staples a built wreckordbox.app in place, then checks it
# with Gatekeeper. Run by scripts/release/release.mjs; usable by hand.
#
#   scripts/release/sign-macos.sh <path/to/wreckordbox.app> <entitlements.plist>
#   scripts/release/sign-macos.sh --preflight
#
# --preflight checks only what signing needs (the settings, the keychain file,
# the unlock command, the identity in the keychain) and signs nothing: the
# release script runs it before building, so a keychain it cannot read stops
# the release before a 25-minute build rather than after.
#
# Everything that names a person or a secret comes from the environment, with
# no defaults; it refuses to sign without them:
#   WBX_SIGN_IDENTITY    codesign identity ("Developer ID Application: <name> (<team>)")
#   WBX_SIGN_KEYCHAIN    path of the keychain holding the identity and the notary profile
#   WBX_NOTARY_PROFILE   notarytool keychain profile (xcrun notarytool store-credentials)
#   WBX_KEYCHAIN_UNLOCK  optional: a command run first that unlocks that keychain
#                        (kept on the signing machine; this script never sees a password)
#
# Order (as Apple requires, inside out): every Mach-O in Contents other than
# the main program (wreckordbox, wreckordbox-mcp, any dylib) with the hardened
# runtime and no entitlements; then the app with the entitlements. Then a
# strict deep verify, notarisation (waits for Apple), stapling, and
# `spctl --assess`. Any failure stops it.
set -euo pipefail

fail() { echo "sign-macos: $*" >&2; exit 1; }
usage="usage: sign-macos.sh <wreckordbox.app> <entitlements.plist> | --preflight"
preflight=0
if [ "${1:-}" = "--preflight" ]; then preflight=1; else
  app="${1:?$usage}"
  entitlements="${2:?$usage}"
fi

missing=()
for name in WBX_SIGN_IDENTITY WBX_SIGN_KEYCHAIN WBX_NOTARY_PROFILE; do
  [ -n "${!name:-}" ] || missing+=("$name")
done
[ ${#missing[@]} -eq 0 ] || fail "refusing to sign: ${missing[*]} not set (no defaults)"
if [ "$preflight" = 0 ]; then
  [ -d "$app/Contents/MacOS" ] || fail "no app at $app"
  [ -f "$entitlements" ] || fail "no entitlements at $entitlements"
fi
[ -f "$WBX_SIGN_KEYCHAIN" ] || fail "no keychain at $WBX_SIGN_KEYCHAIN"
main="wreckordbox-desktop"
[ "$preflight" = 1 ] || [ -x "$app/Contents/MacOS/$main" ] || fail "no $main in the app"

if [ -n "${WBX_KEYCHAIN_UNLOCK:-}" ]; then
  echo "sign-macos: unlocking the keychain (WBX_KEYCHAIN_UNLOCK)"
  bash -c "$WBX_KEYCHAIN_UNLOCK" || fail "WBX_KEYCHAIN_UNLOCK failed"
fi
identities="$(security find-identity -v -p codesigning "$WBX_SIGN_KEYCHAIN" 2>&1)" \
  || { echo "$identities" >&2; fail "security could not read the keychain $WBX_SIGN_KEYCHAIN (over SSH a Mac's keychain is not readable: run from a desktop session)"; }
grep -qF "\"$WBX_SIGN_IDENTITY\"" <<<"$identities" \
  || { echo "$identities" >&2; fail "no valid codesigning identity named by WBX_SIGN_IDENTITY in the keychain"; }
if [ "$preflight" = 1 ]; then echo "sign-macos: preflight OK (identity found in the keychain)"; exit 0; fi

sign() { codesign --force --options runtime --timestamp -s "$WBX_SIGN_IDENTITY" --keychain "$WBX_SIGN_KEYCHAIN" "$@"; }

echo "== sign the programs and libraries inside"
while IFS= read -r -d '' f; do
  file -b "$f" | grep -q "Mach-O" || continue
  echo "sign ${f#"$app/"}"
  sign "$f"
done < <(find "$app/Contents" -type f \( -perm +111 -o -name "*.dylib" \) ! -path "*/MacOS/$main" -print0)

echo "== sign the app"
sign --entitlements "$entitlements" "$app"
codesign --verify --deep --strict --verbose=2 "$app"

echo "== notarise (waits for Apple)"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
ditto -c -k --keepParent "$app" "$work/upload.zip"
result="$(xcrun notarytool submit "$work/upload.zip" --keychain-profile "$WBX_NOTARY_PROFILE" --keychain "$WBX_SIGN_KEYCHAIN" --wait 2>&1)" || { echo "$result"; fail "notarytool failed"; }
echo "$result" | tail -4
grep -q "status: Accepted" <<<"$result" || fail "Apple did not accept the app (run xcrun notarytool log <id> for why)"

echo "== staple and check"
# Each tool's output is kept whole and printed in full when it fails.
out="$(xcrun stapler staple "$app" 2>&1)" || { echo "$out" >&2; fail "stapler staple failed"; }
echo "$out" | tail -1
out="$(xcrun stapler validate "$app" 2>&1)" || { echo "$out" >&2; fail "stapler validate failed"; }
echo "$out" | tail -1
out="$(spctl --assess --type execute -vv "$app" 2>&1)" || { echo "$out" >&2; fail "Gatekeeper rejected the app (spctl --assess)"; }
echo "$out"
grep -q "source=Notarized Developer ID" <<<"$out" || fail "Gatekeeper does not see a notarised Developer ID app"
echo "sign-macos: OK $app"
