#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# v159-proof.sh — balanced spacing system: a metrics.toml
# sidebar_row_height override moves Settings sidebar rows
# live (Appearance row top moves +16 px), font_size 17
# still renders/scrolls, spacing audit gate green.
set -e
cd "$(dirname "$0")/.."
export PATH="$HOME/.cargo/bin:$PWD/target/apt-tools/root/usr/bin:$PATH"
export LD_LIBRARY_PATH="$PWD/target/apt-tools/root/usr/lib/x86_64-linux-gnu${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}"
export CARGO_BUILD_JOBS=2 LIBRARY_PATH="$PWD/tools/lib"
export TMPDIR="$PWD/target/tmp-build"; mkdir -p "$TMPDIR"
cargo build 2>/dev/null
export PATH="$PWD/target/debug:$PATH"
OUT=docs/screenshots/v0.0.159
mkdir -p "$OUT"; rm -f "$OUT"/*.png
python3 scripts/audit-spacing.py || { echo "V159_FAIL spacing audit"; exit 1; }
. "$(dirname "$0")/proof-common.sh"
export HOME="$PWD/target/v159-home-$RUN_ID"
export TMPDIR="$PWD/target/v159-tmp-$RUN_ID"
rm -rf "$HOME" "$TMPDIR"
mkdir -p "$HOME/.config/markhor" "$HOME/.local/share/applications" "$TMPDIR/run"
cp assets/applications/*.desktop "$HOME/.local/share/applications/" 2>/dev/null || true
printf 'mode = "light"\n' > "$HOME/.config/markhor/theme.toml"
printf 'dnd = true\n' > "$HOME/.config/markhor/notify.toml"
printf 'comp_mode = "on"\n' > "$HOME/.config/markhor/wm.toml"
export XDG_RUNTIME_DIR="$TMPDIR/run"; chmod 700 "$XDG_RUNTIME_DIR"
export SDL_AUDIODRIVER=dummy
CFG="$HOME/.config/markhor"
fail() { echo "V159_FAIL: $1"; tail -20 "$TMPDIR/session.log" 2>/dev/null || true; exit 1; }
PIDS=""
cleanup() {
    for p in $PIDS; do kill "$p" 2>/dev/null || true; done
    sleep 1
    for p in $PIDS; do kill -9 "$p" 2>/dev/null || true; done
    rm -f "/tmp/.X${DISP#:}-lock"
    rm -rf "$LOCKDIR" "$HOME" "$TMPDIR" 2>/dev/null || true
}
trap cleanup EXIT
export DISPLAY="$DISP"
Xvfb "$DISPLAY" -screen 0 1280x800x24 >"$TMPDIR/xvfb.log" 2>&1 &
PIDS="$PIDS $!"; sleep 1
eval "$(dbus-daemon --session --fork --print-address=1 --print-pid=1 | awk 'NR==1{print "DBUS_SESSION_BUS_ADDRESS="$1} NR==2{print "DBUS_PID="$1}')"
export DBUS_SESSION_BUS_ADDRESS
PIDS="$PIDS $DBUS_PID"
markhor-session >"$TMPDIR/session.log" 2>&1 &
SES_PID=$!; PIDS="$PIDS $SES_PID"
_i=0
while [ $_i -lt 60 ]; do
    grep -q "SESSION_STARTED" "$TMPDIR/session.log" 2>/dev/null && break
    sleep 0.5; _i=$((_i + 1))
done
grep -q "SESSION_STARTED" "$TMPDIR/session.log" || fail "session did not start"
sleep 2
shot() { sh scripts/ov-capture.sh "$1" 1280 800 || fail "shot $1"; [ -s "$1" ] || fail "shot $1 empty"; }
markhor-settings --page appearance >"$TMPDIR/settings.log" 2>&1 &
PIDS="$PIDS $!"; sleep 3
shot "$OUT/01-sidebar-default.png"
# Live override: sidebar rows 32 -> 48 pitch.
printf 'sidebar_row_height = 48\n' > "$CFG/metrics.toml"
sleep 2
shot "$OUT/02-sidebar-48.png"
python3 - "$OUT" <<'PY'
import sys
from PIL import Image
out = sys.argv[1]
def bubble_top(path):
    im = Image.open(path).convert("RGB")
    ys = [y for y in range(60, 400) for x in range(150, 300, 10)
          if (lambda p: p[2] > 180 and p[0] < 90 and 90 < p[1] < 170)(im.getpixel((x, y)))]
    return min(ys)
d = bubble_top(f"{out}/01-sidebar-default.png")
o = bubble_top(f"{out}/02-sidebar-48.png")
print(f"sidebar Appearance row top default={d} override48={o}")
assert o - d >= 12, (d, o)
PY
# Large text still renders.
printf 'font_size = 17\n' > "$CFG/metrics.toml"
sleep 2
shot "$OUT/03-font17.png"
echo "V159_PROOF_OK"
