#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# v039-proof.sh — v0.0.39 proof: markhor-files retained-scene
# migration (band nodes + per-row content nodes).
# Real comp-on session under Xvfb at 1920x1080; captures
# docs/screenshots/v0.0.39/ (light + dark).
# MARKHOR_SCENE_STATS segment assertions (Files window frames are
# the >=10-node ones; window 1100x700 at 300,180, sidebar 190,
# icon cell 128, 6 cols, 60 files):
#  - selection click: <=4 of >=10 nodes repaint (row +
#    toolbar + status), presented well under the window.
#  - re-click same cell: an unchanged frame presents 0 px.
#  - icon-grid scroll: frames repaint <=3 nodes (clipped
#    edge rows + scrollbar; interior rows move cached).
#  - list-view row selection + scroll: same partial bounds.
#  - sidebar divider drag: completes and the wider sidebar
#    is captured; no frame presents more than the window.
# Cleanup is PID-scoped only (no name-based pkill).
set -e
cd "$(dirname "$0")/.."
export PATH="$HOME/.cargo/bin:$PATH"
export CARGO_BUILD_JOBS=2 LIBRARY_PATH="$PWD/tools/lib"
export TMPDIR="$PWD/target/tmp-build"; mkdir -p "$TMPDIR"
cargo build 2>/dev/null
cargo build --examples 2>/dev/null || true
export PATH="$PWD/target/debug:$PWD/assets/terminal:$PATH"
OUT=docs/screenshots/v0.0.39
mkdir -p "$OUT"; rm -f "$OUT"/*.png
. "$(dirname "$0")/proof-common.sh"
fail() {
    echo "V039_FAIL: $1"
    tail -20 "$TMPDIR/session.log" 2>/dev/null || true
    tail -20 "$TMPDIR/files.log" 2>/dev/null || true
    exit 1
}
W=1920; H=1080
export HOME="$PWD/target/v039-home-$RUN_ID"
export TMPDIR="$PWD/target/v039-tmp-$RUN_ID"
rm -rf "$HOME" "$TMPDIR"
mkdir -p "$HOME/.config/markhor" "$HOME/.local/share/applications" \
  "$HOME/Pictures" "$HOME/Documents" "$HOME/Desktop" "$HOME/Downloads" "$TMPDIR"
cp assets/applications/*.desktop "$HOME/.local/share/applications/" 2>/dev/null || true
i=0; while [ $i -lt 60 ]; do
    printf 'report %s\n' "$i" > "$HOME/Documents/report-$(printf '%02d' $i).txt"
    i=$((i+1))
done
printf 'comp_mode = "on"\n' > "$HOME/.config/markhor/wm.toml"
printf 'mode = "light"\n' > "$HOME/.config/markhor/theme.toml"
export MARKHOR_SCENE_STATS="$TMPDIR/scene.log"
export XDG_RUNTIME_DIR="$TMPDIR/run"; mkdir -p "$XDG_RUNTIME_DIR"; chmod 700 "$XDG_RUNTIME_DIR"
eval "$(dbus-daemon --session --fork --print-address=1 --print-pid=1 | awk 'NR==1{print "DBUS_SESSION_BUS_ADDRESS="$1} NR==2{print "DBUS_PID="$1}')"
export DBUS_SESSION_BUS_ADDRESS DBUS_PID
SLOG="$TMPDIR/session.log"
kill_pid() { [ -n "${1:-}" ] && kill "$1" 2>/dev/null || true; }
cleanup() {
    kill_pid "${FILES_PID:-}"
    if [ -n "${SESSION_PID:-}" ]; then
        for p in $(pgrep -P "$SESSION_PID" 2>/dev/null || true); do kill_pid "$p"; done
        kill_pid "$SESSION_PID"
    fi
    kill_pid "${DBUS_PID:-}"; kill_pid "${_XV:-}"
    if [ -z "${V039_KEEP:-}" ]; then
        rm -rf "$LOCKDIR" "$HOME" "$TMPDIR" 2>/dev/null || true
    else
        echo "V039_KEEP tmp=$TMPDIR home=$HOME"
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
# seg_check <from_line> <label> <python expr over frames>
# frames: Files frames only (nodes_total>=10):
# (painted_px, presented_px, nodes_painted, nodes_total)
seg_check() {
    python3 - "$MARKHOR_SCENE_STATS" "$1" "$2" "$3" <<'PYEOF' || fail "scene segment $2"
import sys
path, start, label, expr = sys.argv[1], int(sys.argv[2]), sys.argv[3], sys.argv[4]
frames = []
for i, line in enumerate(open(path)):
    if i < start:
        continue
    p = line.split()
    if len(p) != 6:
        continue
    painted, total = p[5].split("/")
    if int(total) >= 10:
        frames.append((int(p[3]), int(p[4]), int(painted), int(total)))
print(f"SEG {label} frames={len(frames)} presented={sum(f[1] for f in frames)} "
      f"painted={sum(f[2] for f in frames)} detail={frames}")
assert frames, f"{label}: no Files scene frames"
assert eval(expr), f"{label}: {expr} over {frames}"
print(f"SEG_OK {label}")
PYEOF
}
# Panel dropdown frames: 5..9 nodes (bar scene is 3, Files >=12).
seg_check_menu() {
    python3 - "$MARKHOR_SCENE_STATS" "$1" "$2" "$3" <<'PYEOF' || fail "scene segment $2"
import sys
path, start, label, expr = sys.argv[1], int(sys.argv[2]), sys.argv[3], sys.argv[4]
frames = []
for i, line in enumerate(open(path)):
    if i < start:
        continue
    p = line.split()
    if len(p) != 6:
        continue
    painted, total = p[5].split("/")
    if 5 <= int(total) <= 9:
        frames.append((int(p[3]), int(p[4]), int(painted), int(total)))
print(f"SEG {label} frames={len(frames)} presented={sum(f[1] for f in frames)} detail={frames}")
assert frames, f"{label}: no dropdown scene frames"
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
MARKHOR_FILES_GEOMETRY="300,180,1100,700" markhor-files "$HOME/Documents" >"$TMPDIR/files.log" 2>&1 &
FILES_PID=$!
sleep 3
grep -q FILES_READY "$TMPDIR/files.log" || fail "files did not start"
cap light-files-icon
# Selection: first cell centre abs (300+206+60, 180+112+60).
M=$(mark)
xdotool mousemove 566 352 click 1; sleep 1
seg_check "$M" select \
  "any(0 < f[2] <= 4 for f in frames) and sum(f[1] for f in frames) < 1100*700//2"
cap light-files-selected
# Re-click the same cell: unchanged frame presents 0.
M=$(mark)
xdotool click 1; sleep 1
seg_check "$M" reselect-unchanged \
  "any(f[2] == 0 and f[1] == 0 for f in frames)"
# Icon-grid scroll (natural scrolling: button 4 moves down).
M=$(mark)
xdotool mousemove 950 550
i=0; while [ $i -lt 6 ]; do xdotool click 4; sleep 0.15; i=$((i+1)); done
sleep 1.5
seg_check "$M" icon-scroll \
  "any(0 < f[2] <= 3 for f in frames) and all(f[2] <= 4 for f in frames if f[1] > 0)"
cap light-files-scrolled
# Hits still land after scrolling: click a visible cell.
M=$(mark)
xdotool mousemove 700 500 click 1; sleep 1
seg_check "$M" select-after-scroll \
  "any(0 < f[2] <= 5 for f in frames)"
# Sidebar divider drag wider (divider abs x=490), then back.
M=$(mark)
xdotool mousemove 490 550 mousedown 1
xdotool mousemove 520 550; sleep 0.3
xdotool mousemove 550 550; sleep 0.3
xdotool mouseup 1; sleep 1
seg_check "$M" sidebar-resize \
  "all(f[1] <= 1100*700 for f in frames)"
cap light-files-sidebar-wide
xdotool mousemove 550 550 mousedown 1
xdotool mousemove 520 550; sleep 0.3
xdotool mousemove 490 550; sleep 0.3
xdotool mouseup 1; sleep 1
# List view: view switcher List button abs (300+848, 180+22).
xdotool mousemove 1148 202 click 1; sleep 1.5
cap light-files-list
# List row selection (first row abs y=180+112+30+15).
M=$(mark)
xdotool mousemove 800 337 click 1; sleep 1
seg_check "$M" list-select \
  "any(0 < f[2] <= 4 for f in frames) and sum(f[1] for f in frames) < 1100*700//2"
# List scroll.
M=$(mark)
xdotool mousemove 950 550
i=0; while [ $i -lt 6 ]; do xdotool click 4; sleep 0.15; i=$((i+1)); done
sleep 1.5
seg_check "$M" list-scroll \
  "any(0 < f[2] <= 3 for f in frames) and all(f[2] <= 4 for f in frames if f[1] > 0)"
cap light-files-list-scrolled
# Back to icon view, scroll home (button 5 under natural).
xdotool mousemove 1064 202 click 1; sleep 1
xdotool mousemove 950 550
i=0; while [ $i -lt 12 ]; do xdotool click 5; sleep 0.1; i=$((i+1)); done
sleep 1.5
# Panel dropdown (v0.0.39 scene): open the File menu, hover
# two items; settled hover repaints <=2 item rows.
xdotool mousemove 90 14 click 1; sleep 1.5
cap light-panel-menu
M=$(mark)
xdotool mousemove 150 50; sleep 0.8
xdotool mousemove 150 76; sleep 0.8
seg_check_menu "$M" menu-hover \
  "any(0 < f[2] <= 2 for f in frames) and all(f[1] <= 30000 for f in frames if f[2] > 0)"
xdotool key Escape; sleep 0.8
# Dark appearance.
printf 'mode = "dark"\n' > "$HOME/.config/markhor/theme.toml"
sleep 3
cap dark-files-icon
xdotool mousemove 1148 202 click 1; sleep 1.5
cap dark-files-list
xdotool mousemove 90 14 click 1; sleep 1.5
cap dark-panel-menu
xdotool key Escape; sleep 0.5
python3 - <<'PYEOF' || fail "screenshots missing/identical"
import glob, hashlib
files = sorted(glob.glob("docs/screenshots/v0.0.39/*.png"))
assert len(files) == 10, files
hashes = {hashlib.md5(open(f, "rb").read()).hexdigest() for f in files}
assert len(hashes) == 10, "duplicate screenshots"
print("V039_SHOTS_OK", len(files))
PYEOF
echo "V039_PROOF_OK"
