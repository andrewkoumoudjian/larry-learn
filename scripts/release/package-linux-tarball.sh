#!/usr/bin/env bash
# Packages the Linux release build as a portable tarball, beside the AppImage, .deb and .rpm
# apps/desktop/scripts/package-linux.sh makes of the same binary.
#
#   scripts/release/package-linux-tarball.sh <binary> <output-directory>
#
# The tarball unpacks anywhere and runs without installing; it carries the icon set and a
# .desktop entry for a user who wants it in their menu. No OpenCode CLI is bundled here, and the
# release no longer bundles one in the .deb/.rpm/AppImage either (OPENCODE_RUNE_BUNDLE_CLI=0): a
# Larry Learn build runs its tutor as an ACP agent.
#
# Environment:
#   OPENCODE_RUNE_VERSION        required: the version the binary was built as
#   OPENCODE_RUNE_BUILD_CHANNEL  required: the release channel it was built for
#   BIN_NAME                     the executable's name in the tarball (default: larry-learn)
#   DESKTOP_ID                   the .desktop/id name (default: dev.larrylearn.app)
#   URL_SCHEME                   the URL scheme the desktop file claims (default: larry-learn)
#   ICON_DIR                     the icon set (default: apps/desktop/assets/icon)
#   KEEP_SYMBOLS                 1 keeps the binary's symbol names (default: 0, stripped)
set -euo pipefail

die() {
  echo "::error::package-linux-tarball: $*" >&2
  exit 1
}

bin=$(realpath "${1:?usage: package-linux-tarball.sh binary output-directory}")
out=$(realpath -m "${2:?missing output directory}")
[ -x "$bin" ] || die "no executable at $bin"
version=${OPENCODE_RUNE_VERSION:?}
channel=${OPENCODE_RUNE_BUILD_CHANNEL:?}
name=${BIN_NAME:-larry-learn}
desktop_id=${DESKTOP_ID:-dev.larrylearn.app}
scheme=${URL_SCHEME:-larry-learn}
scheme=${scheme,,}
repo_root=$(realpath "$(dirname "$0")/../..")
icons=${ICON_DIR:-$repo_root/apps/desktop/assets/icon}

reported=$("$bin" --version) || die "$bin --version failed"
case $reported in
  *" $version ($channel)") ;;
  *) die "$bin reports '$reported', expected version '$version' on channel '$channel'" ;;
esac

case $(uname -m) in
  x86_64) arch=x64 ;;
  aarch64) arch=arm64 ;;
  *) die "unsupported machine $(uname -m)" ;;
esac
stem="Larry-Learn-$version-linux-$arch"

[ -f "$icons/art-512.png" ] || die "no 512px icon at $icons/art-512.png"
for size in 16 22 24 32 48 64 128 256; do
  [ -f "$icons/linux/$size.png" ] || die "no ${size}px icon at $icons/linux/$size.png"
done

mkdir -p "$out"
work=$(mktemp -d "$out/.tarball.XXXXXXXX")
trap 'rm -rf "$work"' EXIT
root=$work/$stem
mkdir -p "$root/icons"

install -m755 "$bin" "$root/$name"
if [ "${KEEP_SYMBOLS:-0}" != 1 ] && command -v strip >/dev/null 2>&1; then
  strip --strip-unneeded "$root/$name"
fi
for size in 16 22 24 32 48 64 128 256; do
  install -m644 "$icons/linux/$size.png" "$root/icons/$size.png"
done
install -m644 "$icons/art-512.png" "$root/icons/512.png"
install -m644 "$repo_root/LICENSE" "$root/LICENSE"
install -m644 "$repo_root/LICENSE-AGPL" "$root/LICENSE-AGPL"
install -m644 "$repo_root/NOTICE" "$root/NOTICE"
install -m644 "$repo_root/THIRD_PARTY_NOTICES.md" "$root/THIRD_PARTY_NOTICES.md"

cat >"$root/$desktop_id.desktop" <<EOF
[Desktop Entry]
Type=Application
Name=Larry Learn
Comment=A Socratic tutor for any subject
Exec=$name %u
Icon=$desktop_id
StartupWMClass=$desktop_id
Categories=Education;Development;
Terminal=false
MimeType=x-scheme-handler/$scheme;
EOF

cat >"$root/README.txt" <<EOF
Larry Learn $version ($channel), linux-$arch.

Run ./$name. Nothing is installed: the binary is self-contained, and it keeps its library,
sessions and settings under your user's data folder.

To add it to your desktop's menu, copy the four items beside this file into your user's share
folder, then point Icon= at the icons/ folder:

  ~/.local/bin/$name
  ~/.local/share/applications/$desktop_id.desktop
  ~/.local/share/icons/hicolor/*/apps/$desktop_id.png  (from icons/)

The icons/ folder holds every size the desktop entry can draw (16, 22, 24, 32, 48, 64, 128,
256 and 512 pixels).

A distribution package (.deb, .rpm) or the AppImage installs the menu entry for you; this
tarball deliberately ships no installer.
EOF

tar --sort=name --owner=0 --group=0 --numeric-owner -czf "$out/$stem.tar.gz" -C "$work" "$stem"

# The tarball holds what it should, relative to its own folder, and the binary in it runs.
listing=$work/listing.txt
tar -tzf "$out/$stem.tar.gz" >"$listing"
for entry in \
  "$stem/$name" \
  "$stem/$desktop_id.desktop" \
  "$stem/LICENSE" \
  "$stem/LICENSE-AGPL" \
  "$stem/NOTICE" \
  "$stem/THIRD_PARTY_NOTICES.md" \
  "$stem/README.txt" \
  "$stem/icons/512.png" \
  "$stem/icons/16.png"; do
  grep -Fxq "$entry" "$listing" || die "$stem.tar.gz has no $entry"
done
extract=$work/extract
mkdir -p "$extract"
tar -xzf "$out/$stem.tar.gz" -C "$extract"
[ "$("$extract/$stem/$name" --version)" = "$reported" ] || die "the unpacked $name does not report $reported"

bytes=$(wc -c <"$out/$stem.tar.gz")
echo "package-linux-tarball: $out/$stem.tar.gz (${bytes} bytes)" >&2
{
  echo "| file | size |"
  echo "| --- | --- |"
  echo "| \`$stem.tar.gz\` | $((bytes / 1024 / 1024)) MiB |"
} >>"${GITHUB_STEP_SUMMARY:-/dev/null}"
