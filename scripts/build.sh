#!/bin/sh
# Build through the memory guard and show only what matters. Usage: scripts/build.sh [cargo args]
cd "$(dirname "$0")/.." || exit 1
start=$(date +%s)
powershell -NoProfile -ExecutionPolicy Bypass -File scripts/guard.ps1 "${@:-build}" > build.log 2>&1; code=$?
grep -E "^error|^GUARD" -A9 build.log | grep -vE '^\s*\|\s*$|^--' | cut -c1-200 | head -90
[ $code = 0 ] && word=BUILT || word="NOT BUILT"
echo "$word, exit $code in $(( $(date +%s) - start ))s, $(grep -cE '^error' build.log) errors, $(grep -cE '^warning' build.log) warnings"; head -1 target/memory.txt
exit $code
