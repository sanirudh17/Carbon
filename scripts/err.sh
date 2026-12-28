sh scripts/build.sh "$@" >/dev/null; grep -E "^error" -A14 build.log | head -80; tail -1 build.log
