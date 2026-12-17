#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# v152-proof.sh — owner video-review items 1+3: Settings
# sidebar glyphs (General/Printers/Software Update were
# blank tiles; Focus/Screen Saver and Menu Bar/Date &
# Time shared glyphs; three identical grey tiles) and
# Control Hub tile padding (subtitle flush to tile
# edge, ~56px dead space under last row).
# Gate: glyph audit, real session comp-on (Settings top
# + scrolled-bottom sidebar rows, CC light + dark) and
# comp-off dark CC (owner RDP path), CC_GEOMETRY log
# arithmetic, no SETTINGS_GLYPH_MISSING.
set -e
cd "$(dirname "$0")/.."
export PATH="$HOME/.cargo/bin:$PWD/target/apt-tools/root/usr/bin:$PATH"
export LD_LIBRARY_PATH="$PWD/target/apt-tools/root/usr/lib/x86_64-linux-gnu${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}"
export CARGO_BUILD_JOBS=2 LIBRARY_PATH="$PWD/tools/lib"
export TMPDIR="$PWD/target/tmp-build"; mkdir -p "$TMPDIR"
cargo build 2>/dev/null
cargo build --examples 2>/dev/null
export PATH="$PWD/target/debug:$PATH"
OUT=docs/screenshots/v0.0.152
mkdir -p "$OUT"; rm -f "$OUT"/*.png
python3 scripts/audit-glyphs.py
. "$(dirname "$0")/proof-common.sh"
export HOME="$PWD/target/v152-home-$RUN_ID"
export TMPDIR="$PWD/target/v152-tmp-$RUN_ID"
rm -rf "$HOME" "$TMPDIR"
mkdir -p "$HOME/.config/markhor" "$HOME/.local/share/applications" \
    "$HOME/Documents" "$TMPDIR/run"
cp assets/applications/*.desktop "$HOME/.local/share/applications/" 2>/dev/null || true
printf 'mode = "light"\n' > "$HOME/.config/markhor/theme.toml"
export XDG_RUNTIME_DIR="$TMPDIR/run"; chmod 700 "$XDG_RUNTIME_DIR"
export SDL_AUDIODRIVER=dummy

fail() { echo "V152_FAIL: $1"; tail -20 "$TMPDIR/session.log" 2>/dev/null || true; exit 1; }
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
    PIDS="$PIDS $!"
    sleep 1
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
shot_root() { # comp-off: root capture via ovdump GetImage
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

# ---- comp-on light: Settings sidebar + CC ----
start_session on "$DISP"
markhor-settings --page general >"$TMPDIR/settings.log" 2>&1 &
SET_PID=$!; PIDS="$PIDS $SET_PID"
sleep 3
kill -0 "$SET_PID" 2>/dev/null || fail "markhor-settings died"
shot "$OUT/light-settings-sidebar-top.png"
# Scroll sidebar to the bottom rows (Printers, Date & Time,
# Language, Software Update, Storage, About).
xdotool mousemove 170 400
_i=0; while [ $_i -lt 12 ]; do xdotool click 5; sleep 0.15; _i=$((_i + 1)); done
sleep 1
shot "$OUT/light-settings-sidebar-bottom.png"
grep -q "SETTINGS_GLYPH_MISSING" "$TMPDIR/settings.log" && fail "settings glyph missing (see log)"
kill "$SET_PID" 2>/dev/null || true; sleep 1

markhor-control gui >"$TMPDIR/control.log" 2>&1 &
CC_PID=$!; PIDS="$PIDS $CC_PID"
sleep 3
shot "$OUT/light-control-center.png"
grep -q "CC_GEOMETRY panel_w=384 panel_h=346 pad=16 gap=14 tile_w=169 tile_h=68 disc_cx=32 text_x=60 text_w=97 right_inset=12" \
    "$TMPDIR/control.log" || { cat "$TMPDIR/control.log"; fail "CC_GEOMETRY mismatch"; }
kill "$CC_PID" 2>/dev/null || true; sleep 1

# ---- comp-on dark: Settings + CC ----
printf 'mode = "dark"\n' > "$HOME/.config/markhor/theme.toml"
sleep 2
markhor-settings --page general >"$TMPDIR/settings-dark.log" 2>&1 &
SET_PID=$!; PIDS="$PIDS $SET_PID"
sleep 3
shot "$OUT/dark-settings-sidebar-top.png"
kill "$SET_PID" 2>/dev/null || true; sleep 1
markhor-control gui >"$TMPDIR/control-dark.log" 2>&1 &
CC_PID=$!; PIDS="$PIDS $CC_PID"
sleep 3
shot "$OUT/dark-control-center.png"
kill "$CC_PID" 2>/dev/null || true; sleep 1
stop_session

# ---- comp-off dark CC (owner RDP path) ----
start_session off "$DISP2"
markhor-control gui >"$TMPDIR/control-off.log" 2>&1 &
CC_PID=$!; PIDS="$PIDS $CC_PID"
sleep 3
shot_root "$OUT/dark-control-center-comp-off.png"
grep -q "CC_GEOMETRY panel_w=384 panel_h=346" "$TMPDIR/control-off.log" || fail "CC_GEOMETRY comp-off mismatch"
kill "$CC_PID" 2>/dev/null || true
printf 'mode = "light"\n' > "$HOME/.config/markhor/theme.toml"
stop_session

echo "V152_PROOF_OK"
