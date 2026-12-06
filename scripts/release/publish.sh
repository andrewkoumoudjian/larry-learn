#!/usr/bin/env bash
# Publishes the artifacts a release run gathered as its GitHub Release.
#
#   scripts/release/publish.sh <artifacts-dir> <tag> <title> <draft> <prerelease> <commit> \
#     [expected-file-suffix ...]
#
# Every file under <artifacts-dir> (downloaded per-platform artifacts) is gathered into one folder
# with a single SHA256SUMS, and uploaded to the release of <tag>, creating it when it does not
# exist and replacing its files and notes when it does: a failed publish can be run again.
#
# The expected suffixes are the platform artifacts a complete release has
# (`-linux-x64.tar.gz`, `-macos-arm64.dmg`, ...). A tag release that is missing one is kept a
# draft, and the job fails: nothing partial is ever shown as published. A draft only warns,
# because a draft is what the pipeline is tested with. The suffixes in $OPTIONAL_ARTIFACTS
# (Intel macOS, the rpm, the Windows setup) only warn in either case.
#
# Needs `gh` on PATH and GH_TOKEN, with write access to contents (the workflow's GITHUB_TOKEN).
set -euo pipefail

die() {
  echo "::error::publish: $*" >&2
  exit 1
}

artifacts=${1:?usage: publish.sh artifacts-dir tag title draft prerelease commit [expected ...]}
[ -d "$artifacts" ] || die "no artifacts at $artifacts"
tag=${2:?missing tag}
title=${3:?missing title}
draft=${4:?missing draft (true|false)}
prerelease=${5:?missing prerelease (true|false)}
commit=${6:?missing commit}
shift 6
expected=("$@")

repo=${GITHUB_REPOSITORY:?}
server=${GITHUB_SERVER_URL:-https://github.com}
run=${GITHUB_RUN_ID:-0}
artifacts=$(cd "$artifacts" && pwd)
# Everything this run writes (the gathered folder, the notes, the body) lives outside the
# downloaded artifacts, so a second run beside them can never publish its own bookkeeping.
work=$(mktemp -d "${RUNNER_TEMP:-${TMPDIR:-/tmp}}/publish.XXXXXXXX")
trap 'rm -rf "$work"' EXIT
dist=$work/dist
mkdir -p "$dist"

# One folder, one name each: a collision would silently drop a platform's file.
while IFS= read -r file; do
  name=$(basename "$file")
  if [ "$name" = SHA256SUMS ]; then continue; fi
  if [ -e "$dist/$name" ]; then die "two artifacts are both named $name"; fi
  cp "$file" "$dist/$name"
done < <(find "$artifacts" -type f | LC_ALL=C sort)
[ -n "$(ls -A "$dist")" ] || die "nothing was gathered from $artifacts"

if command -v sha256sum >/dev/null 2>&1; then
  hasher=sha256sum
else
  hasher='shasum -a 256'
fi
manifest=$work/SHA256SUMS
: >"$manifest"
while IFS= read -r name; do
  # shellcheck disable=SC2086 # hasher is a command with its own flag.
  (cd "$dist" && $hasher "$name") >>"$manifest"
done < <(cd "$dist" && find . -mindepth 1 -maxdepth 1 -type f | sed 's|^\./||' | LC_ALL=C sort)
mv "$manifest" "$dist/SHA256SUMS"

notes=$work/generated-notes.md
: >"$notes"
# GitHub's own release notes (the commits since the previous release); a tag that has no history
# to compare with still publishes, with the fixed sections below and nothing else.
if gh api -X POST "repos/$repo/releases/generate-notes" -f tag_name="$tag" -f target_commitish="$commit" \
  --jq .body >"$notes" 2>/dev/null; then :; else
  echo "publish: GitHub generated no notes for $tag (that is not an error)" >&2
  : >"$notes"
fi

body=$work/release-body.md
{
  if [ -s "$notes" ]; then
    printf '%s\n\n' "$(cat "$notes")"
    echo '---'
    echo
  fi
  cat <<'LINUX'
### Install

**Linux (x86_64)**

- `Larry-Learn-*-linux-x64.tar.gz`: unpack it anywhere and run `./larry-learn`.
- `Larry-Learn-*-linux-x64.AppImage`: `chmod +x` it, then run it.
- `Larry-Learn-*-linux-x64.deb` / `.rpm`: install it with your package manager. These, and the
  AppImage, also install the menu entry and the bundled OpenCode CLI; the tarball ships neither.

**macOS (Apple silicon and Intel)**

- `Larry-Learn-*-macos-arm64.dmg` (Apple silicon) or `Larry-Learn-*-macos-x64.dmg` (Intel): open
  it, drag Larry Learn into Applications, and launch it from there.
- These builds are **unsigned and not notarised**, so macOS blocks the first launch: right-click
  the app and choose Open, or run
  `xattr -dr com.apple.quarantine "/Applications/Larry Learn.app"`.

**Windows (x86_64)**

- `Larry-Learn-*-windows-x64-setup.exe` installs it for your user, with no administrator
  prompt; `Larry-Learn-*-windows-x64.zip` is the same folder for a manual install.
- These builds are **unsigned**, so SmartScreen says "Windows protected your PC": More info,
  then Run anyway.

Every file's SHA-256 is in `SHA256SUMS`. The builds are made from source by GitHub Actions; see
`docs/larry/RELEASING.md` in the repository for what each artifact contains and how it is built.
LINUX
  echo
  # shellcheck disable=SC2016 # a markdown format: its backticks are not shell expansions.
  printf 'Built from `%s` by [workflow run %s](%s/%s/actions/runs/%s).\n' \
    "$commit" "$run" "$server" "$repo" "$run"
} >"$body"

arguments=()
if gh release view "$tag" -R "$repo" >/dev/null 2>&1; then
  echo "publish: updating the release $tag" >&2
  arguments=(release edit "$tag" -R "$repo" --title "$title" --notes-file "$body")
  if [ "$draft" = true ]; then arguments+=(--draft); else arguments+=(--draft=false); fi
  if [ "$prerelease" = true ]; then arguments+=(--prerelease); else arguments+=(--prerelease=false); fi
  gh "${arguments[@]}"
else
  echo "publish: creating the release $tag" >&2
  arguments=(release create "$tag" -R "$repo" --title "$title" --notes-file "$body")
  if gh api "repos/$repo/git/ref/tags/$tag" >/dev/null 2>&1; then
    arguments+=(--verify-tag)
  else
    arguments+=(--target "$commit")
  fi
  [ "$draft" = true ] && arguments+=(--draft)
  [ "$prerelease" = true ] && arguments+=(--prerelease)
  gh "${arguments[@]}"
fi

gh release upload "$tag" -R "$repo" --clobber "$dist"/*
url=$(gh release view "$tag" -R "$repo" --json url --jq .url)

missing=()
for suffix in "${expected[@]}"; do
  found=0
  for file in "$dist"/*; do
    case $file in *"$suffix") found=1 ;; esac
  done
  [ "$found" = 1 ] || missing+=("$suffix")
done

{
  echo "## Release $tag"
  echo
  echo "- $url"
  echo "- $(find "$dist" -mindepth 1 -maxdepth 1 -type f | wc -l | tr -d ' ') files, $(du -sh "$dist" | cut -f1)"
  for file in "$dist"/*; do echo "  - \`$(basename "$file")\`"; done
  if [ ${#missing[@]} -gt 0 ]; then
    echo
    echo "- missing platform artifacts: ${missing[*]}"
  fi
} >>"${GITHUB_STEP_SUMMARY:-/dev/null}"

# A platform this run does not require (macOS on Intel, for one) is a warning and not a failure.
optional=()
if [ -n "${OPTIONAL_ARTIFACTS:-}" ]; then
  read -r -a optional <<<"$OPTIONAL_ARTIFACTS"
fi
for suffix in "${optional[@]}"; do
  found=0
  for file in "$dist"/*; do
    case $file in *"$suffix") found=1 ;; esac
  done
  [ "$found" = 1 ] || echo "::warning::no artifact $suffix (optional for this run)" >&2
done

if [ ${#missing[@]} -gt 0 ]; then
  if [ "$draft" = true ]; then
    echo "::warning::this draft release is missing: ${missing[*]}" >&2
  else
    # Nothing partial is ever shown as a published release: it stays a draft until a run has
    # every platform, and this run is red so the missing leg is looked at.
    gh release edit "$tag" -R "$repo" --draft >&2
    die "the release $tag is missing: ${missing[*]} (it stays a draft; re-run once the platform builds)"
  fi
fi
