#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# Batch 1 proof: Moonlight content search / calculator / units /
# dictionary / actions, under Xvfb with the demo identity.
# Screenshots land in docs/screenshots/mac-resemblance/.
set -eu
cd "$(dirname "$0")/.."
. scripts/proof-common.sh
export PATH="$HOME/.cargo/bin:$PWD/target/debug:$PATH"
OUT=docs/screenshots/mac-resemblance
mkdir -p "$OUT"
DEMO=$(mktemp -d /tmp/markhor-demo.XXXXXX)
trap 'kill ${XVFB:-} ${LAUNCHER:-} 2>/dev/null || true; rm -rf "$DEMO"' EXIT
mkdir -p "$DEMO/Documents" "$DEMO/.config/markhor"
printf 'quarterly notes\nthe quixoticneedle budget line\n' > "$DEMO/Documents/report.txt"
Xvfb "$DISP" -screen 0 1280x800x24 >/dev/null 2>&1 &
XVFB=$!
sleep 1
export DISPLAY="$DISP" HOME="$DEMO" USER=alex HOSTNAME=markhor-demo
markhor-launcher >"$DEMO/launcher.log" 2>&1 &
LAUNCHER=$!
sleep 2
shot() { # name query
  markhorctl launcher spotlight >/dev/null
  sleep 1
  xdotool type --delay 30 "$2"
  sleep 2
  import -window root "$OUT/$1.png"
  xdotool key Escape
  sleep 1
}
shot batch1-moonlight-dictionary "define serendipity"
shot batch1-moonlight-content "quixoticneedle"
shot batch1-moonlight-action "lock"
grep -q SPOTLIGHT_SHOWN "$DEMO/launcher.log"
echo "BATCH1_PROOF_OK shots in $OUT"
