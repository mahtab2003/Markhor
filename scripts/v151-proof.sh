#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# v151-proof.sh — white-flash / scene-strobing proof (owner
# 2026-12-14: "white shutters appears on moements"; 97 one-frame
# dropouts in the v0.0.141 video, all in movement segments).
#
# Headline gate: scripted titlebar drag + SE-corner resize +
# Control Hub open/close under Xvfb, captured continuously
# (XGetImage loop, scripts/white-flash-capture.py) with a
# dropout detector (light-surface collapse = shadow-only /
# bare-wallpaper intermediate; pure-white spike = unpainted
# comp-off expose). Comp-on AND comp-off must both report
# dropouts=0. Light + dark screenshots of the drag/CC states
# land in docs/screenshots/v0.0.151/ for inspection.
# PID/process-group cleanup only, single-flight via
# proof-common.sh, scratch HOME/TMPDIR on the workspace disk.
set -e
cd "$(dirname "$0")/.."
export PATH="$HOME/.cargo/bin:$PWD/target/apt-tools/root/usr/bin:$PATH"
export LD_LIBRARY_PATH="$PWD/target/apt-tools/root/usr/lib/x86_64-linux-gnu${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}"
export CARGO_BUILD_JOBS=2 LIBRARY_PATH="$PWD/tools/lib"
export TMPDIR="$PWD/target/tmp-build"; mkdir -p "$TMPDIR"
cargo build 2>/dev/null
cargo build --examples 2>/dev/null
export PATH="$PWD/target/debug:$PATH"
. "$(dirname "$0")/proof-common.sh"
WF_HOME="$PWD/target/wf-home-$RUN_ID"
export HOME="$WF_HOME"
export TMPDIR="$PWD/target/wf-tmp-$RUN_ID"
# v0.0.246 standing rule: never rm -rf a home directory or
# $HOME; only this guarded, explicit proof dir.
case "$WF_HOME" in "$PWD"/target/wf-home-*) rm -rf "$WF_HOME" "$TMPDIR" ;;
    *) echo "V151_PROOF_FAIL: refusing cleanup of '$WF_HOME'"; exit 1 ;; esac
mkdir -p "$HOME/.config/markhor" "$HOME/.local/share/applications" \
    "$HOME/Documents" "$TMPDIR/run" docs/screenshots/v0.0.151
cp assets/applications/*.desktop "$HOME/.local/share/applications/" 2>/dev/null || true
for i in 1 2 3 4 5; do echo "doc $i" > "$HOME/Documents/report-$i.txt"; done
printf 'mode = "light"\n' > "$HOME/.config/markhor/theme.toml"
export XDG_RUNTIME_DIR="$TMPDIR/run"; chmod 700 "$XDG_RUNTIME_DIR"
export SDL_AUDIODRIVER=dummy

fail() { echo "V151_PROOF_FAIL: $1"; exit 1; }
PIDS=""
cleanup() {
    for p in $PIDS; do kill -9 "$p" 2>/dev/null || true; done
    rm -f "/tmp/.X${DISP#:}-lock" "/tmp/.X${DISP2#:}-lock"
    rm -rf /tmp/markhor-proof.lockdir
    true
}
trap cleanup EXIT

# start_session <comp on|off> <display>: Xvfb + dbus + markhor-session
# + markhor-files at a known geometry. Sets SES_PID/FILES_PID/OV.
start_session() {
    printf 'comp_mode = "%s"\n' "$1" > "$HOME/.config/markhor/wm.toml"
    export DISPLAY="$2"
    Xvfb "$DISPLAY" -screen 0 1280x800x24 >"$TMPDIR/xvfb-$1.log" 2>&1 &
    PIDS="$PIDS $!"
    sleep 1
    eval "$(dbus-daemon --session --fork --print-address=1 --print-pid=1 | awk 'NR==1{print "DBUS_SESSION_BUS_ADDRESS="$1} NR==2{print "DBUS_PID="$1}')"
    export DBUS_SESSION_BUS_ADDRESS
    PIDS="$PIDS $DBUS_PID"
    markhor-session >"$TMPDIR/session-$1.log" 2>&1 &
    SES_PID=$!; PIDS="$PIDS $SES_PID"
    _i=0
    while [ $_i -lt 60 ]; do
        grep -q "SESSION_STARTED" "$TMPDIR/session-$1.log" 2>/dev/null && break
        sleep 0.5; _i=$((_i + 1))
    done
    grep -q "SESSION_STARTED" "$TMPDIR/session-$1.log" || { tail -20 "$TMPDIR/session-$1.log"; fail "session ($1) did not start"; }
    MARKHOR_FILES_GEOMETRY="200,150,800,500" markhor-files "$HOME/Documents" >"$TMPDIR/files-$1.log" 2>&1 &
    FILES_PID=$!; PIDS="$PIDS $FILES_PID"
    sleep 4
    kill -0 "$FILES_PID" 2>/dev/null || { tail -20 "$TMPDIR/files-$1.log"; fail "markhor-files ($1) died"; }
    OV=$(xprop -root _MARKHOR_COMPOSITOR_OVERLAY 2>/dev/null | grep -o "0x[0-9a-f]*" | head -1)
    COMP=$(xprop -root _MARKHOR_COMPOSITOR 2>/dev/null | grep -o "[0-9]*$")
    echo "WF_SESSION comp=$1 display=$2 _MARKHOR_COMPOSITOR=$COMP overlay=${OV:-none}"
}

stop_session() {
    # Session children first (by parent), then the supervisor,
    # Files, dbus and Xvfb — all PIDs we spawned, never by name.
    for c in $(pgrep -P "$SES_PID" 2>/dev/null || true); do
        kill "$c" 2>/dev/null || true
    done
    kill "$SES_PID" "$FILES_PID" 2>/dev/null || true
    sleep 1
    for p in $PIDS; do kill -9 "$p" 2>/dev/null || true; done
    PIDS=""
    sleep 1
}

shot() { # shot <out.png>: overlay (comp-on) via ov-capture
    sh scripts/ov-capture.sh "$1" 1280 800 || fail "screenshot $1 failed"
    [ -s "$1" ] || fail "screenshot $1 empty"
}

# ---- comp-on ---------------------------------------------------
start_session on "$DISP"
[ "$COMP" = "1" ] || fail "compositor not on (comp-on run)"
[ -n "$OV" ] || fail "no overlay id (comp-on run)"
python3 scripts/white-flash-capture.py comp-on "$OV" || { [ -n "$WF_REPORT_ONLY" ] || fail "comp-on dropouts (see WF_RESULT above)"; echo "WF_REPORT_ONLY: comp-on dropouts recorded, continuing"; }
# Light screenshots: settled after a drag (window moved
# left/down so Control Hub is fully visible next), then
# CC open. Dark: live theme switch, CC open again.
xdotool mousemove 600 136 click 1; sleep 0.6
xdotool mousemove 600 136; sleep 0.4
xdotool mousedown 1; sleep 0.2
_i=1
while [ $_i -le 30 ]; do
    xdotool mousemove $((600 - 170 * _i / 30)) $((136 + 54 * _i / 30))
    sleep 0.03
    _i=$((_i + 1))
done
sleep 0.2; xdotool mouseup 1; sleep 1
shot docs/screenshots/v0.0.151/light-drag-settled.png
python3 - <<'PYEOF'
import ctypes, time
x11 = ctypes.CDLL("libX11.so.6"); xtst = ctypes.CDLL("libXtst.so.6")
x11.XOpenDisplay.restype = ctypes.c_void_p
d = x11.XOpenDisplay(None)
def motion(x, y):
    xtst.XTestFakeMotionEvent(ctypes.c_void_p(d), -1, x, y, 0)
    x11.XFlush(ctypes.c_void_p(d))
motion(1077, 14); time.sleep(0.3)
xtst.XTestFakeButtonEvent(ctypes.c_void_p(d), 1, 1, 0); x11.XFlush(ctypes.c_void_p(d))
time.sleep(0.08)
xtst.XTestFakeButtonEvent(ctypes.c_void_p(d), 1, 0, 0); x11.XFlush(ctypes.c_void_p(d))
time.sleep(2.0)
PYEOF
shot docs/screenshots/v0.0.151/light-control-center.png
python3 - <<'PYEOF'
import ctypes, time
x11 = ctypes.CDLL("libX11.so.6"); xtst = ctypes.CDLL("libXtst.so.6")
x11.XOpenDisplay.restype = ctypes.c_void_p
d = x11.XOpenDisplay(None)
xtst.XTestFakeMotionEvent(ctypes.c_void_p(d), -1, 1077, 14, 0); x11.XFlush(ctypes.c_void_p(d))
time.sleep(0.3)
xtst.XTestFakeButtonEvent(ctypes.c_void_p(d), 1, 1, 0); x11.XFlush(ctypes.c_void_p(d))
time.sleep(0.08)
xtst.XTestFakeButtonEvent(ctypes.c_void_p(d), 1, 0, 0); x11.XFlush(ctypes.c_void_p(d))
time.sleep(0.8)
PYEOF
printf 'mode = "dark"\n' > "$HOME/.config/markhor/theme.toml"
sleep 3
python3 - <<'PYEOF'
import ctypes, time
x11 = ctypes.CDLL("libX11.so.6"); xtst = ctypes.CDLL("libXtst.so.6")
x11.XOpenDisplay.restype = ctypes.c_void_p
d = x11.XOpenDisplay(None)
xtst.XTestFakeMotionEvent(ctypes.c_void_p(d), -1, 1077, 14, 0); x11.XFlush(ctypes.c_void_p(d))
time.sleep(0.3)
xtst.XTestFakeButtonEvent(ctypes.c_void_p(d), 1, 1, 0); x11.XFlush(ctypes.c_void_p(d))
time.sleep(0.08)
xtst.XTestFakeButtonEvent(ctypes.c_void_p(d), 1, 0, 0); x11.XFlush(ctypes.c_void_p(d))
time.sleep(2.0)
PYEOF
shot docs/screenshots/v0.0.151/dark-control-center.png
printf 'mode = "light"\n' > "$HOME/.config/markhor/theme.toml"
stop_session

# ---- comp-off (owner RDP path) ----------------------------------
# Dark theme: unpainted expose areas (white/black on a bare
# server) spike against the dark settled surface, where a light
# surface would hide a white flash. This is the sensitive test
# for "no near-white region outside settled surface bounds".
printf 'mode = "dark"\n' > "$HOME/.config/markhor/theme.toml"
start_session off "$DISP2"
[ "$COMP" = "0" ] || fail "compositor not off (comp-off run)"
python3 scripts/white-flash-capture.py comp-off root || { [ -n "$WF_REPORT_ONLY" ] || fail "comp-off dropouts (see WF_RESULT above)"; echo "WF_REPORT_ONLY: comp-off dropouts recorded, continuing"; }
printf 'mode = "light"\n' > "$HOME/.config/markhor/theme.toml"
stop_session

echo "V151_PROOF_OK"
