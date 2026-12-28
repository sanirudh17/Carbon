#!/bin/sh
# Gets the version of Rune that Carbon is built with into third_party/rune.
cd "$(dirname "$0")/.." || exit 1
at=6e57ad774e94b3409cd24ba138678b43e7e9ff5a
[ -d third_party/rune ] && { echo "third_party/rune is already there"; exit 0; }
git init -q third_party/rune && cd third_party/rune && git remote add origin https://github.com/anomalyco/rune && git fetch -q --depth 1 origin $at && git checkout -q FETCH_HEAD && echo "Rune is at $at"
