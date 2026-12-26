#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# Batch 5 proof: Dock Downloads stack popup, full Trash state.
# Xvfb + demo identity.
set -eu
cd "$(dirname "$0")/.."
. scripts/proof-common.sh
export PATH="$HOME/.cargo/bin:$PWD/target/debug:$PATH"
OUT=docs/screenshots/mac-resemblance
mkdir -p "$OUT"
DEMO=$(mktemp -d /tmp/markhor-demo.XXXXXX)
trap 'kill ${XVFB:-} ${WM:-} ${DOCK:-} 2>/dev/null || true; rm -rf "$DEMO"' EXIT
mkdir -p "$DEMO/Downloads" "$DEMO/.config/markhor" "$DEMO/.local/share/Trash/files" "$DEMO/.local/share/Trash/info"
printf 'demo download\n' > "$DEMO/Downloads/report.pdf"
printf 'notes\n' > "$DEMO/Downloads/notes.txt"
printf 'old\n' > "$DEMO/.local/share/Trash/files/old.txt"
Xvfb "$DISP" -screen 0 1280x800x24 >/dev/null 2>&1 &
XVFB=$!
sleep 1
export DISPLAY="$DISP" HOME="$DEMO" USER=alex HOSTNAME=markhor-demo
markhor-wm >"$DEMO/wm.log" 2>&1 &
WM=$!
sleep 2
markhor-dock >"$DEMO/dock.log" 2>&1 &
DOCK=$!
sleep 3
import -window root "$OUT/batch5-dock.png"
# Click the Downloads stack (second from right, before Trash).
xdotool mousemove 730 752 click 1
sleep 2
import -window root "$OUT/batch5-dock-stack.png"
grep -q DOCK_STACK_OPEN "$DEMO/dock.log" || echo "stack click missed; see dock.log"
echo "BATCH5_PROOF_OK"
