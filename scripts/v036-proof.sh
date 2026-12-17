#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# v036-proof.sh — v0.0.36 proof: retained scene graph shell.
# Real comp-on session under Xvfb at 1920x1080; captures
# docs/screenshots/v0.0.36/ (light + dark desktop/panel/dock/
# widgets, Moonlight typed, Dock hover label after dwell).
# Asserts MARKHOR_SCENE_STATS shows partial-node frames (a frame
# that painted fewer nodes than the surface has).
# Cleanup is PID-scoped only (no name-based pkill).
set -e
cd "$(dirname "$0")/.."
export PATH="$HOME/.cargo/bin:$PATH"
export CARGO_BUILD_JOBS=2 LIBRARY_PATH="$PWD/tools/lib"
export TMPDIR="$PWD/target/tmp-build"; mkdir -p "$TMPDIR"
cargo build 2>/dev/null
cargo build --examples 2>/dev/null || true
export PATH="$PWD/target/debug:$PWD/assets/terminal:$PATH"
OUT=docs/screenshots/v0.0.36
mkdir -p "$OUT"; rm -f "$OUT"/*.png
. "$(dirname "$0")/proof-common.sh"
fail() {
    echo "V036_FAIL: $1"
    tail -20 "$TMPDIR/session.log" 2>/dev/null || true
    exit 1
}
W=1920; H=1080
export HOME="$PWD/target/v036-home-$RUN_ID"
export TMPDIR="$PWD/target/v036-tmp-$RUN_ID"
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
    if [ -n "${SESSION_PID:-}" ]; then
        for p in $(pgrep -P "$SESSION_PID" 2>/dev/null || true); do kill_pid "$p"; done
        kill_pid "$SESSION_PID"
    fi
    kill_pid "${DBUS_PID:-}"; kill_pid "${_XV:-}"
    rm -rf "$LOCKDIR" "$HOME" "$TMPDIR" 2>/dev/null || true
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
Xvfb $DISP -screen 0 ${W}x${H}x24 >/dev/null 2>&1 &
_XV=$!; sleep 1; export DISPLAY=$DISP
markhor-session >"$SLOG" 2>&1 &
SESSION_PID=$!
i=0; while [ $i -lt 40 ]; do grep -q SESSION_STARTED "$SLOG" 2>/dev/null && break; sleep 0.5; i=$((i+1)); done
grep -q SESSION_STARTED "$SLOG" || fail "session did not start"
sleep 4
cap light-desktop
# Moonlight: open, type, capture settled (scene header+rows).
markhorctl launcher spotlight >/dev/null 2>&1 || true
sleep 1.5
xdotool type --delay 120 "calc"
sleep 1.5
cap light-spotlight
xdotool key Escape; sleep 0.8
# Dock hover: dwell on an icon centre so the label appears.
xprop -root _MARKHOR_DOCK_ICON_CENTERS > "$TMPDIR/centers.txt" 2>/dev/null || true
python3 - "$TMPDIR/centers.txt" > "$TMPDIR/hover.txt" <<'PYEOF'
import re, sys
txt = open(sys.argv[1]).read()
pts = re.findall(r"(\d+)(?:\\t|\s+)(\d+)", txt)
pts = [(x, y) for x, y in pts if int(y) > 800]
assert pts, "no dock icon centres"
x, y = pts[len(pts) // 2]
print(x, y)
PYEOF
read HX HY < "$TMPDIR/hover.txt"
xdotool mousemove "$HX" "$HY"; sleep 2
cap light-dock-hover
xdotool mousemove 960 500; sleep 0.5
# Dark appearance: live theme switch, desktop + spotlight.
printf 'mode = "dark"\n' > "$HOME/.config/markhor/theme.toml"
sleep 3
cap dark-desktop
markhorctl launcher spotlight >/dev/null 2>&1 || true
sleep 1.5
xdotool type --delay 120 "calc"
sleep 1.5
cap dark-spotlight
xdotool key Escape; sleep 0.5
# Scene stats: at least one partial-node frame must exist.
[ -f "$MARKHOR_SCENE_STATS" ] || fail "no scene stats written"
python3 - "$MARKHOR_SCENE_STATS" <<'PYEOF' || fail "no partial-node scene frame"
import sys
partial = 0
total = 0
for line in open(sys.argv[1]):
    parts = line.split()
    if len(parts) != 6:
        continue
    painted, nodes = parts[5].split("/")
    total += 1
    if 0 < int(painted) < int(nodes):
        partial += 1
print(f"SCENE_FRAMES total={total} partial={partial}")
assert total > 0 and partial > 0
PYEOF
python3 - <<'PYEOF' || fail "screenshots missing/identical"
import glob, hashlib
files = sorted(glob.glob("docs/screenshots/v0.0.36/*.png"))
assert len(files) == 5, files
hashes = {hashlib.md5(open(f, "rb").read()).hexdigest() for f in files}
assert len(hashes) == 5, "duplicate screenshots"
print("V036_SHOTS_OK", len(files))
PYEOF
echo "V036_PROOF_OK"
