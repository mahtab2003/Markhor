#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# Batch 2 proof: Minder column view, Quick Peek (Space), Get Info,
# custom tag in sidebar. Xvfb + demo identity.
set -eu
cd "$(dirname "$0")/.."
. scripts/proof-common.sh
export PATH="$HOME/.cargo/bin:$PWD/target/debug:$PATH"
OUT=docs/screenshots/mac-resemblance
mkdir -p "$OUT"
DEMO=$(mktemp -d /tmp/markhor-demo.XXXXXX)
trap 'kill ${XVFB:-} ${FILES:-} 2>/dev/null || true; rm -rf "$DEMO"' EXIT
mkdir -p "$DEMO/Documents/Projects" "$DEMO/.local/share/markhor" "$DEMO/.config/markhor"
printf 'hello from the demo\nsecond line\n' > "$DEMO/Documents/readme.txt"
printf 'nested\n' > "$DEMO/Documents/Projects/plan.txt"
# Seed a custom tag so the sidebar shows it beside the built-ins.
printf '{"favourites":[],"tags":{"%s/Documents/readme.txt":["Urgent"]}}' "$DEMO" \
  > "$DEMO/.local/share/markhor/files.json"
Xvfb "$DISP" -screen 0 1280x800x24 >/dev/null 2>&1 &
XVFB=$!
sleep 1
export DISPLAY="$DISP" HOME="$DEMO" USER=alex HOSTNAME=markhor-demo
markhor-files "$DEMO/Documents" >"$DEMO/files.log" 2>&1 &
FILES=$!
sleep 3
xdotool key ctrl+3
sleep 1
import -window root "$OUT/batch2-minder-column.png"
xdotool key Down
sleep 1
xdotool key space
sleep 1
import -window root "$OUT/batch2-minder-quickpeek.png"
xdotool key space
sleep 1
xdotool key ctrl+i
sleep 2
import -window root "$OUT/batch2-minder-getinfo.png"
grep -q FILES_READY "$DEMO/files.log"
echo "BATCH2_PROOF_OK"
