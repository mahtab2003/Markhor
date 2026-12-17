#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# v156-proof.sh — owner video-review item 6c: Control
# Center modules page. Baseline CC tiles=7; hiding Focus
# in Settings writes control.toml show_focus=false and
# CC reopens with tiles=6 comp-on AND comp-off.
set -e
cd "$(dirname "$0")/.."
export PATH="$HOME/.cargo/bin:$PWD/target/apt-tools/root/usr/bin:$PATH"
export LD_LIBRARY_PATH="$PWD/target/apt-tools/root/usr/lib/x86_64-linux-gnu${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}"
export CARGO_BUILD_JOBS=2 LIBRARY_PATH="$PWD/tools/lib"
export TMPDIR="$PWD/target/tmp-build"; mkdir -p "$TMPDIR"
cargo build 2>/dev/null
cargo build --examples 2>/dev/null
export PATH="$PWD/target/debug:$PATH"
OUT=docs/screenshots/v0.0.156
mkdir -p "$OUT"; rm -f "$OUT"/*.png
. "$(dirname "$0")/proof-common.sh"
export HOME="$PWD/target/v156-home-$RUN_ID"
export TMPDIR="$PWD/target/v156-tmp-$RUN_ID"
rm -rf "$HOME" "$TMPDIR"
mkdir -p "$HOME/.config/markhor" "$HOME/.local/share/applications" "$TMPDIR/run"
cp assets/applications/*.desktop "$HOME/.local/share/applications/" 2>/dev/null || true
printf 'mode = "light"\n' > "$HOME/.config/markhor/theme.toml"
printf 'dnd = true\n' > "$HOME/.config/markhor/notify.toml"
export XDG_RUNTIME_DIR="$TMPDIR/run"; chmod 700 "$XDG_RUNTIME_DIR"
export SDL_AUDIODRIVER=dummy
fail() { echo "V156_FAIL: $1"; tail -20 "$TMPDIR/session.log" 2>/dev/null || true; exit 1; }
PIDS=""
cleanup() {
    for p in $PIDS; do kill "$p" 2>/dev/null || true; done
    sleep 1
    for p in $PIDS; do kill -9 "$p" 2>/dev/null || true; done
    rm -f "/tmp/.X${DISP#:}-lock" "/tmp/.X${DISP2#:}-lock"
    rm -rf "$LOCKDIR" "$HOME" "$TMPDIR" 2>/dev/null || true
}
trap cleanup EXIT
start_session() { # $1 comp on|off, $2 display
    printf 'comp_mode = "%s"\n' "$1" > "$HOME/.config/markhor/wm.toml"
    export DISPLAY="$2"
    Xvfb "$DISPLAY" -screen 0 1280x800x24 >"$TMPDIR/xvfb-$1.log" 2>&1 &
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
    grep -q "SESSION_STARTED" "$TMPDIR/session.log" || fail "session ($1) did not start"
    sleep 2
}
stop_session() {
    for c in $(pgrep -P "$SES_PID" 2>/dev/null || true); do kill "$c" 2>/dev/null || true; done
    kill "$SES_PID" 2>/dev/null || true
    sleep 1
    for p in $PIDS; do kill -9 "$p" 2>/dev/null || true; done
    PIDS=""; sleep 1
}
shot() { sh scripts/ov-capture.sh "$1" 1280 800 || fail "shot $1"; [ -s "$1" ] || fail "shot $1 empty"; }
shot_root() {
    ROOT_ID=$(xwininfo -root | awk '/Window id:/{print $4}')
    [ -n "$ROOT_ID" ] || fail "root id"
    OV_ID="$ROOT_ID" OV_W=1280 OV_H=800 OV_OUT="$TMPDIR/root.rgb" \
        target/debug/examples/ovdump >/dev/null || fail "ovdump root"
    python3 -c "
from PIL import Image
d = open('$TMPDIR/root.rgb','rb').read()
assert len(d) == 1280*800*4, len(d)
Image.frombytes('RGB', (1280,800), d, 'raw', 'BGRX').save('$1')
" || fail "root png"
    [ -s "$1" ] || fail "shot $1 empty"
}

start_session on "$DISP"
markhor-control gui >"$TMPDIR/cc-base.log" 2>&1 &
CC_PID=$!; PIDS="$PIDS $CC_PID"; sleep 3
grep -q "CC_GEOMETRY.*tiles=7" "$TMPDIR/cc-base.log" \
    || { cat "$TMPDIR/cc-base.log"; fail "baseline tiles != 7"; }
shot "$OUT/light-control-7tiles.png"
kill "$CC_PID" 2>/dev/null || true; sleep 1

# Hide Focus (row 5, y=304) in Settings.
markhor-settings --page control-center >"$TMPDIR/settings.log" 2>&1 &
SET_PID=$!; PIDS="$PIDS $SET_PID"; sleep 3
shot "$OUT/light-control-center-page.png"
grep -q "SETTINGS_GLYPH_MISSING" "$TMPDIR/settings.log" && fail "glyph missing"
WID=$(xdotool search --name "System Settings" 2>/dev/null | head -1)
GEO=$(xdotool getwindowgeometry "$WID" 2>/dev/null)
WX=$(echo "$GEO" | sed -n 's/.*Position: \([0-9-]*\),.*/\1/p' | head -1)
WY=$(echo "$GEO" | sed -n 's/.*Position: [0-9-]*,\([0-9-]*\).*/\1/p' | head -1)
[ -n "$WX" ] && [ -n "$WY" ] || fail "settings geometry"
xdotool mousemove $((WX + 256 + 322)) $((WY - 28 + 304 + 12)) click 1; sleep 1
grep -q "SETTINGS_CCMOD show_focus false" "$TMPDIR/settings.log" \
    || { cat "$TMPDIR/settings.log"; fail "ccmod toggle"; }
grep -q "show_focus = false" "$HOME/.config/markhor/control.toml" \
    || fail "control.toml not written"
shot "$OUT/light-control-center-focus-off.png"
kill "$SET_PID" 2>/dev/null || true; sleep 1

markhor-control gui >"$TMPDIR/cc-6.log" 2>&1 &
CC_PID=$!; PIDS="$PIDS $CC_PID"; sleep 3
grep -q "CC_GEOMETRY.*tiles=6" "$TMPDIR/cc-6.log" \
    || { cat "$TMPDIR/cc-6.log"; fail "comp-on tiles != 6 after hide"; }
shot "$OUT/light-control-6tiles.png"
kill "$CC_PID" 2>/dev/null || true; sleep 1

# Dark page shot.
printf 'mode = "dark"\n' > "$HOME/.config/markhor/theme.toml"
sleep 2
markhor-settings --page control-center >"$TMPDIR/settings-dark.log" 2>&1 &
SET_PID=$!; PIDS="$PIDS $SET_PID"; sleep 3
shot "$OUT/dark-control-center-page.png"
kill "$SET_PID" 2>/dev/null || true; sleep 1
printf 'mode = "light"\n' > "$HOME/.config/markhor/theme.toml"
stop_session

# Comp-off: same tile list.
start_session off "$DISP2"
markhor-control gui >"$TMPDIR/cc-off.log" 2>&1 &
CC_PID=$!; PIDS="$PIDS $CC_PID"; sleep 3
grep -q "CC_GEOMETRY.*tiles=6" "$TMPDIR/cc-off.log" \
    || { cat "$TMPDIR/cc-off.log"; fail "comp-off tiles != 6"; }
shot_root "$OUT/light-control-6tiles-comp-off.png"
kill "$CC_PID" 2>/dev/null || true; sleep 1
stop_session

echo "V156_PROOF_OK"
