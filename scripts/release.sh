#!/bin/sh
# Builds the real Carbon and its installer into dist/. Nothing is installed or published.
#   sh scripts/release.sh          the app (target/release) and dist/Carbon_<version>_x64-setup.exe
#   sh scripts/release.sh setup    the installer only, from the app as built
cd "$(dirname "$0")/.." || exit 1
v=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
if [ "$1" != setup ]; then sh scripts/build.sh build --release --features release -p carbon || exit 1; fi
nsis=$(ls -d "$LOCALAPPDATA"/tauri/NSIS-3.13 "$LOCALAPPDATA"/tauri/NSIS "/c/Program Files (x86)/NSIS" 2>/dev/null | head -1)
[ -n "$nsis" ] || { echo "NSIS isn't here"; exit 1; }
mkdir -p dist; out=$(cygpath -w "$PWD/dist/${NAME:-Carbon}_${v}_x64-setup.exe")
MSYS_NO_PATHCONV=1 "$nsis/makensis.exe" /V2 "/DVERSION=$v" "/DOUT=$out" "/DBINARY=$(cygpath -w "$PWD/target/release/carbon.exe")" ${NAME:+"/DNAME=$NAME"} ${EXE:+"/DEXE=$EXE"} installer/carbon.nsi || exit 1
ls -la "$(cygpath -u "$out")"
