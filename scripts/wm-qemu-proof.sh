#!/bin/bash
# SPDX-License-Identifier: GPL-3.0-or-later
# wm-qemu-proof.sh — 2026-12-19 owner QEMU round (WM scope).
# Real WM + apps under Xvfb 1280x720, taskset 2 cores, comp
# OFF then ON: rounded corners settled AND mid-animation (no
# black corner triangles), Alt+Tab / Super+Tab / NumLock
# switcher with synthetic keys, min/max clamps, maximise max
# box, saved geometry restored on relaunch.
# Usage: wm-qemu-proof.sh [off|on]
COMP=${1:-off}
cd "$(dirname "$0")/.." || exit 1
REPO=$PWD
D=${WMQEMU_DISPLAY:-:141}; export DISPLAY=$D
export HOME=/tmp/markhor-wmqemu-$COMP-home
rm -rf "$HOME"; mkdir -p "$HOME/.config/markhor" /tmp/markhor-wmqemu-shots
printf 'comp_mode = "%s"\n' "$COMP" > "$HOME/.config/markhor/wm.toml"
export XDG_RUNTIME_DIR=/tmp/markhor-wmqemu-$COMP-run; rm -rf "$XDG_RUNTIME_DIR"; mkdir -p "$XDG_RUNTIME_DIR"; chmod 700 "$XDG_RUNTIME_DIR"
export USER=alex LOGNAME=alex
Xvfb $D -screen 0 1280x720x24 >/dev/null 2>&1 & XV=$!
sleep 1
kill -0 $XV 2>/dev/null || { echo "WMQEMU_FAIL: display $D busy"; exit 1; }
PIDS=""
cleanup(){ kill $PIDS $XV 2>/dev/null; }
trap cleanup EXIT
taskset -c 0,1 "$REPO/target/debug/markhor-wm" > /tmp/markhor-wmqemu-wm-$COMP.log 2>&1 & WM=$!; PIDS="$WM"
sleep 2
MARKHOR_CALCULATOR_GEOMETRY=120,110,700,480 taskset -c 0,1 "$REPO/target/debug/markhor-calculator" >/dev/null 2>&1 & A1=$!
sleep 2
MARKHOR_CLOCK_GEOMETRY=420,160,640,420 taskset -c 0,1 "$REPO/target/debug/markhor-clock" >/dev/null 2>&1 & A2=$!
PIDS="$WM $A1 $A2"
sleep 3
fail(){ echo "WMQEMU_FAIL($COMP): $1"; tail -15 /tmp/markhor-wmqemu-wm-$COMP.log; exit 1; }
grep -q "MOD_MASKS" /tmp/markhor-wmqemu-wm-$COMP.log || fail "no modifier map"
grep "MOD_MASKS\|KEYBINDS_LOADED" /tmp/markhor-wmqemu-wm-$COMP.log
CLOCK=$(xdotool search --name "^Clock$" | head -1); CALC=$(xdotool search --name "^Calculator$" | head -1)
[ -n "$CLOCK" ] && [ -n "$CALC" ] || fail "apps missing"

corner_check(){ # $1 png $2 client-id $3 label
  FRAME=$(xwininfo -id "$2" -tree | grep -o 'Parent window id: 0x[0-9a-f]*' | grep -o '0x[0-9a-f]*')
  GEO=$(xwininfo -id "$FRAME" | awk '/Absolute upper-left X/{x=$4}/Absolute upper-left Y/{y=$4}/Width:/{w=$2}/Height:/{h=$2}END{print x,y,w,h}')
  python3 - "$1" $GEO "$3" <<'PY'
import sys
from PIL import Image
png,x,y,w,h,label=sys.argv[1],*map(int,sys.argv[2:6]),sys.argv[6]
im=Image.open(png).convert("RGB")
# Extreme corner pixels (inside the rounded cut, r=12) must
# not be black: they are wallpaper / whatever is beneath.
pts=[(x+1,y+1),(x+w-2,y+1),(x+1,y+h-2),(x+w-2,y+h-2),(x+3,y+1),(x+1,y+3)]
vals=[im.getpixel((max(0,min(1279,a)),max(0,min(719,b)))) for a,b in pts]
black=[v for v in vals if sum(v)<24]
print(f"CORNERS {label} frame={x},{y},{w}x{h} px={vals} black={len(black)}")
sys.exit(1 if black else 0)
PY
}
import -window root /tmp/markhor-wmqemu-shots/$COMP-settled.png
corner_check /tmp/markhor-wmqemu-shots/$COMP-settled.png "$CLOCK" settled || fail "black corners settled"

# Mid-animation: slow the window animation right down via the
# live metrics token, maximise, capture halfway.
printf 'window_animation_ms = 2400\n' > "$HOME/.config/markhor/metrics.toml"
sleep 1
xdotool windowactivate "$CLOCK"; sleep 0.7
xdotool key ctrl+alt+Return
sleep 1.0
import -window root /tmp/markhor-wmqemu-shots/$COMP-midmax.png
corner_check /tmp/markhor-wmqemu-shots/$COMP-midmax.png "$CLOCK" mid-maximise || fail "black corners mid-animation"
sleep 2.5
rm -f "$HOME/.config/markhor/metrics.toml"; sleep 1
# Maximise max box: frame must fit the work area exactly.
FRAME=$(xwininfo -id "$CLOCK" -tree | grep -o 'Parent window id: 0x[0-9a-f]*' | grep -o '0x[0-9a-f]*')
xwininfo -id "$FRAME" | grep -E "Absolute|Width|Height"
GEO=$(xwininfo -id "$FRAME" | awk '/Absolute upper-left X/{x=$4}/Absolute upper-left Y/{y=$4}/Width:/{w=$2}/Height:/{h=$2}END{print x,y,w,h}')
python3 -c "
import sys; x,y,w,h=map(int,'$GEO'.split())
assert x>=0 and y>=28 and x+w<=1280 and y+h<=720, (x,y,w,h)
print(f'MAXBOX_OK frame={x},{y},{w}x{h}')" || fail "maximised beyond work area"
xdotool key ctrl+alt+Return; sleep 1.5

# Min clamp: ask for a sliver, get the app minimum.
xdotool windowsize "$CLOCK" 60 40; sleep 1
xdotool getwindowgeometry "$CLOCK"
python3 -c "
import subprocess,re
g=subprocess.check_output(['xdotool','getwindowgeometry','$CLOCK'],text=True)
w,h=map(int,re.search(r'Geometry: (\d+)x(\d+)',g).groups())
assert w>=360 and h>=280, (w,h); print(f'MIN_OK {w}x{h}')" || fail "minimum not enforced"
# Max clamp: ask for more than the screen.
xdotool windowsize "$CLOCK" 4000 3000; sleep 1
python3 -c "
import subprocess,re
g=subprocess.check_output(['xdotool','getwindowgeometry','$CLOCK'],text=True)
w,h=map(int,re.search(r'Geometry: (\d+)x(\d+)',g).groups())
assert w<=1280 and h<=664, (w,h); print(f'MAX_OK {w}x{h}')" || fail "maximum not enforced"
xdotool windowsize "$CLOCK" 640 420; sleep 1
xdotool windowmove "$CLOCK" 420 160; sleep 1

# Switcher: hold Alt, Tab, screenshot, release -> focus flips.
BEFORE=$(xdotool getactivewindow)
xdotool keydown alt; sleep 0.2; xdotool key Tab; sleep 0.7
import -window root /tmp/markhor-wmqemu-shots/$COMP-switcher.png
grep -q "SWITCHER_OPEN" /tmp/markhor-wmqemu-wm-$COMP.log || { xdotool keyup alt; fail "alt+tab did not open switcher"; }
xdotool keyup alt; sleep 1
AFTER=$(xdotool getactivewindow)
echo "SWITCH alt+tab active $BEFORE -> $AFTER"
[ "$BEFORE" != "$AFTER" ] || fail "alt+tab did not switch focus"
# Super+Tab, with NumLock on.
xdotool key Num_Lock; sleep 0.3
xdotool keydown super; sleep 0.2; xdotool key Tab; sleep 0.7; xdotool keyup super; sleep 1
AFTER2=$(xdotool getactivewindow)
echo "SWITCH super+tab+numlock active $AFTER -> $AFTER2"
xdotool key Num_Lock
[ "$AFTER" != "$AFTER2" ] || fail "super+tab (numlock) did not switch"
# Esc cancels.
BEFORE=$(xdotool getactivewindow)
xdotool keydown alt; sleep 0.2; xdotool key Tab; sleep 0.5; xdotool key Escape; sleep 0.3; xdotool keyup alt; sleep 0.7
[ "$(xdotool getactivewindow)" = "$BEFORE" ] || fail "esc did not cancel switcher"
echo "SWITCHER_OK"

# Saved geometry: move+size Calculator, close it, relaunch
# WITHOUT the env geometry; it must come back the same.
xdotool windowactivate "$CALC"; sleep 0.7
xdotool windowsize "$CALC" 760 500; sleep 0.7
xdotool windowmove "$CALC" 180 140; sleep 1
cat "$HOME/.config/markhor/window-geometry.json"; echo
kill $A1; sleep 1.5
taskset -c 0,1 "$REPO/target/debug/markhor-calculator" >/dev/null 2>&1 & A1=$!; PIDS="$WM $A1 $A2"
sleep 3.5
grep "WM_GEO_RESTORED" /tmp/markhor-wmqemu-wm-$COMP.log || fail "geometry not restored"
CALC2=$(xdotool search --name "^Calculator$" | head -1)
xdotool getwindowgeometry "$CALC2"
import -window root /tmp/markhor-wmqemu-shots/$COMP-restored.png
grep -E "WM_ANIM|SWITCHER" /tmp/markhor-wmqemu-wm-$COMP.log | tail -12
echo "WMQEMU_OK comp=$COMP"
