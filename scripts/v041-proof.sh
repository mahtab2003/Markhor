#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# v041-proof.sh — v0.0.41 proof: WM titlebar + Mission Deck
# retained-scene migration, dock hover-label window reuse.
# Real comp-on session under Xvfb at 1920x1080; captures
# docs/screenshots/v0.0.41/ (light + dark).
# MARKHOR_SCENE_STATS segment assertions (titlebar frames are the
# 6-node ones — bg/traffic/title/2 side columns/bottom strip;
# Mission Deck frames are 10 nodes with 2 windows, 11 with
# a hover badge; dock label frames are 3 nodes):
#  - focus change: only traffic+title nodes repaint (2/6) on
#    the old/new frames, small presented area.
#  - re-focus the active window: unchanged frames 0/0.
#  - traffic-light hover on/off: 1/6 node, cluster-sized
#    present.
#  - title rename (WM_NAME): 1/6 node (the title strip).
#  - Mission Deck open: entrance paints the node set once,
#    later entrance frames paint 0 (block-diff present).
#  - MC tile hover badge on/move/off: <=1 node painted,
#    badge-sized present; pill hover badge likewise.
#  - dock label: first show paints 3/3; hide + re-show the
#    same label repaints 0 (reused window + cached scene),
#    present forced to the label area after remap.
# Cleanup is PID-scoped only (no name-based pkill).
set -e
cd "$(dirname "$0")/.."
export PATH="$HOME/.cargo/bin:$PATH"
export CARGO_BUILD_JOBS=2 LIBRARY_PATH="$PWD/tools/lib"
export TMPDIR="$PWD/target/tmp-build"; mkdir -p "$TMPDIR"
cargo build 2>/dev/null
cargo build --examples 2>/dev/null || true
export PATH="$PWD/target/debug:$PWD/assets/terminal:$PATH"
OUT=docs/screenshots/v0.0.41
mkdir -p "$OUT"; rm -f "$OUT"/*.png
. "$(dirname "$0")/proof-common.sh"
fail() {
    echo "V041_FAIL: $1"
    tail -20 "$TMPDIR/session.log" 2>/dev/null || true
    exit 1
}
W=1920; H=1080
export HOME="$PWD/target/v041-home-$RUN_ID"
export TMPDIR="$PWD/target/v041-tmp-$RUN_ID"
rm -rf "$HOME" "$TMPDIR"
mkdir -p "$HOME/.config/markhor" "$HOME/.local/share/applications" \
  "$HOME/Pictures" "$HOME/Documents" "$HOME/Desktop" "$HOME/Downloads" "$TMPDIR"
cp assets/applications/*.desktop "$HOME/.local/share/applications/" 2>/dev/null || true
printf 'comp_mode = "on"\n' > "$HOME/.config/markhor/wm.toml"
printf 'mode = "light"\n' > "$HOME/.config/markhor/theme.toml"
export MARKHOR_SCENE_STATS="$TMPDIR/scene.log"
export XDG_RUNTIME_DIR="$TMPDIR/run"; mkdir -p "$XDG_RUNTIME_DIR"; chmod 700 "$XDG_RUNTIME_DIR"
eval "$(dbus-daemon --session --fork --print-address=1 --print-pid=1 | awk 'NR==1{print "DBUS_SESSION_BUS_ADDRESS="$1} NR==2{print "DBUS_PID="$1}')"
export DBUS_SESSION_BUS_ADDRESS DBUS_PID
SLOG="$TMPDIR/session.log"
kill_pid() { [ -n "${1:-}" ] && kill "$1" 2>/dev/null || true; }
cleanup() {
    kill_pid "${CALC_PID:-}"; kill_pid "${NOTES_PID:-}"
    if [ -n "${SESSION_PID:-}" ]; then
        for p in $(pgrep -P "$SESSION_PID" 2>/dev/null || true); do kill_pid "$p"; done
        kill_pid "$SESSION_PID"
    fi
    kill_pid "${DBUS_PID:-}"; kill_pid "${_XV:-}"
    if [ -z "${V041_KEEP:-}" ]; then
        rm -rf "$LOCKDIR" "$HOME" "$TMPDIR" 2>/dev/null || true
    else
        echo "V041_KEEP tmp=$TMPDIR home=$HOME"
        rm -rf "$LOCKDIR" 2>/dev/null || true
    fi
}
trap cleanup EXIT
cap() {
    _ov=$(xprop -root _MARKHOR_COMPOSITOR_OVERLAY 2>/dev/null | grep -o "0x[0-9a-f]*" | head -1)
    OV_ID="$_ov" OV_W=$W OV_H=$H OV_OUT="$TMPDIR/cap.rgb" \
        target/debug/examples/ovdump >/dev/null 2>&1 || fail "capture $1"
    python3 -c "
from PIL import Image
d = open('$TMPDIR/cap.rgb','rb').read()
Image.frombytes('RGB', ($W,$H), d, 'raw', 'BGRX').save('$OUT/$1.png')
"
    rm -f "$TMPDIR/cap.rgb"; echo "CAP_OK $1"
}
mark() { wc -l < "$MARKHOR_SCENE_STATS" 2>/dev/null || echo 0; }
# seg_check <from> <label> <min_total> <max_total> <expr>
seg_check() {
    python3 - "$MARKHOR_SCENE_STATS" "$1" "$2" "$3" "$4" "$5" <<'PYEOF' || fail "scene segment $2"
import sys
path, start, label = sys.argv[1], int(sys.argv[2]), sys.argv[3]
lo, hi, expr = int(sys.argv[4]), int(sys.argv[5]), sys.argv[6]
frames = []
for i, line in enumerate(open(path)):
    if i < start:
        continue
    p = line.split()
    if len(p) != 6:
        continue
    painted, total = p[5].split("/")
    if lo <= int(total) <= hi:
        frames.append((int(p[3]), int(p[4]), int(painted), int(total)))
print(f"SEG {label} frames={len(frames)} presented={sum(f[1] for f in frames)} "
      f"painted={sum(f[2] for f in frames)} detail={frames}")
assert frames, f"{label}: no scene frames in [{lo},{hi}]"
assert eval(expr), f"{label}: {expr} over {frames}"
print(f"SEG_OK {label}")
PYEOF
}
Xvfb $DISP -screen 0 ${W}x${H}x24 >/dev/null 2>&1 &
_XV=$!; sleep 1; export DISPLAY=$DISP
markhor-session >"$SLOG" 2>&1 &
SESSION_PID=$!
i=0; while [ $i -lt 40 ]; do grep -q SESSION_STARTED "$SLOG" 2>/dev/null && break; sleep 0.5; i=$((i+1)); done
grep -q SESSION_STARTED "$SLOG" || fail "session did not start"
sleep 4
MARKHOR_CALCULATOR_GEOMETRY=200,150,700,560 markhor-calculator >"$TMPDIR/calc.log" 2>&1 &
CALC_PID=$!
sleep 2
MARKHOR_NOTES_GEOMETRY=1020,180,760,560 markhor-notes >"$TMPDIR/notes.log" 2>&1 &
NOTES_PID=$!
sleep 3
CALC_WID=$(xdotool search --onlyvisible --name "Calculator" | head -1)
NOTES_WID=$(xdotool search --onlyvisible --name "Notes" | head -1)
[ -n "$CALC_WID" ] && [ -n "$NOTES_WID" ] || fail "app windows missing calc=$CALC_WID notes=$NOTES_WID"
echo "WINDOWS calc=$CALC_WID notes=$NOTES_WID"
xdotool mousemove 960 900; sleep 1
cap light-desktop
# Focus change: Notes (active, launched last) -> Calculator.
# Calculator frame titlebar is at y=150-28=122; click its client.
M=$(mark)
xdotool mousemove 300 220 click 1; sleep 1.2
seg_check "$M" focus-change 6 6 \
  "any(f[2] == 2 for f in frames) and all(f[2] <= 2 for f in frames) and sum(f[1] for f in frames) < 40000"
# Re-focus the already-active window: unchanged 0/0.
M=$(mark)
xdotool mousemove 320 220 click 1; sleep 1
seg_check "$M" refocus-unchanged 6 6 \
  "any(f[2] == 0 and f[1] == 0 for f in frames) and all(f[2] == 0 for f in frames)"
# Traffic-light hover: cluster centre x=200+18, y=122+14.
M=$(mark)
xdotool mousemove 218 136; sleep 1
seg_check "$M" traffic-hover-on 6 6 \
  "any(f[2] == 1 and 0 < f[1] <= 4000 for f in frames) and all(f[2] <= 1 for f in frames)"
cap light-titlebar-hover
M=$(mark)
xdotool mousemove 700 136; sleep 1
seg_check "$M" traffic-hover-off 6 6 \
  "any(f[2] == 1 and 0 < f[1] <= 4000 for f in frames) and all(f[2] <= 1 for f in frames)"
# Title rename via WM_NAME.
M=$(mark)
xprop -id "$CALC_WID" -set WM_NAME "Calculator Renamed"; sleep 1.2
seg_check "$M" title-change 6 6 \
  "any(f[2] == 1 and 0 < f[1] < 20000 for f in frames) and all(f[2] <= 1 for f in frames)"
cap light-title-renamed
# Mission Deck open (2 windows: backdrop + 2 shadows +
# 2 tiles + 4 pills + add pill = 10 nodes).
M=$(mark)
markhorctl wm mission-control >/dev/null 2>&1; sleep 2.5
xwininfo -root -tree | grep -q "markhor-mission-control" || fail "mission control not open"
seg_check "$M" mc-open 10 10 \
  "any(f[2] >= 8 for f in frames) and any(f[2] == 0 for f in frames)"
cap light-mission-control
# MC tile hover badge: tiles at (646,445) and (974,445),
# 300x200 at 1920x1080.
M=$(mark)
xdotool mousemove 796 545; sleep 1
seg_check "$M" mc-tile-hover 11 11 \
  "any(f[2] == 1 and 0 < f[1] <= 1500 for f in frames) and all(f[2] <= 1 for f in frames)"
cap light-mission-control-hover
M=$(mark)
xdotool mousemove 1124 545; sleep 1
seg_check "$M" mc-tile-hover-move 11 11 \
  "any(f[2] == 1 and 0 < f[1] <= 2000 for f in frames) and all(f[2] <= 1 for f in frames)"
M=$(mark)
xdotool mousemove 960 900; sleep 1
seg_check "$M" mc-tile-hover-off 10 10 \
  "any(f[2] == 0 and 0 < f[1] <= 1500 for f in frames)"
# Space pill hover badge (empty Space 2 pill centre ~882,52).
M=$(mark)
xdotool mousemove 882 52; sleep 1
seg_check "$M" mc-pill-hover 11 11 \
  "any(f[2] == 1 and 0 < f[1] <= 1500 for f in frames) and all(f[2] <= 1 for f in frames)"
xdotool key Escape; sleep 1
# Dock hover label (reused window). Icon centres from the
# root property the Dock publishes ("key<TAB>x<TAB>y" lines).
CENTRES=$(python3 -c "
import re, subprocess
out = subprocess.check_output(['xprop', '-root', '_MARKHOR_DOCK_ICON_CENTERS'], text=True)
pairs = sorted({(int(x), int(y)) for x, y in re.findall(r'\\\\t(\\d+)\\\\t(\\d+)', out)})
print(' '.join(f'{x} {y}' for x, y in pairs))
")
echo "DOCK_CENTRES $CENTRES"
set -- $CENTRES
[ -n "${1:-}" ] && [ -n "${2:-}" ] || fail "no dock icon centres"
ICON_X=$1; ICON_Y=$2
M=$(mark)
xdotool mousemove "$ICON_X" "$ICON_Y"; sleep 1.6
seg_check "$M" dock-label-first 3 3 \
  "any(f[2] == 3 and f[1] > 0 for f in frames)"
cap light-dock-label
# Hide, then re-show the SAME label: reused window, cached
# scene — 0 nodes repainted, present forced to label area.
xdotool mousemove 960 700; sleep 0.8
M=$(mark)
xdotool mousemove "$ICON_X" "$ICON_Y"; sleep 1.6
seg_check "$M" dock-label-reshow 3 3 \
  "any(f[2] == 0 and 0 < f[1] <= 10000 for f in frames) and all(f[2] == 0 for f in frames if f[1] <= 10000)"
xdotool mousemove 960 700; sleep 0.8
# Dark appearance.
printf 'mode = "dark"\n' > "$HOME/.config/markhor/theme.toml"
sleep 3
xdotool mousemove 218 136; sleep 1
cap dark-titlebar-hover
xdotool mousemove 960 900; sleep 0.6
cap dark-desktop
markhorctl wm mission-control >/dev/null 2>&1; sleep 2.5
xwininfo -root -tree | grep -q "markhor-mission-control" || fail "dark mission control not open"
xdotool mousemove 796 545; sleep 1
cap dark-mission-control-hover
xdotool key Escape; sleep 1
xdotool mousemove "$ICON_X" "$ICON_Y"; sleep 1.6
cap dark-dock-label
xdotool mousemove 960 700; sleep 0.5
python3 - <<'PYEOF' || fail "screenshots missing/identical"
import glob, hashlib
files = sorted(glob.glob("docs/screenshots/v0.0.41/*.png"))
assert len(files) == 10, files
hashes = {hashlib.md5(open(f, "rb").read()).hexdigest() for f in files}
assert len(hashes) == 10, "duplicate screenshots"
print("V041_SHOTS_OK", len(files))
PYEOF
echo "V041_PROOF_OK"
