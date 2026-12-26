#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# Batch 3 proof: traffic-light glyphs on hover, Stage Manager
# grouping (other app minimised). Xvfb + demo identity.
set -eu
cd "$(dirname "$0")/.."
. scripts/proof-common.sh
export PATH="$HOME/.cargo/bin:$PWD/target/debug:$PATH"
OUT=docs/screenshots/mac-resemblance
mkdir -p "$OUT"
DEMO=$(mktemp -d /tmp/markhor-demo.XXXXXX)
trap 'kill ${XVFB:-} ${WM:-} ${A1:-} ${A2:-} 2>/dev/null || true; rm -rf "$DEMO"' EXIT
mkdir -p "$DEMO/Documents" "$DEMO/.config/markhor"
Xvfb "$DISP" -screen 0 1280x800x24 >/dev/null 2>&1 &
XVFB=$!
sleep 1
export DISPLAY="$DISP" HOME="$DEMO" USER=alex HOSTNAME=markhor-demo
markhor-wm >"$DEMO/wm.log" 2>&1 &
WM=$!
sleep 2
markhor-files "$DEMO/Documents" >"$DEMO/files.log" 2>&1 &
A1=$!
sleep 3
markhor-calculator >"$DEMO/calc.log" 2>&1 &
A2=$!
sleep 3
import -window root "$OUT/batch3-wm-two-apps.png"
# Hover the focused window's traffic cluster (top-left area of
# the calculator frame) to show the glyphs.
xdotool mousemove 258 95
sleep 1
import -window root "$OUT/batch3-wm-traffic-hover.png"
markhorctl wm stage-manager
sleep 2
import -window root "$OUT/batch3-wm-stage-manager.png"
grep -q WM_STAGE_MANAGER "$DEMO/wm.log"
echo "BATCH3_PROOF_OK"
