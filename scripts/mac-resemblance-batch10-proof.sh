#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# Batch 10 proof: local clipboard history watcher records
# real X11 clipboard text, export/import codec round-trips
# through a local file, Settings > Moonlight shows the
# privacy controls + honest no-phone-sync note.
# Xvfb + demo identity. No phone is involved or faked.
set -eu
cd "$(dirname "$0")/.."
. scripts/proof-common.sh
export PATH="$HOME/.cargo/bin:$PWD/target/debug:$PATH"
OUT=docs/screenshots/mac-resemblance
mkdir -p "$OUT"
DEMO=$(mktemp -d /tmp/markhor-demo.XXXXXX)
trap 'kill ${XVFB:-} ${WM:-} ${CLIP:-} ${SET:-} 2>/dev/null || true; rm -rf "$DEMO"' EXIT
mkdir -p "$DEMO/.config/markhor"
Xvfb "$DISP" -screen 0 1280x800x24 >/dev/null 2>&1 &
XVFB=$!
sleep 1
export DISPLAY="$DISP" HOME="$DEMO" USER=alex HOSTNAME=markhor-demo
markhor-wm >"$DEMO/wm.log" 2>&1 &
WM=$!
sleep 2
markhor-clipboard >"$DEMO/clipboard.log" 2>&1 &
CLIP=$!
sleep 1
printf 'markhor clipboard history proof' | xclip -selection clipboard -i
sleep 2
grep -q "CLIPBOARD_RECORDED" "$DEMO/clipboard.log"
grep -q "markhor clipboard history proof" \
  "$DEMO/.local/share/markhor/clipboard-history.json"
markhor-clipboard --export "$DEMO/sync.json" >/dev/null
grep -q '"kind":"clipboard-text"' "$DEMO/sync.json"
markhor-clipboard --clear >/dev/null
markhor-clipboard --import "$DEMO/sync.json" >/dev/null
grep -q "markhor clipboard history proof" \
  "$DEMO/.local/share/markhor/clipboard-history.json"
markhor-settings --page spotlight >"$DEMO/settings.log" 2>&1 &
SET=$!
sleep 4
import -window root "$OUT/batch10-settings-moonlight-clipboard.png"
echo "BATCH10_PROOF_OK"
