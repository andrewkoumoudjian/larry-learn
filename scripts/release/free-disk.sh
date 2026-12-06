#!/usr/bin/env bash
# Reclaims disk on a GitHub-hosted runner before a release build of the app.
#
# A `release`/`release-quick` build of this workspace writes more into `target/` than an
# `ubuntu-24.04` (14 GB) or `macos-15` (14 GB) runner has free, beside the SDKs its image
# preinstalls. The removals here are toolchains and SDK copies no step of the build uses.
set -euo pipefail

before=$(df -h / | awk 'NR == 2 { print $4 }')
echo "free before: $before" >&2

case "$(uname -s)" in
  Linux)
    # Hosted tool cache, Android, .NET, GHC and CodeQL: none is on the build's path.
    # Not /usr/lib/llvm-*: the apt-installed clang lives there.
    sudo rm -rf /usr/share/dotnet /usr/local/lib/android /opt/ghc /opt/hostedtoolcache/CodeQL \
      /usr/local/share/boost /usr/local/lib/node_modules /opt/az 2>/dev/null || true
    sudo apt-get clean 2>/dev/null || true
    ;;
  Darwin)
    # Simulator runtimes and old Xcodes dominate a macOS image; the build needs one Xcode's
    # clang and the SDK. A `macos-15` image carries its Xcodes as `/Applications/Xcode*.app`
    # (Xcode_16.4.app, Xcode_26.app, Xcode.app and so on), so every one of them but the active
    # `xcode-select -p` is removed by name, not by the Xcode_1x pattern alone.
    rm -rf ~/Library/Developer/CoreSimulator/Caches ~/Library/Developer/Xcode/DerivedData 2>/dev/null || true
    active=$(xcode-select -p 2>/dev/null || true)
    active_app=""
    case $active in
      */Contents/Developer) active_app=${active%/Contents/Developer} ;;
    esac
    for xcode in /Applications/Xcode*.app; do
      [ -d "$xcode" ] || continue
      if [ -z "$active_app" ]; then
        echo "free-disk: xcode-select -p names no Xcode ($active); keeping $xcode" >&2
        continue
      fi
      if [ "$(cd "$xcode" && pwd -P)" = "$(cd "$active_app" && pwd -P)" ]; then
        echo "free-disk: keeping $xcode (xcode-select -p)" >&2
        continue
      fi
      echo "free-disk: removing $xcode" >&2
      sudo rm -rf "$xcode" 2>/dev/null || true
    done
    sudo rm -rf /Library/Developer/CoreSimulator/Profiles/Runtimes 2>/dev/null || true
    ;;
esac

after=$(df -h / | awk 'NR == 2 { print $4 }')
echo "free after: $after" >&2
