#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# v040-proof.sh — v0.0.40 proof: markhor-settings retained-scene
# migration (sidebar header/rows, content row bands, status,
# focus overlay) + appkit context-menu scene (backdrop/card/
# per-item nodes, as panel dropdowns in v0.0.39).
# Real comp-on session under Xvfb at 1920x1080; captures
# docs/screenshots/v0.0.40/ (light + dark).
# MARKHOR_SCENE_STATS segment assertions (Settings frames are the
# >=25-node ones; context-menu frames are the 4-node ones —
# backdrop + card + 2 items):
#  - sidebar selection: content bands + 2 rows repaint, the
#    rest of the ~40-node surface stays cached.
#  - re-click selected row: unchanged frame 0 painted/0 px.
#  - sidebar scroll: <=6 nodes repaint (entering/clipped edge
#    rows; interior rows move cached rasters).
#  - DND toggle flip: <=4 nodes (bands intersecting the row
#    strip + status), presented well under the window, and
#    notify.toml really flips.
#  - search typing: header + filtered rows only, content
#    bands cached.
#  - context-menu settled hover: 2 of 4 nodes repaint (the
#    two affected item rows), small presented area.
# Cleanup is PID-scoped only (no name-based pkill).
set -e
cd "$(dirname "$0")/.."
export PATH="$HOME/.cargo/bin:$PATH"
export CARGO_BUILD_JOBS=2 LIBRARY_PATH="$PWD/tools/lib"
export TMPDIR="$PWD/target/tmp-build"; mkdir -p "$TMPDIR"
cargo build 2>/dev/null
cargo build --examples 2>/dev/null || true
export PATH="$PWD/target/debug:$PWD/assets/terminal:$PATH"
OUT=docs/screenshots/v0.0.40
mkdir -p "$OUT"; rm -f "$OUT"/*.png
. "$(dirname "$0")/proof-common.sh"
fail() {
    echo "V040_FAIL: $1"
    tail -20 "$TMPDIR/session.log" 2>/dev/null || true
    tail -20 "$TMPDIR/settings.log" 2>/dev/null || true
    exit 1
}
W=1920; H=1080
export HOME="$PWD/target/v040-home-$RUN_ID"
export TMPDIR="$PWD/target/v040-tmp-$RUN_ID"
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
    kill_pid "${SETTINGS_PID:-}"
    if [ -n "${SESSION_PID:-}" ]; then
        for p in $(pgrep -P "$SESSION_PID" 2>/dev/null || true); do kill_pid "$p"; done
        kill_pid "$SESSION_PID"
    fi
    kill_pid "${DBUS_PID:-}"; kill_pid "${_XV:-}"
    if [ -z "${V040_KEEP:-}" ]; then
        rm -rf "$LOCKDIR" "$HOME" "$TMPDIR" 2>/dev/null || true
    else
        echo "V040_KEEP tmp=$TMPDIR home=$HOME"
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
markhor-settings --page appearance >"$TMPDIR/settings.log" 2>&1 &
SETTINGS_PID=$!
sleep 3
grep -q SETTINGS_READY "$TMPDIR/settings.log" || fail "settings did not start"
WID=$(xdotool search --onlyvisible --name "System Settings" | head -1)
[ -n "$WID" ] || fail "settings window not found"
eval "$(xdotool getwindowgeometry --shell "$WID")"
# xdotool reports the framed position: client origin is one
# titlebar (28px token) above the reported Y (proved live:
# unadjusted clicks landed one row low).
Y=$((Y - 28))
echo "SETTINGS_GEOM x=$X y=$Y w=$WIDTH h=$HEIGHT"
# rel <x> <y> [button]: click at window-relative coords.
rel() { xdotool mousemove $(($X + $1)) $(($Y + $2)) click ${3:-1}; }
cap light-settings-appearance
# Selection: Appearance -> Wallpaper (sidebar row index 2).
M=$(mark)
rel 110 150; sleep 1.5
seg_check "$M" select 25 99 \
  "any(0 < f[2] <= f[3] - 8 for f in frames) and sum(f[1] for f in frames) < 800*620"
cap light-settings-wallpaper
# Re-click the selected row: unchanged frame presents 0.
M=$(mark)
rel 110 150; sleep 1
seg_check "$M" reselect-unchanged 25 99 \
  "any(f[2] == 0 and f[1] == 0 for f in frames)"
# Sidebar scroll down 3 steps (60px each in markhor-settings).
M=$(mark)
xdotool mousemove $(($X + 110)) $(($Y + 300))
i=0; while [ $i -lt 3 ]; do xdotool click 5; sleep 0.4; i=$((i+1)); done
sleep 1
seg_check "$M" sidebar-scroll 25 99 \
  "any(0 < f[2] <= 6 for f in frames) and all(f[2] <= 8 for f in frames if f[1] > 0)"
cap light-settings-sidebar-scrolled
# Notifications row (index 18, y=620-180=440, centre 450).
rel 110 450; sleep 1.5
cap light-settings-notifications
# Toggle Do Not Disturb (switch rel 556..600 x 64..88).
M=$(mark)
rel 578 76; sleep 1.5
seg_check "$M" toggle-on 25 99 \
  "any(0 < f[2] <= 4 for f in frames) and sum(f[1] for f in frames) < 800*620//4"
grep -Eq "dnd = true" "$HOME/.config/markhor/notify.toml" || fail "dnd did not flip on"
echo "TOGGLE_ON_OK"
cap light-settings-dnd-on
M=$(mark)
rel 578 76; sleep 1.5
seg_check "$M" toggle-off 25 99 \
  "any(0 < f[2] <= 4 for f in frames) and sum(f[1] for f in frames) < 800*620//4"
grep -Eq "dnd = false" "$HOME/.config/markhor/notify.toml" || fail "dnd did not flip off"
echo "TOGGLE_OFF_OK"
# Scroll sidebar home, then search filters it.
xdotool mousemove $(($X + 110)) $(($Y + 300))
i=0; while [ $i -lt 3 ]; do xdotool click 4; sleep 0.3; i=$((i+1)); done
sleep 1
rel 110 56; sleep 0.8
M=$(mark)
xdotool type --delay 120 "sound"; sleep 1.5
seg_check "$M" search-type 10 99 \
  "all(f[2] <= 8 for f in frames if f[1] > 0) and any(f[1] > 0 for f in frames)"
cap light-settings-search
i=0; while [ $i -lt 5 ]; do xdotool key BackSpace; sleep 0.2; i=$((i+1)); done
sleep 1
# Context menu on the Appearance sidebar row (index 1).
rel 110 120 3; sleep 1.5
cap light-context-menu
M=$(mark)
# Card top-left is the click point; item centres +18/+44.
xdotool mousemove $(($X + 170)) $(($Y + 164)); sleep 0.8
xdotool mousemove $(($X + 170)) $(($Y + 138)); sleep 0.8
seg_check "$M" menu-hover 4 4 \
  "any(f[2] == 2 for f in frames) and all(f[2] <= 2 for f in frames) and all(f[1] <= 30000 for f in frames if f[2] > 0)"
xdotool key Escape; sleep 0.8
# Dark appearance.
printf 'mode = "dark"\n' > "$HOME/.config/markhor/theme.toml"
sleep 3
cap dark-settings-notifications
rel 110 120; sleep 1.5
cap dark-settings-appearance
rel 110 120 3; sleep 1.5
cap dark-context-menu
xdotool key Escape; sleep 0.5
python3 - <<'PYEOF' || fail "screenshots missing/identical"
import glob, hashlib
files = sorted(glob.glob("docs/screenshots/v0.0.40/*.png"))
assert len(files) == 10, files
hashes = {hashlib.md5(open(f, "rb").read()).hexdigest() for f in files}
assert len(hashes) == 10, "duplicate screenshots"
print("V040_SHOTS_OK", len(files))
PYEOF
echo "V040_PROOF_OK"
