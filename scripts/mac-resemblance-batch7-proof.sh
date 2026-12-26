#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# Batch 7 proof: dynamic wallpaper (forced to night file)
# + screen saver clock style. Xvfb + demo identity.
set -eu
cd "$(dirname "$0")/.."
. scripts/proof-common.sh
export PATH="$HOME/.cargo/bin:$PWD/target/debug:$PATH"
OUT=docs/screenshots/mac-resemblance
mkdir -p "$OUT"
DEMO=$(mktemp -d /tmp/markhor-demo.XXXXXX)
trap 'kill ${XVFB:-} ${WM:-} ${SAVER:-} 2>/dev/null || true; rm -rf "$DEMO"' EXIT
mkdir -p "$DEMO/.config/markhor"
# day_start == night_start => night file always (proof forcing).
cat > "$DEMO/.config/markhor/wallpapers.toml" <<'EOF'
[dynamic]
enabled = true
day_file = "aurora-light.png"
night_file = "markhor-crimson.png"
day_start = 0
night_start = 0
EOF
printf 'saver_style = "clock"\nrequire_password = false\n' > "$DEMO/.config/markhor/lock.toml"
Xvfb "$DISP" -screen 0 1280x800x24 >/dev/null 2>&1 &
XVFB=$!
sleep 1
export DISPLAY="$DISP" HOME="$DEMO" USER=alex HOSTNAME=markhor-demo
markhor-wm >"$DEMO/wm.log" 2>&1 &
WM=$!
sleep 3
import -window root "$OUT/batch7-dynamic-wallpaper.png"
markhor-saver >"$DEMO/saver.log" 2>&1 &
SAVER=$!
sleep 3
import -window root "$OUT/batch7-saver-clock.png"
echo "BATCH7_PROOF_OK"
