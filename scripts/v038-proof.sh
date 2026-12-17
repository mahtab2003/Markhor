#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# v038-proof.sh — v0.0.38 proof: scene migration of markhor-control,
# markhor-notify (banners + Notice Center) and the Markpad
# grid, plus Moonlight entrance block-diff presents.
# Real comp-on session under Xvfb at 1920x1080; captures
# docs/screenshots/v0.0.38/ (light + dark).
# MARKHOR_SCENE_STATS segment assertions:
#  - Control Hub Focus toggle: a frame painting exactly
#    1 of >=9 nodes, segment presented <= ~2 tile areas.
#  - Markpad search typing: partial-node frame on a
#    >20-node surface, segment presented < half screen.
#  - Notice Center Clear All: only the empty-state
#    node repaints (1/3), damage stays below the header.
#  - At least one unchanged frame presented 0 px.
# Cleanup is PID-scoped only (no name-based pkill).
set -e
cd "$(dirname "$0")/.."
export PATH="$HOME/.cargo/bin:$PATH"
export CARGO_BUILD_JOBS=2 LIBRARY_PATH="$PWD/tools/lib"
export TMPDIR="$PWD/target/tmp-build"; mkdir -p "$TMPDIR"
cargo build 2>/dev/null
cargo build --examples 2>/dev/null || true
export PATH="$PWD/target/debug:$PWD/assets/terminal:$PATH"
OUT=docs/screenshots/v0.0.38
mkdir -p "$OUT"; rm -f "$OUT"/*.png
. "$(dirname "$0")/proof-common.sh"
fail() {
    echo "V038_FAIL: $1"
    tail -20 "$TMPDIR/session.log" 2>/dev/null || true
    exit 1
}
W=1920; H=1080
export HOME="$PWD/target/v038-home-$RUN_ID"
export TMPDIR="$PWD/target/v038-tmp-$RUN_ID"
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
    if [ -z "${V038_KEEP:-}" ]; then
        rm -rf "$LOCKDIR" "$HOME" "$TMPDIR" 2>/dev/null || true
    else
        echo "V038_KEEP tmp=$TMPDIR home=$HOME"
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
# frames: list of (painted_px, presented_px, nodes_painted, nodes_total)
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
    frames.append((int(p[3]), int(p[4]), int(painted), int(total)))
print(f"SEG {label} frames={len(frames)} presented={sum(f[1] for f in frames)} "
      f"detail={frames}")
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
cap light-desktop
# Control Hub: panel button centre x=1743 (clock ~1790..,
# Moonlight 1760..1790, CC 1726..1760 at 1920 wide).
xdotool mousemove 1743 14 click 1; sleep 2
cap light-control
M=$(mark)
# Focus tile centre (row 3 right): toggle on.
xdotool mousemove 1815 236 click 1; sleep 1
seg_check "$M" control-toggle \
  "any(f[2]==1 and f[3]>=9 for f in frames) and sum(f[1] for f in frames if f[3]>=9) <= 30000"
xdotool click 1; sleep 1
xdotool key Escape; sleep 1
# Banners + Notice Center.
notify-send -a Proof "Banner one" "scene migration probe" || fail "notify-send 1"
sleep 1.2; cap light-banner
notify-send -a Proof "Banner two" "second banner in the stack" || fail "notify-send 2"
sleep 1
markhorctl notify center >/dev/null 2>&1 || true
sleep 1.5; cap light-center
M=$(mark)
# Clear All button centre: panel x=1540, button 284..364, y 40..64 abs.
xdotool mousemove 1864 52 click 1; sleep 1
seg_check "$M" center-clear \
  "any(f[2]==1 and f[3]==3 for f in frames) and sum(f[1] for f in frames if f[3]==3) <= 380*978"
cap light-center-cleared
xdotool key Escape; sleep 1
# Markpad grid + search typing.
markhorctl launcher launchpad >/dev/null 2>&1 || true
sleep 2.5; cap light-launchpad
M=$(mark)
xdotool type --delay 150 "cal"; sleep 1.2
seg_check "$M" launchpad-typing \
  "any(f[3]>20 and 0 < f[2] < f[3] for f in frames) and sum(f[1] for f in frames if f[3]>20) < 1920*1080//2"
cap light-launchpad-search
xdotool key Escape; sleep 1
# Moonlight entrance + typing.
markhorctl launcher spotlight >/dev/null 2>&1 || true
sleep 1.5
xdotool type --delay 120 "calc"; sleep 1.2
cap light-spotlight
xdotool key Escape; sleep 0.8
# Dark appearance.
printf 'mode = "dark"\n' > "$HOME/.config/markhor/theme.toml"
sleep 3
cap dark-desktop
xdotool mousemove 1743 14 click 1; sleep 2
cap dark-control
xdotool key Escape; sleep 1
notify-send -a Proof "Dark banner" "dark mode banner probe" || fail "notify-send dark"
sleep 1
markhorctl notify center >/dev/null 2>&1 || true
sleep 1.5; cap dark-center
xdotool key Escape; sleep 1
markhorctl launcher launchpad >/dev/null 2>&1 || true
sleep 2.5; cap dark-launchpad
xdotool key Escape; sleep 0.8
# Unchanged frames present 0 somewhere in the run.
python3 - "$MARKHOR_SCENE_STATS" <<'PYEOF' || fail "no zero-present unchanged frame"
import sys
zero = total = 0
for line in open(sys.argv[1]):
    p = line.split()
    if len(p) != 6:
        continue
    total += 1
    painted, nodes = p[5].split("/")
    if int(p[4]) == 0 and int(painted) == 0 and int(nodes) > 2:
        zero += 1
print(f"SCENE_FRAMES total={total} zero_present={zero}")
assert total > 0 and zero > 0
PYEOF
python3 - <<'PYEOF' || fail "screenshots missing/identical"
import glob, hashlib
files = sorted(glob.glob("docs/screenshots/v0.0.38/*.png"))
assert len(files) == 12, files
hashes = {hashlib.md5(open(f, "rb").read()).hexdigest() for f in files}
assert len(hashes) == 12, "duplicate screenshots"
print("V038_SHOTS_OK", len(files))
PYEOF
echo "V038_PROOF_OK"
