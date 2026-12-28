#!/bin/sh
# Installs and removes the installer's twin under a name of its own, and checks that the real Carbon is as before.
cd "$(dirname "$0")/.." || exit 1
T="Carbon Setup Test"; D="$LOCALAPPDATA/$T"; L="$APPDATA/Microsoft/Windows/Start Menu/Programs/$T.lnk"
U='HKCU\Software\Microsoft\Windows\CurrentVersion\Uninstall'; RUN='HKCU\Software\Microsoft\Windows\CurrentVersion\Run'
ok=0; is() { if [ "$2" = 0 ]; then echo "PASS $1"; else echo "FAIL $1"; ok=1; fi; }
real() { md5sum "$LOCALAPPDATA/Carbon/"*.exe; reg query "$U\\Carbon"; reg query "$RUN"; ls -la "$APPDATA/com.carbon.clipboard/settings.json"; }
V=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
export MSYS_NO_PATHCONV=1
real > target/real-before.txt 2>&1
NAME="$T" EXE=carbon-setuptest.exe sh scripts/release.sh setup | tail -1
S="dist/${T}_${V}_x64-setup.exe"
"$S" /S; is "installs silently" $?
[ -f "$D/carbon-setuptest.exe" ] && [ -f "$L" ]; is "the app and its shortcut are there" $?
cmp -s "$D/carbon-setuptest.exe" target/release/carbon.exe; is "it is the build" $?
reg query "$U\\$T" /v DisplayVersion | grep -q "$V"; is "Windows lists it" $?
rm -rf target/setup-data; mkdir -p target/setup-data; echo '{"agents_read":false}' > target/setup-data/settings.json
printf '%s\n' '{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"x","version":"1"}}}' '{"jsonrpc":"2.0","id":2,"method":"tools/list"}' > target/setup-ask.txt
CARBON_DATA="$(cygpath -w "$PWD/target/setup-data")" timeout 8 "$D/carbon-setuptest.exe" --mcp < target/setup-ask.txt > target/setup-says.txt; grep -q '"tools"' target/setup-says.txt; is "the installed app answers an agent" $?
# Updating while it runs, which is what the app does itself: the running copy holds its file.
(sleep 30 | CARBON_DATA="$(cygpath -w "$PWD/target/setup-data")" "$D/carbon-setuptest.exe" --mcp > /dev/null) & sleep 2
"$S" /P; is "updates over a running copy" $?
tasklist /FI "IMAGENAME eq carbon-setuptest.exe" | grep -q setuptest; [ $? != 0 ]; is "which was closed" $?
"$D/uninstall.exe" /S; n=0; while [ -e "$D" ] && [ $n -lt 20 ]; do sleep 0.5; n=$((n + 1)); done
[ ! -e "$D" ] && [ ! -e "$L" ]; is "removing it leaves nothing" $?
reg query "$U\\$T" > /dev/null 2>&1; [ $? != 0 ]; is "Windows doesn't list it any more" $?
real > target/real-after.txt 2>&1; cmp target/real-before.txt target/real-after.txt; is "the installed Carbon is untouched" $?
rm -f "$S"; exit $ok
