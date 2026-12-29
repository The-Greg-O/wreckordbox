#!/bin/bash
# Packs a wreckordbox.app into a disk image with a link to Applications and the
# licence files. Run by scripts/release/release.mjs; usable by hand.
#
#   scripts/release/make-dmg.sh <wreckordbox.app> <out.dmg> [--sign] [licence file ...]
#
# --sign signs, notarises and staples the image too, with the same WBX_*
# settings as sign-macos.sh (sign the app with that first), so Gatekeeper
# accepts the download itself. Without it the image is not signed.
set -euo pipefail

fail() { echo "make-dmg: $*" >&2; exit 1; }
usage="usage: make-dmg.sh <wreckordbox.app> <out.dmg> [--sign] [licence file ...]"
app="${1:?$usage}"; dmg="${2:?$usage}"; shift 2
sign=0
if [ "${1:-}" = "--sign" ]; then sign=1; shift; fi

[ -d "$app/Contents/MacOS" ] || fail "no app at $app"
case "$dmg" in *.dmg) ;; *) fail "$dmg does not end in .dmg" ;; esac
[ ! -e "$dmg" ] || fail "$dmg is already there"
if [ "$sign" = 1 ]; then
  for name in WBX_SIGN_IDENTITY WBX_SIGN_KEYCHAIN WBX_NOTARY_PROFILE; do
    [ -n "${!name:-}" ] || fail "refusing to sign: $name not set (no defaults)"
  done
  xcrun stapler validate "$app" >/dev/null 2>&1 || fail "the app is not notarised and stapled: run sign-macos.sh on it first"
fi

work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
mkdir "$work/image"
ditto "$app" "$work/image/wreckordbox.app"
ln -s /Applications "$work/image/Applications"
if [ $# -gt 0 ]; then
  mkdir "$work/image/Licences"
  cp "$@" "$work/image/Licences/"
fi
hdiutil create -quiet -volname wreckordbox -srcfolder "$work/image" -fs HFS+ -format UDZO "$dmg"
hdiutil verify -quiet "$dmg" || fail "the image does not verify"

if [ "$sign" = 1 ]; then
  if [ -n "${WBX_KEYCHAIN_UNLOCK:-}" ]; then bash -c "$WBX_KEYCHAIN_UNLOCK" || fail "WBX_KEYCHAIN_UNLOCK failed"; fi
  codesign --timestamp -s "$WBX_SIGN_IDENTITY" --keychain "$WBX_SIGN_KEYCHAIN" "$dmg"
  result="$(xcrun notarytool submit "$dmg" --keychain-profile "$WBX_NOTARY_PROFILE" --keychain "$WBX_SIGN_KEYCHAIN" --wait 2>&1)" || { echo "$result"; fail "notarytool failed"; }
  echo "$result" | tail -4
  grep -q "status: Accepted" <<<"$result" || fail "Apple did not accept the image (run xcrun notarytool log <id> for why)"
  out="$(xcrun stapler staple "$dmg" 2>&1)" || { echo "$out" >&2; fail "stapler staple failed"; }
  out="$(spctl --assess --type open --context context:primary-signature -vv "$dmg" 2>&1)" || { echo "$out" >&2; fail "Gatekeeper rejected the image"; }
  echo "$out"
  grep -q "source=Notarized Developer ID" <<<"$out" || fail "Gatekeeper does not see a notarised Developer ID image"
fi
echo "make-dmg: OK $dmg"
