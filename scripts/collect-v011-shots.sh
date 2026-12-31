#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# collect-v011-shots.sh — v0.0.11 screenshot set additions:
# the App Center tabs (item I4) and the Settings hardware
# pages with item J1's truthful labels, standalone on :94.
set -e
cd "$(dirname "$0")/.."
export PATH="$HOME/.cargo/bin:$PATH"
export CARGO_BUILD_JOBS=2 LIBRARY_PATH="$PWD/tools/lib"
cargo build 2>/dev/null
cargo build --examples 2>/dev/null || true
export PATH="$PWD/target/debug:$PWD/assets/terminal:$PATH"
mkdir -p docs/screenshots/v0.0.11
export HOME=/tmp/markhor-v011-home
rm -rf "$HOME"
export XDG_RUNTIME_DIR=/tmp/markhor-v011-run
mkdir -p "$HOME/.config/markhor" "$HOME/.local/share/applications" "$XDG_RUNTIME_DIR"
cp assets/applications/*.desktop "$HOME/.local/share/applications/" 2>/dev/null || true
for p in markhor-store markhor-settings; do pkill -x "$(printf %.15s "$p")" 2>/dev/null || true; done
Xvfb :94 -screen 0 1280x800x24 >/dev/null 2>&1 &
_XV=$!
sleep 1
export DISPLAY=:94
cap() {
    DISPLAY=:94 RD_OUT="/tmp/v011-$1.rgb" target/debug/examples/rootdump >/dev/null 2>&1
    python3 -c "
from PIL import Image
d = open('/tmp/v011-$1.rgb', 'rb').read()
Image.frombytes('RGB', (1280, 800), d, 'raw', 'BGRX').save('docs/screenshots/v0.0.11/$1.png')
"
}
# --- App Center: three tabs with real data ---
setsid env MARKHOR_STORE_GEOMETRY=140,90,980,620 target/debug/markhor-store >/tmp/v011-store.log 2>&1 &
sleep 6
grep -q "STORE_READY" /tmp/v011-store.log || { echo "COLLECT_FAIL: store not ready"; cat /tmp/v011-store.log; exit 1; }
cap store-browse
xdotool mousemove 230 146 click 1
sleep 3
cap store-installed
grep -q "STORE_INSTALLED_OK\|Installed" /tmp/v011-store.log || true
xdotool mousemove 230 177 click 1
sleep 14
cap store-updates
pkill -x markhor-store 2>/dev/null || true
sleep 1
# --- Settings hardware pages (item J1 labels) ---
for page in network bluetooth sound battery; do
    setsid target/debug/markhor-settings --page $page >/tmp/v011-settings-$page.log 2>&1 &
    sleep 3
    cap settings-$page
    pkill -x markhor-setting 2>/dev/null || true
    sleep 1
done
kill $_XV 2>/dev/null || true
echo "COLLECT_V011_OK"
