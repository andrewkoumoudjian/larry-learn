#!/usr/bin/env bash
# The release identity of a run, from the event that started it (.github/workflows/release.yml).
#
# A `v*` tag push publishes that tag's version on the stable channel, as a published
# (non-draft) release. `workflow_dispatch` builds any branch as `0.0.0-dev-<run number>` on the
# dev channel and parks the artifacts in a draft prerelease named `dev-<short sha>`, so the
# pipeline can be exercised before a tag exists.
#
# Prints `key=value` lines, and appends them to $GITHUB_OUTPUT when it is set:
#
#   version    0.1.0 (a tag) or 0.0.0-dev-17 (a dispatch)
#   channel    stable | dev
#   tag        v0.1.0 or dev-<short sha>
#   name       the release's title
#   draft      true for a dispatch, false for a tag
#   prerelease the dispatch input, false for a tag
#   stem       the artifact file stem: Larry-Learn-<version>
#   commit     the full commit the run builds
#   short      its first 7 characters
#   source     tag | dispatch
#
# Usage (with the environment the workflow gives it):
#   EVENT_NAME=push REF_NAME=v0.1.0 SHA=$(git rev-parse HEAD) RUN_NUMBER=17 \
#     bash scripts/release/plan.sh
set -euo pipefail

die() {
  echo "::error::$*" >&2
  exit 1
}

event=${EVENT_NAME:-}
name=${REF_NAME:-}
sha=${SHA:-$(git rev-parse HEAD 2>/dev/null || true)}
run_number=${RUN_NUMBER:-0}
input_prerelease=${INPUT_PRERELEASE:-true}

[[ $sha =~ ^[0-9a-f]{40}$ ]] || die "SHA must be a full commit id ('$sha')."
short=${sha:0:7}

case $event in
  push)
    [[ $name == v* ]] || die "A push builds a release only from a v* tag ('$name')."
    version=${name#v}
    [[ $version =~ ^[0-9]+\.[0-9]+\.[0-9]+([-+][0-9A-Za-z.-]+)?$ ]] ||
      die "Tag '$name' is not v<major>.<minor>.<patch> (optionally with a prerelease suffix)."
    channel=stable
    tag=$name
    release_name="Larry Learn $version"
    draft=false
    prerelease=false
    ;;
  workflow_dispatch)
    [[ $run_number =~ ^[0-9]+$ ]] || die "RUN_NUMBER must be numeric ('$run_number')."
    version="0.0.0-dev-$run_number"
    channel=dev
    tag="dev-$short"
    release_name="dev-$short"
    draft=true
    case $input_prerelease in
      true | false) prerelease=$input_prerelease ;;
      *) die "Input prerelease must be true or false ('$input_prerelease')." ;;
    esac
    ;;
  *)
    die "Unsupported event '$event': releases run on a v* tag push or workflow_dispatch."
    ;;
esac

outputs=(
  "version=$version"
  "channel=$channel"
  "tag=$tag"
  "name=$release_name"
  "draft=$draft"
  "prerelease=$prerelease"
  "stem=Larry-Learn-$version"
  "commit=$sha"
  "short=$short"
  "source=$([[ $event == push ]] && echo tag || echo dispatch)"
)
for line in "${outputs[@]}"; do
  printf '%s\n' "$line"
  if [ -n "${GITHUB_OUTPUT:-}" ]; then
    printf '%s\n' "$line" >>"$GITHUB_OUTPUT"
  fi
done
