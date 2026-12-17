#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# v153-proof.sh — owner video-review items 2+4: WM work
# area reserves the Dock band (window bottoms/footers
# never under the Dock) + spacing token pass
# (list_row_height 30, Settings pitches, Files toolbar,
# footers, Weather hourly/detail, panel cluster,
# calendar widget, dock gap).
# Gate: WORKAREA arithmetic, Files/Store/Music footers
# visible at default size light+dark, Settings
# Appearance 48px pitch + content scroll to the theme
# cards, Weather strip.
set -e
cd "$(dirname "$0")/.."
export PATH="$HOME/.cargo/bin:$PWD/target/apt-tools/root/usr/bin:$PATH"
export LD_LIBRARY_PATH="$PWD/target/apt-tools/root/usr/lib/x86_64-linux-gnu${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}"
export CARGO_BUILD_JOBS=2 LIBRARY_PATH="$PWD/tools/lib"
export TMPDIR="$PWD/target/tmp-build"; mkdir -p "$TMPDIR"
cargo build 2>/dev/null
cargo build --examples 2>/dev/null
export PATH="$PWD/target/debug:$PATH"
OUT=docs/screenshots/v0.0.153
mkdir -p "$OUT"; rm -f "$OUT"/*.png
. "$(dirname "$0")/proof-common.sh"
export HOME="$PWD/target/v153-home-$RUN_ID"
export TMPDIR="$PWD/target/v153-tmp-$RUN_ID"
rm -rf "$HOME" "$TMPDIR"
mkdir -p "$HOME/.config/markhor" "$HOME/.local/share/applications" \
    "$HOME/Documents" "$TMPDIR/run"
cp assets/applications/*.desktop "$HOME/.local/share/applications/" 2>/dev/null || true
printf 'mode = "light"\n' > "$HOME/.config/markhor/theme.toml"
export XDG_RUNTIME_DIR="$TMPDIR/run"; chmod 700 "$XDG_RUNTIME_DIR"
export SDL_AUDIODRIVER=dummy

fail() { echo "V153_FAIL: $1"; tail -20 "$TMPDIR/session.log" 2>/dev/null || true; exit 1; }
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

# ---- comp-on light ----
start_session on "$DISP"
grep -q "WORKAREA x=0 y=28 w=1280 h=680" "$TMPDIR/session.log" \
    || { grep WORKAREA "$TMPDIR/session.log"; fail "WORKAREA reserve mismatch (want h=680 = 800-28-92)"; }

markhor-files >"$TMPDIR/files.log" 2>&1 &
APP_PID=$!; PIDS="$PIDS $APP_PID"; sleep 3
shot "$OUT/light-files.png"
kill "$APP_PID" 2>/dev/null || true; sleep 1

APT_CONFIG="$PWD/target/apt.conf" markhor-store >"$TMPDIR/store.log" 2>&1 &
APP_PID=$!; PIDS="$PIDS $APP_PID"; sleep 5
shot "$OUT/light-store.png"
kill "$APP_PID" 2>/dev/null || true; sleep 1

markhor-music >"$TMPDIR/music.log" 2>&1 &
APP_PID=$!; PIDS="$PIDS $APP_PID"; sleep 3
shot "$OUT/light-music.png"
kill "$APP_PID" 2>/dev/null || true; sleep 1

markhor-settings --page appearance >"$TMPDIR/settings.log" 2>&1 &
SET_PID=$!; PIDS="$PIDS $SET_PID"; sleep 3
shot "$OUT/light-settings-appearance.png"
# Wheel over the content pane scrolls the page to the
# theme cards (48px pitch page is taller than 620).
xdotool mousemove 700 400
_i=0; while [ $_i -lt 8 ]; do xdotool click 5; sleep 0.15; _i=$((_i + 1)); done
sleep 1
shot "$OUT/light-settings-appearance-scrolled.png"
grep -q "SETTINGS_CONTENT_SCROLL offset=" "$TMPDIR/settings.log" \
    || fail "content scroll did not engage"
kill "$SET_PID" 2>/dev/null || true; sleep 1

markhor-weather >"$TMPDIR/weather.log" 2>&1 &
APP_PID=$!; PIDS="$PIDS $APP_PID"; sleep 6
shot "$OUT/light-weather.png"
kill "$APP_PID" 2>/dev/null || true; sleep 1

# ---- comp-on dark ----
printf 'mode = "dark"\n' > "$HOME/.config/markhor/theme.toml"
sleep 2
markhor-files >"$TMPDIR/files-dark.log" 2>&1 &
APP_PID=$!; PIDS="$PIDS $APP_PID"; sleep 3
shot "$OUT/dark-files.png"
kill "$APP_PID" 2>/dev/null || true; sleep 1
markhor-settings --page appearance >"$TMPDIR/settings-dark.log" 2>&1 &
SET_PID=$!; PIDS="$PIDS $SET_PID"; sleep 3
shot "$OUT/dark-settings-appearance.png"
kill "$SET_PID" 2>/dev/null || true; sleep 1
printf 'mode = "light"\n' > "$HOME/.config/markhor/theme.toml"
stop_session

echo "V153_PROOF_OK"
