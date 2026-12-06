#!/usr/bin/env bash
# write-checksums.sh <dir>: writes <dir>/SHA256SUMS for every file under <dir>
# and prints that manifest's digest. Every artifact a build job uploads carries
# this manifest, so a downloaded artifact can be checked on its own; the release
# itself ships one SHA256SUMS over all platforms (scripts/release/publish.sh).
. "$(dirname "$0")/lib.sh"

cd "$(posix "$1")" || exit 1
manifest=$(mktemp)
find . -type f ! -name SHA256SUMS | sed 's|^\./||' | LC_ALL=C sort | while IFS= read -r file; do sha256 "$file"; done > "$manifest"
[ -s "$manifest" ] || die "Nothing to upload in $1"
mv "$manifest" SHA256SUMS
cat SHA256SUMS >&2
sha256 SHA256SUMS | cut -c1-64
