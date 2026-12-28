#!/bin/sh
# Runs hidden-desktop tests, several at once: sh scripts/quiet.sh [number[:PART] ...]. Without any, all of them.
cd "$(dirname "$0")/.." || exit 1
export CARBON_EXE="${CARBON_EXE:-$PWD/target/quiet2-carbon.exe}"
keys() { case $1 in 1) a=F5 b=F6;; 2) a=F7 b=F8;; 3) a=F9 b=F10;; 4) a=F11 b=F3;; *) a=F1 b=F2;; esac; echo "\"quick_hotkey\":\"Ctrl+Alt+Shift+$a\",\"enlarged_hotkey\":\"Ctrl+Alt+Shift+$b\""; }
one() { # lane test
  n=${2%%:*}; part=${2#*:}; [ "$part" = "$2" ] && part=; more=; [ "$n" = 10 ] && more=',"window_material":"solid"'
  if [ "$n" = 21 ]; then export AT='[246.4,562]' PAGES='[["privacy",297]]'; else unset AT PAGES; fi
  rm -rf "target/quiet-data4$1"; o="target/r$n$part.txt"; s=$(date +%s)
  QUIET=4$1 PART=$part CARBON_SET="{$(keys $1)$more}" timeout "${SEC:-240}" python scripts/quiet$n.py > "$o" 2>&1; e=$?
  echo "quiet$n $part exit $e pass $(grep -ac PASS "$o") in $(($(date +%s) - s)) s $(grep -a 'FAIL\|Error' "$o" | cut -c1-260)"; }
lane() { l=$1; shift; for t in "$@"; do one $l "$t"; done; }
MENU="26:aaone 26:aajson 26:aab64 26:bblink 26:bbmail 26:bbpage 26:ccrich 26:cccode 26:cccolor 26:ddlog 26:ddlist 26:ddkey 26:eepic 26:eefile 26:snip"
[ "$1" = menu ] && set -- $MENU
if [ $# -gt 0 ]; then
  N=${LANES:-5}; l=1; while [ $l -le $N ]; do mine=; i=0; for t in "$@"; do [ $((i % N + 1)) = $l ] && mine="$mine $t"; i=$((i + 1)); done; lane $l $mine & l=$((l + 1)); done; wait
else
  lane 1 11 1 3 4 6 25 27 28 29 31 & lane 2 24 13 14 15 17 18 30 32 33 35 37 & lane 3 8 10 12 16 19 20 21 22 23 & wait
  sh scripts/quiet.sh menu
  # This one measures speed and wants to be alone.
  one 3 9
fi
