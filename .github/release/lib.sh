# shellcheck shell=bash
# Shared helpers for the release scripts. Sourced, never executed.
#
# .github/release/ holds what the release workflow's jobs share: this file, the
# checksum writer, the artifact-upload action, and the entitlements a Developer ID
# signature uses. The steps that build and package live in scripts/release/, and
# only the publish job holds a write token (docs/larry/RELEASING.md).

set -euo pipefail

die() {
  echo "::error::$*" >&2
  exit 1
}

sha256() {
  if command -v sha256sum > /dev/null; then sha256sum "$@"; else shasum -a 256 "$@"; fi
}

# Windows runners pass D:\a\_temp style paths; Git Bash tools want /d/a/_temp.
posix() {
  if command -v cygpath > /dev/null; then cygpath -u "$1"; else printf '%s' "$1"; fi
}
