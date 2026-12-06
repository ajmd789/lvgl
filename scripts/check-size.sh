#!/usr/bin/env bash
# Enforce R1 of doc/CODE_CONVENTIONS.md: no source file may exceed 400 lines.
# Usage: bash scripts/check-size.sh   (exit 1 if any file is over the limit)
set -euo pipefail

LIMIT=400
cd "$(dirname "$0")/.."

fail=0
for f in src/*.rs src/*.c prototypes/voice_commands/*.cpp prototypes/voice_commands/*.h \
         prototypes/voice_commands/*.ino; do
    [ -e "$f" ] || continue
    n=$(wc -l < "$f" | tr -d ' ')
    if [ "$n" -gt "$LIMIT" ]; then
        echo "FAIL  $f  $n lines (> $LIMIT)"
        fail=1
    fi
done

if [ "$fail" -ne 0 ]; then
    echo
    echo "Split the file by responsibility - see doc/CODE_CONVENTIONS.md section 2."
    exit 1
fi

echo "OK: every file is <= $LIMIT lines"
