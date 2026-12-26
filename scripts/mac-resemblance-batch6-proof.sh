#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# Batch 6 proof: Settings > Sound UI-sound/startup-chime
# toggles (default off). Xvfb + demo identity.
set -eu
cd "$(dirname "$0")/.."
. scripts/proof-common.sh
export PATH="$HOME/.cargo/bin:$PWD/target/debug:$PATH"
OUT=docs/screenshots/mac-resemblance
mkdir -p "$OUT"
DEMO=$(mktemp -d /tmp/markhor-demo.XXXXXX)
trap 'kill ${XVFB:-} ${WM:-} ${SET:-} 2>/dev/null || true; rm -rf "$DEMO"' EXIT
mkdir -p "$DEMO/.config/markhor"
Xvfb "$DISP" -screen 0 1280x800x24 >/dev/null 2>&1 &
XVFB=$!
sleep 1
export DISPLAY="$DISP" HOME="$DEMO" USER=alex HOSTNAME=markhor-demo
markhor-wm >"$DEMO/wm.log" 2>&1 &
WM=$!
sleep 2
markhor-settings --page sound >"$DEMO/settings.log" 2>&1 &
SET=$!
sleep 4
import -window root "$OUT/batch6-settings-sound.png"
echo "BATCH6_PROOF_OK"
