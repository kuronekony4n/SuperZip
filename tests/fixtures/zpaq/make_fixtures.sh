#!/usr/bin/env bash
# Rebuild the ZPAQ test fixtures with the reference zpaq 7.15 tool.
#
# Usage (Git Bash on Windows, from the repository root):
#   ZPAQ=/e/Coding/REA/_ref/zpaq/zpaq64.exe tests/fixtures/zpaq/make_fixtures.sh
#
# Keep the zpaq download and executable outside the repository.
set -euo pipefail
: "${ZPAQ:?set ZPAQ to the zpaq 7.15 executable}"

here="$(cd "$(dirname "$0")" && pwd)"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT

# Give every file and folder under $1 the date $2 (zpaq stores it in UTC).
stamp() { find "$1" -exec touch -d "$2" {} +; }

cd "$work"
cp -r "$here/src/data" data
stamp data "2021-03-04 05:06:07 UTC"

# One archive per compression level.
for m in 0 1 2 3 4 5; do
  "$ZPAQ" a "m$m.zpaq" data "-m$m" >/dev/null
  cp "m$m.zpaq" "$here/m$m.zpaq"
done

# Encrypted with a password (AES-256 + scrypt): must be rejected cleanly.
"$ZPAQ" a encrypted.zpaq data -m1 -key secret >/dev/null
cp encrypted.zpaq "$here/encrypted.zpaq"

# Streaming format (one segment per file), stored and modeled. Optional:
# the tests skip these when they are missing.
if "$ZPAQ" a streaming.zpaq data -method s1.0 >/dev/null; then
  cp streaming.zpaq "$here/streaming.zpaq"
else
  echo "streaming.zpaq skipped"
fi
if "$ZPAQ" a streaming_cm.zpaq data -method s1.0c0.0.255 >/dev/null; then
  cp streaming_cm.zpaq "$here/streaming_cm.zpaq"
else
  echo "streaming_cm.zpaq skipped"
fi

# Two versions: b.txt changes, c.txt is deleted, d.txt is a copy of a.txt
# (deduplicated against version 1).
mkdir ver
cp "$here"/src/ver_v1/*.txt ver/
stamp ver "2021-01-01 10:00:00 UTC"
"$ZPAQ" a versions.zpaq ver -m2 >/dev/null
cp "$here/src/ver_v2/b.txt" ver/b.txt
rm ver/c.txt
cp ver/a.txt ver/d.txt
touch -d "2022-02-02 12:00:00 UTC" ver/b.txt ver/d.txt
"$ZPAQ" a versions.zpaq ver -m2 >/dev/null
cp versions.zpaq "$here/versions.zpaq"

ls -l "$here"/*.zpaq
