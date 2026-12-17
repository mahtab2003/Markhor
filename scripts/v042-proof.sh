#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# v042-proof.sh — v0.0.42 proof: retained-scene migration for
# markhor-lock (7 nodes: backdrop/date/clock/avatar/username/
# password pill/message), markhor-saver (3 nodes: backdrop/date/
# clock), and Files column/gallery (per-column nodes;
# gallery preview/metadata/per-filmstrip-item nodes).
# MARKHOR_SCENE_STATS segment assertions:
#  - saver per-second tick across a minute boundary: the
#    clock node alone repaints (1/3, clock-sized present);
#    unchanged ticks are 0/0.
#  - lock typing/backspace: 1/7 node (the pill), pill-sized
#    present; wrong password: pill+message only and the
#    lock stays up (real PAM rejects); typing again clears
#    the message (2/7). No real password is used or shown.
#  - Files column selection: <=4 nodes (column + toolbar +
#    status), re-click unchanged 0/0; gallery item
#    selection: <=6 nodes (preview/meta/two items/toolbar/
#    status), re-click unchanged 0/0.
# Captures docs/screenshots/v0.0.42/ (light + dark).
# Cleanup is PID-scoped only (no name-based pkill).
set -e
cd "$(dirname "$0")/.."
export PATH="$HOME/.cargo/bin:$PATH"
export CARGO_BUILD_JOBS=2 LIBRARY_PATH="$PWD/tools/lib"
export TMPDIR="$PWD/target/tmp-build"; mkdir -p "$TMPDIR"
cargo build 2>/dev/null
cargo build --examples 2>/dev/null || true
export PATH="$PWD/target/debug:$PWD/assets/terminal:$PATH"
OUT=docs/screenshots/v0.0.42
mkdir -p "$OUT"; rm -f "$OUT"/*.png
. "$(dirname "$0")/proof-common.sh"
fail() {
    echo "V042_FAIL: $1"
    tail -20 "$TMPDIR/session.log" 2>/dev/null || true
    tail -20 "$TMPDIR/lock.log" 2>/dev/null || true
    tail -20 "$TMPDIR/saver.log" 2>/dev/null || true
    tail -20 "$TMPDIR/files.log" 2>/dev/null || true
    exit 1
}
W=1920; H=1080
export HOME="$PWD/target/v042-home-$RUN_ID"
export TMPDIR="$PWD/target/v042-tmp-$RUN_ID"
rm -rf "$HOME" "$TMPDIR"
mkdir -p "$HOME/.config/markhor" "$HOME/.local/share/applications" \
  "$HOME/Pictures" "$HOME/Documents/Projects" "$HOME/Desktop" "$HOME/Downloads" "$TMPDIR"
cp assets/applications/*.desktop "$HOME/.local/share/applications/" 2>/dev/null || true
printf 'alpha\n' > "$HOME/Documents/alpha.txt"
printf 'beta\n' > "$HOME/Documents/beta.txt"
printf 'gamma\n' > "$HOME/Documents/gamma.txt"
printf 'notes\n' > "$HOME/Documents/Projects/notes.txt"
python3 -c "
from PIL import Image
Image.new('RGB', (320, 200), (70, 130, 200)).save('$HOME/Documents/photo.png')
"
printf 'comp_mode = "on"\n' > "$HOME/.config/markhor/wm.toml"
printf 'mode = "light"\n' > "$HOME/.config/markhor/theme.toml"
printf 'require_password = false\n' > "$HOME/.config/markhor/lock.toml"
export MARKHOR_SCENE_STATS="$TMPDIR/scene.log"
: > "$MARKHOR_SCENE_STATS"
export XDG_RUNTIME_DIR="$TMPDIR/run"; mkdir -p "$XDG_RUNTIME_DIR"; chmod 700 "$XDG_RUNTIME_DIR"
eval "$(dbus-daemon --session --fork --print-address=1 --print-pid=1 | awk 'NR==1{print "DBUS_SESSION_BUS_ADDRESS="$1} NR==2{print "DBUS_PID="$1}')"
export DBUS_SESSION_BUS_ADDRESS DBUS_PID
SLOG="$TMPDIR/session.log"
kill_pid() { [ -n "${1:-}" ] && kill "$1" 2>/dev/null || true; }
cleanup() {
    kill_pid "${LOCK_PID:-}"; kill_pid "${SAVER_PID:-}"; kill_pid "${FILES_PID:-}"
    if [ -n "${SESSION_PID:-}" ]; then
        for p in $(pgrep -P "$SESSION_PID" 2>/dev/null || true); do kill_pid "$p"; done
        kill_pid "$SESSION_PID"
    fi
    kill_pid "${DBUS_PID:-}"; kill_pid "${_XV:-}"
    if [ -z "${V042_KEEP:-}" ]; then
        rm -rf "$LOCKDIR" "$HOME" "$TMPDIR" 2>/dev/null || true
    else
        echo "V042_KEEP tmp=$TMPDIR home=$HOME"
        rm -rf "$LOCKDIR" 2>/dev/null || true
    fi
}
trap cleanup EXIT
cap_root() { scrot -o "$OUT/$1.png" || fail "capture $1"; echo "CAP_OK $1"; }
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
# seg_check <from> <label> <pid> <min_total> <max_total> <expr>
seg_check() {
    python3 - "$MARKHOR_SCENE_STATS" "$1" "$2" "$3" "$4" "$5" "$6" <<'PYEOF' || fail "scene segment $2"
import sys
path, start, label, pid = sys.argv[1], int(sys.argv[2]), sys.argv[3], sys.argv[4]
lo, hi, expr = int(sys.argv[5]), int(sys.argv[6]), sys.argv[7]
frames = []
for i, line in enumerate(open(path)):
    if i < start:
        continue
    p = line.split()
    if len(p) != 6 or (pid != "0" and p[1] != pid):
        continue
    painted, total = p[5].split("/")
    if lo <= int(total) <= hi:
        frames.append((int(p[3]), int(p[4]), int(painted), int(total)))
print(f"SEG {label} frames={len(frames)} presented={sum(f[1] for f in frames)} "
      f"painted={sum(f[2] for f in frames)} detail={frames}")
assert frames, f"{label}: no scene frames pid={pid} total in [{lo},{hi}]"
assert eval(expr), f"{label}: {expr} over {frames}"
print(f"SEG_OK {label}")
PYEOF
}
Xvfb $DISP -screen 0 ${W}x${H}x24 >/dev/null 2>&1 &
_XV=$!; sleep 1; export DISPLAY=$DISP

# --- Saver (light): start just before a minute boundary so
# the clock-node tick is exercised for real. ---
while [ "$(date +%S)" -lt 54 ]; do sleep 1; done
SAVER_MIN=$(date +%M)
markhor-saver >"$TMPDIR/saver.log" 2>&1 &
SAVER_PID=$!
sleep 1
grep -q SAVER_READY "$TMPDIR/saver.log" || fail "saver did not start"
M=$(mark)
cap_root light-saver
# Wait past the minute boundary plus two ticks.
while [ "$(date +%M)" = "$SAVER_MIN" ]; do sleep 0.5; done
sleep 2.5
seg_check "$M" saver-clock-tick "$SAVER_PID" 3 3 \
  "any(f[2] == 1 and 0 < f[1] < 40000 for f in frames) and any(f[2] == 0 and f[1] == 0 for f in frames) and all(f[2] <= 1 or f[1] >= 1920*1080 for f in frames)"
xdotool key Escape; sleep 1
kill -0 "$SAVER_PID" 2>/dev/null && fail "saver did not dismiss" || true
SAVER_PID=""

# --- Lock (light): typing, backspace, wrong password. ---
USER=proofuser markhor-lock >"$TMPDIR/lock.log" 2>&1 &
LOCK_PID=$!
sleep 1.5
grep -q LOCK_READY "$TMPDIR/lock.log" || fail "lock did not start"
cap_root light-lock
M=$(mark)
xdotool type "abc"; sleep 1.2
seg_check "$M" lock-typing "$LOCK_PID" 7 7 \
  "any(f[2] == 1 and 0 < f[1] <= 16000 for f in frames) and all(f[2] <= 1 for f in frames)"
cap_root light-lock-typing
M=$(mark)
xdotool key BackSpace; sleep 1
seg_check "$M" lock-backspace "$LOCK_PID" 7 7 \
  "any(f[2] == 1 and 0 < f[1] <= 16000 for f in frames) and all(f[2] <= 1 for f in frames)"
# Wrong password: real PAM must reject and the message
# node appears; the lock stays up.
xdotool key ctrl+u; sleep 0.5
M=$(mark)
xdotool type "wrongpass"; sleep 0.5
xdotool key Return
# PAM failure delay + unix_chkpwd fallback can take a
# while; poll for the pill+message frame (2/7).
i=0; while [ $i -lt 50 ]; do
    grep -q " 2/7$" "$MARKHOR_SCENE_STATS" && break
    sleep 0.5; i=$((i+1))
done
sleep 0.5
kill -0 "$LOCK_PID" 2>/dev/null || fail "wrong password unlocked the lock"
seg_check "$M" lock-wrong-password "$LOCK_PID" 7 7 \
  "any(f[2] == 2 and 0 < f[1] < 30000 for f in frames) and all(f[2] <= 2 for f in frames)"
cap_root light-lock-error
M=$(mark)
xdotool type "y"; sleep 1
seg_check "$M" lock-message-clear "$LOCK_PID" 7 7 \
  "any(f[2] == 2 and 0 < f[1] < 30000 for f in frames) and all(f[2] <= 2 for f in frames)"
kill_pid "$LOCK_PID"; sleep 0.5; LOCK_PID=""

# --- Dark saver + lock captures. ---
printf 'mode = "dark"\n' > "$HOME/.config/markhor/theme.toml"
sleep 0.5
markhor-saver >"$TMPDIR/saver.log" 2>&1 &
SAVER_PID=$!
sleep 1.5
grep -q SAVER_READY "$TMPDIR/saver.log" || fail "dark saver did not start"
cap_root dark-saver
xdotool key Escape; sleep 1
SAVER_PID=""
USER=proofuser markhor-lock >"$TMPDIR/lock.log" 2>&1 &
LOCK_PID=$!
sleep 1.5
grep -q LOCK_READY "$TMPDIR/lock.log" || fail "dark lock did not start"
cap_root dark-lock
kill_pid "$LOCK_PID"; sleep 0.5; LOCK_PID=""

# --- Files column/gallery in a real comp-on session. ---
printf 'mode = "light"\n' > "$HOME/.config/markhor/theme.toml"
markhor-session >"$SLOG" 2>&1 &
SESSION_PID=$!
i=0; while [ $i -lt 40 ]; do grep -q SESSION_STARTED "$SLOG" 2>/dev/null && break; sleep 0.5; i=$((i+1)); done
grep -q SESSION_STARTED "$SLOG" || fail "session did not start"
sleep 4
MARKHOR_FILES_GEOMETRY="300,180,1100,700" markhor-files "$HOME/Documents" >"$TMPDIR/files.log" 2>&1 &
FILES_PID=$!
sleep 3
grep -q FILES_READY "$TMPDIR/files.log" || fail "files did not start"
FWID=$(xdotool search --onlyvisible --name "Files" | head -1)
[ -n "$FWID" ] && xdotool windowactivate "$FWID" 2>/dev/null || true
sleep 0.5
xdotool mousemove 850 500 click 1; sleep 0.5
xdotool key super+3; sleep 1.5
cap light-files-column
# Final column entries: click the second entry row. Final
# column x abs ~954 (3 columns), rows from content top
# abs ~292, 34px pitch.
M=$(mark)
xdotool mousemove 1050 360 click 1; sleep 1
seg_check "$M" files-column-select "$FILES_PID" 5 20 \
  "any(0 < f[2] <= 4 for f in frames) and sum(f[1] for f in frames) < 1100*700//2"
cap light-files-column-selected
M=$(mark)
xdotool click 1; sleep 1
seg_check "$M" files-column-reselect "$FILES_PID" 5 20 \
  "any(f[2] == 0 and f[1] == 0 for f in frames)"
xdotool key super+4; sleep 1.5
cap light-files-gallery
# Filmstrip items at abs y ~180+700-144+58=794; item pitch
# 110 from gx0 abs 506. The column click selected index 2,
# so click the first item to move the selection.
M=$(mark)
xdotool mousemove 558 794 click 1; sleep 1
seg_check "$M" files-gallery-select "$FILES_PID" 5 30 \
  "any(0 < f[2] <= 6 for f in frames) and sum(f[1] for f in frames) < 1100*700"
cap light-files-gallery-selected
M=$(mark)
xdotool click 1; sleep 1
seg_check "$M" files-gallery-reselect "$FILES_PID" 5 30 \
  "any(f[2] == 0 and f[1] == 0 for f in frames)"
# Dark Files column + gallery.
printf 'mode = "dark"\n' > "$HOME/.config/markhor/theme.toml"
sleep 3
cap dark-files-gallery
xdotool key super+3; sleep 1.5
cap dark-files-column
python3 - <<'PYEOF' || fail "screenshots missing/identical"
import glob, hashlib
files = sorted(glob.glob("docs/screenshots/v0.0.42/*.png"))
assert len(files) == 12, files
hashes = {hashlib.md5(open(f, "rb").read()).hexdigest() for f in files}
assert len(hashes) == 12, "duplicate screenshots"
print("V042_SHOTS_OK", len(files))
PYEOF
echo "V042_PROOF_OK"
