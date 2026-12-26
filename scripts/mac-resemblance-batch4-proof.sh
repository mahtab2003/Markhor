#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# Batch 4 proof: Control Hub tiles incl. Focus + Stage Manager,
# Focus mode list. Xvfb + demo identity.
set -eu
cd "$(dirname "$0")/.."
. scripts/proof-common.sh
export PATH="$HOME/.cargo/bin:$PWD/target/debug:$PATH"
OUT=docs/screenshots/mac-resemblance
mkdir -p "$OUT"
DEMO=$(mktemp -d /tmp/markhor-demo.XXXXXX)
trap 'kill ${XVFB:-} ${WM:-} ${CC:-} 2>/dev/null || true; rm -rf "$DEMO"' EXIT
mkdir -p "$DEMO/.config/markhor"
printf 'focus_mode = "work"\ndnd = false\n' > "$DEMO/.config/markhor/notify.toml"
Xvfb "$DISP" -screen 0 1280x800x24 >/dev/null 2>&1 &
XVFB=$!
sleep 1
export DISPLAY="$DISP" HOME="$DEMO" USER=alex HOSTNAME=markhor-demo
markhor-wm >"$DEMO/wm.log" 2>&1 &
WM=$!
sleep 2
markhor-control gui >"$DEMO/cc.log" 2>&1 &
CC=$!
sleep 3
import -window root "$OUT/batch4-control-tiles.png"
# Click the Focus tile body (right column, third row area);
# coordinates tuned to the default panel geometry.
xdotool mousemove 1165 245 click 1
sleep 2
import -window root "$OUT/batch4-control-focus.png"
echo "BATCH4_PROOF_OK"
