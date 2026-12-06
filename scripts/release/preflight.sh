#!/usr/bin/env bash
# Reports, before the builds start, whether the files each platform's packaging step reads are
# present (a rebrand in apps/** can move one), and writes the run's plan and artifact names to
# the job summary. Warnings only: a leg that is missing something fails there, with the command
# that missed it, and the other legs still publish.
#
# Usage: PLAN_JSON_FREE environment, see below.
#   OPENCODE_RUNE_VERSION=0.1.0 OPENCODE_RUNE_BUILD_CHANNEL=stable \
#     RELEASE_TAG=v0.1.0 RELEASE_NAME="Larry Learn 0.1.0" STEM=Larry-Learn-0.1.0 \
#     bash scripts/release/preflight.sh
set -euo pipefail

root=$(git rev-parse --show-toplevel)
cd "$root"

version=${OPENCODE_RUNE_VERSION:?}
channel=${OPENCODE_RUNE_BUILD_CHANNEL:?}
tag=${RELEASE_TAG:-}
name=${RELEASE_NAME:-}
stem=${STEM:-Larry-Learn-$version}

summary=${GITHUB_STEP_SUMMARY:-/dev/null}
warn() {
  echo "::warning::$*" >&2
  echo "- warning: $*" >>"$summary"
}

# One list per platform: what that leg's packaging scripts read.
linux_files=(
  apps/desktop/scripts/package-linux.sh
  apps/desktop/assets/icon/art-512.png
  apps/desktop/assets/icon/linux/16.png
  apps/desktop/assets/icon/linux/22.png
  apps/desktop/assets/icon/linux/24.png
  apps/desktop/assets/icon/linux/32.png
  apps/desktop/assets/icon/linux/48.png
  apps/desktop/assets/icon/linux/64.png
  apps/desktop/assets/icon/linux/128.png
  apps/desktop/assets/icon/linux/256.png
)
macos_files=(
  apps/desktop/scripts/build-app.sh
  apps/desktop/scripts/smoke-app.sh
  apps/desktop/assets/icon.icns
  apps/desktop/assets/fonts
  apps/desktop/assets/sounds
)
shared_files=(
  Cargo.toml
  Cargo.lock
  rust-toolchain.toml
  scripts/fetch-cli.mjs
  scripts/guardrails/run-js.sh
  LICENSE
  LICENSE-AGPL
  NOTICE
  THIRD_PARTY_NOTICES.md
)

missing_shared=() missing_linux=() missing_macos=()
for file in "${shared_files[@]}"; do [ -e "$file" ] || missing_shared+=("$file"); done
for file in "${linux_files[@]}"; do [ -e "$file" ] || missing_linux+=("$file"); done
for file in "${macos_files[@]}"; do [ -e "$file" ] || missing_macos+=("$file"); done
missing=$(( ${#missing_shared[@]} + ${#missing_linux[@]} + ${#missing_macos[@]} ))

for file in "${missing_shared[@]}"; do warn "every platform needs $file, and it is missing."; done
for file in "${missing_linux[@]}"; do warn "the Linux leg needs $file, and it is missing."; done
for file in "${missing_macos[@]}"; do warn "the macOS leg needs $file, and it is missing."; done

{
  echo "## Release plan"
  echo
  echo "- version: \`$version\` on the \`$channel\` channel"
  if [ -n "$tag" ]; then echo "- release: \`$tag\` ($name)"; fi
  echo "- commit: \`$(git rev-parse --short=9 HEAD 2>/dev/null || echo unknown)\`"
  echo
  echo "| platform | artifacts |"
  echo "| --- | --- |"
  echo "| linux x64 | \`$stem-linux-x64.tar.gz\`, \`$stem-linux-x64.AppImage\`, \`$stem-linux-x64.deb\`, \`$stem-linux-x64.rpm\` |"
  echo "| macos arm64 | \`$stem-macos-arm64.zip\`, \`$stem-macos-arm64.dmg\` |"
  echo "| macos x64 | \`$stem-macos-x64.zip\`, \`$stem-macos-x64.dmg\` |"
  echo "| windows x64 | \`$stem-windows-x64.zip\`, \`$stem-windows-x64-setup.exe\` |"
  echo
  if [ "$missing" -eq 0 ]; then
    echo "Every file the packaging steps read is present."
  else
    echo "Missing files are listed above as warnings; the legs that need them fail there."
  fi
} >>"$summary"

