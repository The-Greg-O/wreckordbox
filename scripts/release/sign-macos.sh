#!/bin/bash
# Signs, notarises and staples a built wreckordbox.app in place, then checks it
# with Gatekeeper. Run by scripts/release/release.mjs; usable by hand.
#
#   scripts/release/sign-macos.sh <path/to/wreckordbox.app> <entitlements.plist>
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

app="${1:?usage: sign-macos.sh <wreckordbox.app> <entitlements.plist>}"
entitlements="${2:?usage: sign-macos.sh <wreckordbox.app> <entitlements.plist>}"
fail() { echo "sign-macos: $*" >&2; exit 1; }

missing=()
for name in WBX_SIGN_IDENTITY WBX_SIGN_KEYCHAIN WBX_NOTARY_PROFILE; do
  [ -n "${!name:-}" ] || missing+=("$name")
done
[ ${#missing[@]} -eq 0 ] || fail "refusing to sign: ${missing[*]} not set (no defaults)"
[ -d "$app/Contents/MacOS" ] || fail "no app at $app"
[ -f "$entitlements" ] || fail "no entitlements at $entitlements"
[ -f "$WBX_SIGN_KEYCHAIN" ] || fail "no keychain at $WBX_SIGN_KEYCHAIN"
main="wreckordbox-desktop"
[ -x "$app/Contents/MacOS/$main" ] || fail "no $main in the app"

if [ -n "${WBX_KEYCHAIN_UNLOCK:-}" ]; then
  echo "sign-macos: unlocking the keychain (WBX_KEYCHAIN_UNLOCK)"
  bash -c "$WBX_KEYCHAIN_UNLOCK" || fail "WBX_KEYCHAIN_UNLOCK failed"
fi
security find-identity -v -p codesigning "$WBX_SIGN_KEYCHAIN" | grep -qF "\"$WBX_SIGN_IDENTITY\"" \
  || fail "no valid codesigning identity named by WBX_SIGN_IDENTITY in the keychain"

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
xcrun stapler staple "$app" | tail -1
xcrun stapler validate "$app" | tail -1
spctl --assess --type execute -vv "$app" 2>&1 | tee "$work/spctl.txt" | tail -2
grep -q "source=Notarized Developer ID" "$work/spctl.txt" || fail "Gatekeeper does not see a notarised Developer ID app"
echo "sign-macos: OK $app"
