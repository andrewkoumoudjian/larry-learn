#!/usr/bin/env bash
# Packages a built "Larry Learn.app" as the macOS release artifacts: a .zip and a .dmg, both
# carrying the bundle's own signature (ad hoc, from apps/desktop/scripts/build-app.sh, unless
# scripts/release/sign-macos.sh signed it first).
#
#   scripts/release/package-macos.sh "<Larry Learn.app>" <output-directory>
#
# Environment:
#   OPENCODE_RUNE_VERSION  required: the version the bundle was built as
#   ARCH                   arm64 | x64; read from the bundle's executable when unset
#   VOLUME_NAME            the mounted dmg's name (default: the bundle's name without .app)
set -euo pipefail

die() {
  echo "::error::package-macos: $*" >&2
  exit 1
}

app=$(cd "${1:?usage: package-macos.sh app-bundle output-directory}" && pwd)
[ -d "$app" ] || die "no app bundle at $1"
case $app in *.app) ;; *) die "$app is not an .app bundle" ;; esac
mkdir -p "${2:?missing output directory}"
out=$(cd "$2" && pwd)
version=${OPENCODE_RUNE_VERSION:?}

exe=""
for candidate in "$app"/Contents/MacOS/*; do
  [ -f "$candidate" ] || continue
  exe=$candidate
  break
done
[ -n "$exe" ] || die "$app has no Contents/MacOS executable"
[ -f "$app/Contents/Info.plist" ] || die "$app has no Contents/Info.plist"

if [ -z "${ARCH:-}" ]; then
  case $(lipo -archs "$exe") in
    arm64) ARCH=arm64 ;;
    x86_64) ARCH=x64 ;;
    *) die "unsupported architectures '$(lipo -archs "$exe")' in $exe" ;;
  esac
fi
bundle_name=$(basename "$app" .app)
volume=${VOLUME_NAME:-$bundle_name}
stem="Larry-Learn-$version-macos-$ARCH"

work=$(mktemp -d "${RUNNER_TEMP:-${TMPDIR:-/tmp}}/package-macos.XXXXXXXX")
trap 'rm -rf "$work"' EXIT

# The .zip: a bundle whose resource forks and extended attributes survive the trip.
/usr/bin/ditto -c -k --sequesterRsrc --keepParent "$app" "$out/$stem.zip"

# The .dmg: the bundle beside a link to /Applications, so a drag installs it.
mkdir -p "$work/dmg"
/usr/bin/ditto "$app" "$work/dmg/$bundle_name.app"
ln -s /Applications "$work/dmg/Applications"
hdiutil create -quiet -fs APFS -format ULFO -volname "$volume" -srcfolder "$work/dmg" "$out/$stem.dmg"

# What went in is in it: both archives list the bundle's executable, and the dmg mounts with the
# bundle and the Applications link at its root.
unzip -l "$out/$stem.zip" | grep -Fq "$bundle_name.app/Contents/MacOS/$(basename "$exe")" ||
  die "$stem.zip does not carry $bundle_name.app/Contents/MacOS/$(basename "$exe")"
mkdir -p "$work/mnt"
hdiutil attach -quiet -nobrowse -readonly -mountpoint "$work/mnt" "$out/$stem.dmg" >&2
trap 'hdiutil detach -quiet "$work/mnt" 2>/dev/null || true; rm -rf "$work"' EXIT
[ -d "$work/mnt/$bundle_name.app" ] || die "$stem.dmg has no $bundle_name.app"
[ -L "$work/mnt/Applications" ] || die "$stem.dmg has no Applications link"
[ -x "$work/mnt/$bundle_name.app/Contents/MacOS/$(basename "$exe")" ] || die "$stem.dmg's executable is not executable"
hdiutil detach -quiet "$work/mnt" >&2

zip_bytes=$(wc -c <"$out/$stem.zip" | tr -d ' ')
dmg_bytes=$(wc -c <"$out/$stem.dmg" | tr -d ' ')
echo "package-macos: $out/$stem.zip ($zip_bytes bytes), $out/$stem.dmg ($dmg_bytes bytes)" >&2
{
  echo
  echo "| file | size |"
  echo "| --- | --- |"
  echo "| \`$stem.zip\` | $((zip_bytes / 1024 / 1024)) MiB |"
  echo "| \`$stem.dmg\` | $((dmg_bytes / 1024 / 1024)) MiB |"
} >>"${GITHUB_STEP_SUMMARY:-/dev/null}"
