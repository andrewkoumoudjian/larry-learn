#!/usr/bin/env bash
# Developer ID signing and notarisation for the macOS release artifacts. The release workflow runs
# this only when the APPLE_* secrets exist (docs/larry/RELEASING.md); unsigned builds are the
# default, and nothing here runs without them.
#
#   scripts/release/sign-macos.sh sign "<Larry Learn.app>"
#   scripts/release/sign-macos.sh notarize <file.dmg> [file.dmg ...]
#
# `sign` runs before scripts/release/package-macos.sh (the dmg must carry the signed bundle) and
# `notarize` after it.
#
# Environment, by mode:
#   sign      APPLE_DEVELOPER_ID_P12, APPLE_DEVELOPER_ID_PASSWORD,
#             APPLE_DEVELOPER_ID_IDENTITY (optional)
#   notarize  APPLE_ID, APPLE_TEAM_ID, APPLE_APP_PASSWORD
set -euo pipefail

usage="usage: sign-macos.sh sign <app-bundle> | notarize <file.dmg> [file.dmg ...]"
die() {
  echo "::error::sign-macos: $*" >&2
  exit 1
}

mode=${1:-}
case $mode in
  sign | notarize) shift ;;
  *) die "$usage" ;;
esac

repo_root=$(cd "$(dirname "$0")/../.." && pwd)

if [ "$mode" = notarize ]; then
  [ $# -ge 1 ] || die "notarize takes the .dmg files: $usage"
  : "${APPLE_ID:?set APPLE_ID}"
  : "${APPLE_TEAM_ID:?set APPLE_TEAM_ID}"
  : "${APPLE_APP_PASSWORD:?set APPLE_APP_PASSWORD}"
  for dmg in "$@"; do
    [ -f "$dmg" ] || die "no $dmg to notarize"
    echo "sign-macos: notarizing $dmg (this waits for Apple)" >&2
    xcrun notarytool submit "$dmg" --apple-id "$APPLE_ID" --team-id "$APPLE_TEAM_ID" \
      --password "$APPLE_APP_PASSWORD" --wait
    xcrun stapler staple "$dmg"
    xcrun stapler validate "$dmg"
  done
  exit 0
fi

[ $# -eq 1 ] || die "sign takes one app bundle: $usage"
app=$(cd "$1" && pwd)
[ -d "$app" ] || die "no app bundle at $1"
entitlements=$repo_root/.github/release/larry-learn.entitlements
cli_entitlements=$repo_root/.github/release/larry-learn-cli.entitlements
[ -f "$entitlements" ] || die "no entitlements at $entitlements"
: "${APPLE_DEVELOPER_ID_P12:?set APPLE_DEVELOPER_ID_P12}"
: "${APPLE_DEVELOPER_ID_PASSWORD:?set APPLE_DEVELOPER_ID_PASSWORD}"

work=$(mktemp -d "${RUNNER_TEMP:-${TMPDIR:-/tmp}}/sign-macos.XXXXXXXX")
keychain=$work/signing.keychain-db
keychain_password=$(uuidgen)
cleanup() {
  security delete-keychain "$keychain" >/dev/null 2>&1 || true
  rm -rf "$work"
}
trap cleanup EXIT

printf '%s' "$APPLE_DEVELOPER_ID_P12" | openssl base64 -d -A -out "$work/certificate.p12"
security create-keychain -p "$keychain_password" "$keychain"
security set-keychain-settings -lut 21600 "$keychain"
security unlock-keychain -p "$keychain_password" "$keychain"
security import "$work/certificate.p12" -k "$keychain" -P "$APPLE_DEVELOPER_ID_PASSWORD" \
  -T /usr/bin/codesign -T /usr/bin/security
security set-key-partition-list -S apple-tool:,apple:,codesign: -s -k "$keychain_password" "$keychain" >/dev/null
# The user's own keychains stay searchable; this one is added in front of them.
previous=$(security list-keychains -d user | tr -d '"')
# shellcheck disable=SC2086 # the keychains are a list, one per line of output above.
security list-keychains -d user -s "$keychain" $previous

identity=${APPLE_DEVELOPER_ID_IDENTITY:-}
if [ -z "$identity" ]; then
  identity=$(security find-identity -v -p codesigning "$keychain" |
    sed -n 's/^ *[0-9]*) [0-9A-F]* "\(Developer ID Application: .*\)"$/\1/p' | head -n 1)
fi
[ -n "$identity" ] || die "the imported certificate provides no Developer ID Application identity"
echo "sign-macos: $identity" >&2

# The bundled OpenCode CLI is a signed binary of its own: sign it, and the code libraries, before
# the bundle that contains them, with the hardened runtime the notary expects.
cli="$app/Contents/Resources/opencode-cli"
if [ -f "$cli" ]; then
  codesign --force --options runtime --timestamp --entitlements "$cli_entitlements" --sign "$identity" "$cli"
fi
for library in "$app"/Contents/Frameworks/*.dylib; do
  [ -f "$library" ] || continue
  codesign --force --options runtime --timestamp --sign "$identity" "$library"
done
codesign --force --options runtime --timestamp --entitlements "$entitlements" --sign "$identity" "$app"
codesign --verify --strict --verbose=2 "$app"
echo "sign-macos: authorities $(codesign -dv --verbose=2 "$app" 2>&1 | sed -n 's/^Authority=//p' | paste -sd, -)" >&2
