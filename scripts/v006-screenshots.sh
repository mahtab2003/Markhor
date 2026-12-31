#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# v0.0.6 screenshot set for the Plan v3 comparison tables:
#   1920x1080: desktop, Markpad, Moonlight, Control Hub,
#              banner, Notice Center, Settings, Files,
#              Mission Deck
#   1280x800:  desktop (with a framed terminal)
#   1024x640:  desktop (small size)
# Settings / Files / Mission Deck each get a FRESH session so no
# UI state leaks between captures; window waits are polled, not
# fixed sleeps.  All captures are of the compositor overlay.
set -e
cd "$(dirname "$0")/.."
export PATH="$PWD/target/debug:$HOME/.cargo/bin:$PATH"
export HOME=/tmp/markhor-shot-home
export XDG_RUNTIME_DIR=/tmp/markhor-shot-run
mkdir -p docs/screenshots/v0.0.6

clean_procs() {
    for p in markhor-session markhor-wm markhor-panel markhor-dock markhor-launcher markhor-notify markhor-theme markhor-widgets markhor-files markhor-settings markhor-control; do pkill -x "$(printf %.15s "$p")" 2>/dev/null || true; done
    pkill -x xfce4-terminal 2>/dev/null || true
    sleep 1
}

start_session() { # start_session W H LOGTAG
    rm -rf "$HOME" "$XDG_RUNTIME_DIR"
    mkdir -p "$HOME/.config/markhor" "$XDG_RUNTIME_DIR" "$HOME/Documents"
    SHOT_W=$1; SHOT_H=$2; export SHOT_W SHOT_H
    echo "screenshot fixture document" > "$HOME/Documents/report.txt"
    DISP=:90
    Xvfb $DISP -screen 0 $1x$2x24 >/tmp/markhor-shot-xvfb.log 2>&1 &
    XVFB_PID=$!
    sleep 1
    export DISPLAY=$DISP
    eval "$(dbus-daemon --session --fork --print-address=1 --print-pid=1 | awk 'NR==1{print "DBUS_SESSION_BUS_ADDRESS="$1} NR==2{print "DBUS_PID="$1}')"
    export DBUS_SESSION_BUS_ADDRESS
    markhor-session >"/tmp/markhor-shot-session-$3.log" 2>&1 &
    sleep 6
    grep -q "SESSION_STARTED" "/tmp/markhor-shot-session-$3.log"
    OV=$(xprop -root _MARKHOR_COMPOSITOR_OVERLAY | grep -o "0x[0-9a-f]*" | head -1)
}

stop_session() {
    clean_procs
    kill $XVFB_PID 2>/dev/null || true
    kill $DBUS_PID 2>/dev/null || true
    sleep 1
}

shot() {
    # Re-read the overlay id every time: the WM may have restarted
    # (supervisor) and published a new overlay since session start;
    # a stale id fails the capture with BadWindow.
    # Capture via GetImage (ovdump), NOT xwd|convert: xwd mis-parses
    # the 24bpp overlay XWD (header bpp=24 vs bpl=5120) and paints
    # transparent widget/Dock margins black in the PNG. The overlay's
    # real content (verified by in-process and external GetImage) has
    # no black rim; xwd was the artifact.
    OV=$(xprop -root _MARKHOR_COMPOSITOR_OVERLAY | grep -o "0x[0-9a-f]*" | head -1)
    [ -n "$OV" ] || { echo "SHOT_FAIL: no compositor overlay for $1"; return 1; }
    # Prebuilt example binary, not `cargo run`: screenshots run with
    # HOME pointed at a scratch dir, so rustup cannot find its
    # default toolchain there.
    OV_ID="$OV" OV_W="$SHOT_W" OV_H="$SHOT_H" OV_OUT=/tmp/markhor-shot-ov.rgb \
        "$PWD/target/debug/examples/ovdump" >/dev/null 2>&1 \
        || { echo "SHOT_FAIL: ovdump failed for $1"; return 1; }
    python3 - "/tmp/markhor-shot-ov.rgb" "$SHOT_W" "$SHOT_H" "docs/screenshots/v0.0.6/$1" <<'PYEOF'
import sys
from PIL import Image
raw, w, h, out = sys.argv[1], int(sys.argv[2]), int(sys.argv[3]), sys.argv[4]
d = open(raw, 'rb').read()
im = Image.new('RGB', (w, h))
px = im.load()
for y in range(h):
    base = y * w * 4
    for x in range(w):
        off = base + x * 4
        b, g, r = d[off], d[off+1], d[off+2]
        px[x, y] = (r, g, b)
im.save(out)
PYEOF
}
trap stop_session EXIT
wait_name() { # wait_name <regex> <tries>
    _i=0
    while [ $_i -lt $2 ]; do
        xdotool search --name "$1" >/dev/null 2>&1 && return 0
        sleep 1; _i=$((_i + 1))
    done
    return 1
}

clean_procs

# ---- 1920x1080 main sequence ----
start_session 1920 1080 main
xfce4-terminal >/dev/null 2>&1 &
sleep 3
shot desktop-1920x1080.png
markhorctl launcher launchpad >/dev/null; sleep 2; shot launchpad-1920x1080.png
markhorctl launcher launchpad >/dev/null; sleep 1
markhorctl launcher spotlight >/dev/null; sleep 1.5
xdotool type "2+3*4"; sleep 1; shot spotlight-1920x1080.png
xdotool key Escape; sleep 0.7
markhor-control gui >/dev/null 2>&1 & sleep 2; shot control-center-1920x1080.png
pkill -x markhor-control 2>/dev/null || true; sleep 0.5
notify-send "Screenshot" "notification center fixture"; sleep 2
shot banner-1920x1080.png
markhorctl notify center >/dev/null; sleep 1.5; shot notification-center-1920x1080.png
# Closing the center is cleanup, not a gate: tolerate a refused
# connection (e.g. the daemon was restarted by the supervisor).
markhorctl notify center >/dev/null || true; sleep 1
stop_session

# ---- Settings (fresh session) ----
start_session 1920 1080 settings
markhor-settings >/dev/null 2>&1 &
wait_name "^System Settings$" 10 || { echo "SHOT_FAIL: settings did not open"; exit 1; }
sleep 2
shot settings-1920x1080.png
stop_session

# ---- Files (fresh session) ----
start_session 1920 1080 files
MARKHOR_FILES_GEOMETRY=200,120,1000,620 markhor-files "$HOME" >/dev/null 2>&1 &
wait_name "^markhor-files$" 10 || { echo "SHOT_FAIL: files did not open"; exit 1; }
sleep 2
shot files-1920x1080.png
stop_session

# ---- Mission Deck (fresh session, two real windows) ----
start_session 1920 1080 mc
xfce4-terminal >/dev/null 2>&1 &
sleep 2
markhor-settings >/dev/null 2>&1 &
wait_name "^System Settings$" 10 || { echo "SHOT_FAIL: settings for MC did not open"; exit 1; }
sleep 2
markhorctl wm mission-control >/dev/null; sleep 2; shot mission-control-1920x1080.png
markhorctl wm mission-control >/dev/null; sleep 1
stop_session

# ---- Smaller sizes: plain desktop ----
start_session 1280 800 mid
xfce4-terminal >/dev/null 2>&1 &
sleep 3
shot desktop-1280x800.png
stop_session

start_session 1024 640 small
xfce4-terminal >/dev/null 2>&1 &
sleep 3
shot desktop-1024x640.png
stop_session

echo "V006_SCREENSHOTS_OK"
ls docs/screenshots/v0.0.6/
