#!/bin/sh
# Builds every test once, then runs the app's and the engine's at the same time.
cd "$(dirname "$0")/.." || exit 1
sh scripts/build.sh test --workspace --no-run || exit 1
bad=0; rm -f target/test-*.log
for e in $(grep -o "target[^ )]*\.exe" build.log | tr '\\' '/' | sort -u); do ( "$e" > "target/test-$(basename "$e" .exe).log" 2>&1 ) & done; wait
for l in target/test-*.log; do grep "test result" "$l" || { echo "$l: NO RESULT"; bad=1; }; grep -q "test result: ok" "$l" || bad=1; grep -E "FAILED$|panicked at" -A3 "$l" | cut -c1-260; done
exit $bad
