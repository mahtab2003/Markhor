#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# v032-proof.sh — v0.0.32 proof:
#  (1) Desktop drop target: real XTest drags from Files onto
#      the desktop background (plain = MOVE into ~/Desktop,
#      Alt = COPY), highlight captured light + dark, plus an
#      external non-Markhor X11 XDND source dropping onto the
#      desktop window (copy + move proposals honoured).
#      Assertions are on-disk outcomes + protocol markers.
#  (2) Photos edit history keyed by file identity: edit,
#      rename+move, history still present, copy finds it via
#      the content alias, undo + revert work at the new path,
#      and a legacy v1 path-keyed store migrates to v2.
# Real comp-on session under Xvfb; captures
# docs/screenshots/v0.0.32/ (light + dark).
# Cleanup is PID-scoped only (no name-based pkill).
set -e
cd "$(dirname "$0")/.."
export PATH="$HOME/.cargo/bin:$PATH"
export CARGO_BUILD_JOBS=2 LIBRARY_PATH="$PWD/tools/lib"
export TMPDIR="$PWD/target/tmp-build"; mkdir -p "$TMPDIR"
cargo build 2>/dev/null
cargo build --examples 2>/dev/null || true
export PATH="$PWD/target/debug:$PWD/assets/terminal:$PATH"
OUT=docs/screenshots/v0.0.32
mkdir -p "$OUT"; rm -f "$OUT"/*.png
. "$(dirname "$0")/proof-common.sh"
fail() {
    echo "V032_FAIL: $1"
    grep -h "XDND\|DESKTOP" "$TMPDIR/session.log" "$TMPDIR/files.log" 2>/dev/null | tail -30 || true
    exit 1
}
W=1920; H=1080
export HOME="$PWD/target/v032-home-$RUN_ID"
export TMPDIR="$PWD/target/v032-tmp-$RUN_ID"
rm -rf "$HOME" "$TMPDIR"
mkdir -p "$HOME/.config/markhor" "$HOME/.local/share/applications" \
  "$HOME/.local/share/markhor" "$HOME/.cache/markhor" \
  "$HOME/Pictures/Moved" "$HOME/Documents" "$HOME/Desktop" \
  "$HOME/Downloads" "$HOME/ext" "$TMPDIR"
cp assets/applications/*.desktop "$HOME/.local/share/applications/" 2>/dev/null || true
printf 'comp_mode = "on"\n' > "$HOME/.config/markhor/wm.toml"
printf 'mode = "light"\n' > "$HOME/.config/markhor/theme.toml"
printf 'move me to the desktop\n' > "$HOME/Documents/a-move.txt"
printf 'copy me to the desktop\n' > "$HOME/Documents/b-copy.txt"
printf 'dark move\n' > "$HOME/Documents/c-dark.txt"
printf 'from an external app\n' > "$HOME/ext/external.txt"
printf 'external move proposal\n' > "$HOME/ext/external-move.txt"
python3 - "$HOME" <<'PYEOF'
import os, sys
from PIL import Image, ImageDraw
home = sys.argv[1]
img = Image.new("RGB", (400, 300), (40, 140, 200))
d = ImageDraw.Draw(img)
d.rectangle([0, 0, 200, 150], fill=(200, 60, 60))
d.rectangle([200, 150, 400, 300], fill=(60, 200, 90))
img.save(os.path.join(home, "Pictures", "Harbour.png"))
img.save(os.path.join(home, "Pictures", "Legacy.png"))
PYEOF

# --- (2) Photos history identity (CLI, real files) ---
# Legacy v1 store keyed by canonical path migrates to v2.
LEGACY_PATH=$(realpath "$HOME/Pictures/Legacy.png")
python3 - "$HOME" "$LEGACY_PATH" <<'PYEOF'
import json, os, sys
home, path = sys.argv[1], sys.argv[2]
store = {"version": 1, "photos": {path: [{"ts": 7, "summary": "Crop 10x10", "snapshot": None}]}}
with open(os.path.join(home, ".local/share/markhor/photos-history.json"), "w") as f:
    json.dump(store, f)
PYEOF
markhor-photos --history "$HOME/Pictures/Legacy.png" > "$TMPDIR/legacy.log" 2>&1
cat "$TMPDIR/legacy.log"
grep -q "entries=1" "$TMPDIR/legacy.log" || fail "legacy history not found"
grep -q '"version": 2' "$HOME/.local/share/markhor/photos-history.json" \
    || fail "legacy store not migrated to v2"
echo "PHOTOS_HISTORY_LEGACY_MIGRATION_OK"

markhor-photos --rotate "$HOME/Pictures/Harbour.png" > "$TMPDIR/rotate.log" 2>&1
grep -q "PHOTOS_ROTATE_OK" "$TMPDIR/rotate.log" || { cat "$TMPDIR/rotate.log"; fail "rotate failed"; }
markhor-photos --info "$HOME/Pictures/Harbour.png" > "$TMPDIR/info1.log" 2>&1
grep -q "width=300 height=400" "$TMPDIR/info1.log" || fail "rotated dims wrong"
# Rename + move: history, undo and revert must follow.
mv "$HOME/Pictures/Harbour.png" "$HOME/Pictures/Moved/Renamed Harbour.png"
markhor-photos --history "$HOME/Pictures/Moved/Renamed Harbour.png" > "$TMPDIR/hist-moved.log" 2>&1
cat "$TMPDIR/hist-moved.log"
grep -q "entries=1" "$TMPDIR/hist-moved.log" || fail "history lost on rename/move"
grep -q "Rotate" "$TMPDIR/hist-moved.log" || fail "history entry summary lost"
# Copy: new inode, same bytes -> content alias finds it.
cp "$HOME/Pictures/Moved/Renamed Harbour.png" "$HOME/Pictures/Harbour Copy.png"
markhor-photos --history "$HOME/Pictures/Harbour Copy.png" > "$TMPDIR/hist-copy.log" 2>&1
grep -q "entries=1" "$TMPDIR/hist-copy.log" || fail "history not found for copy (content alias)"
echo "PHOTOS_HISTORY_IDENTITY_OK"
markhor-photos --undo-edit "$HOME/Pictures/Moved/Renamed Harbour.png" > "$TMPDIR/undo.log" 2>&1
grep -q "PHOTOS_HISTORY_UNDO_OK" "$TMPDIR/undo.log" || { cat "$TMPDIR/undo.log"; fail "undo at moved path failed"; }
markhor-photos --info "$HOME/Pictures/Moved/Renamed Harbour.png" > "$TMPDIR/info2.log" 2>&1
grep -q "width=400 height=300" "$TMPDIR/info2.log" || fail "undo did not restore original dims"
# Revert backup also follows identity (taken pre-rotate at old path).
markhor-photos --revert "$HOME/Pictures/Moved/Renamed Harbour.png" > "$TMPDIR/revert.log" 2>&1
grep -q "PHOTOS_REVERT_OK" "$TMPDIR/revert.log" || { cat "$TMPDIR/revert.log"; fail "revert at moved path failed"; }
echo "PHOTOS_HISTORY_UNDO_REVERT_OK"

export XDG_RUNTIME_DIR="$TMPDIR/run"; mkdir -p "$XDG_RUNTIME_DIR"; chmod 700 "$XDG_RUNTIME_DIR"
eval "$(dbus-daemon --session --fork --print-address=1 --print-pid=1 | awk 'NR==1{print "DBUS_SESSION_BUS_ADDRESS="$1} NR==2{print "DBUS_PID="$1}')"
export DBUS_SESSION_BUS_ADDRESS DBUS_PID
SLOG="$TMPDIR/session.log"; APP_PIDS=""
kill_pid() { [ -n "${1:-}" ] && kill "$1" 2>/dev/null || true; }
cleanup() {
    for p in $APP_PIDS; do kill_pid "$p"; done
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
wait_file() {
    i=0
    while [ $i -lt 40 ]; do
        [ -e "$1" ] && return 0
        sleep 0.5; i=$((i + 1))
    done
    fail "file never appeared: $1"
}

Xvfb $DISP -screen 0 ${W}x${H}x24 >/dev/null 2>&1 &
_XV=$!; sleep 1; export DISPLAY=$DISP
markhor-session >"$SLOG" 2>&1 &
SESSION_PID=$!
i=0; while [ $i -lt 40 ]; do grep -q SESSION_STARTED "$SLOG" 2>/dev/null && break; sleep 0.5; i=$((i+1)); done
grep -q SESSION_STARTED "$SLOG" || { tail -20 "$SLOG"; fail "session did not start"; }
sleep 3
i=0; while [ $i -lt 40 ]; do grep -q "DESKTOP_DROP_READY" "$SLOG" 2>/dev/null && break; sleep 0.5; i=$((i+1)); done
grep -q "DESKTOP_DROP_READY" "$SLOG" || fail "desktop drop target not ready"
# Plain xprop may print the value 5 as the atom name BITMAP
# (the property type is ATOM); either form proves version 5.
xprop -root _MARKHOR_DESKTOP_WINDOW > "$TMPDIR/desktopwin.txt" 2>&1; cat "$TMPDIR/desktopwin.txt"
DESKTOP_WIN=$(grep -o "[0-9][0-9]*$" "$TMPDIR/desktopwin.txt" | head -1)
[ -n "$DESKTOP_WIN" ] || fail "no _MARKHOR_DESKTOP_WINDOW published"
xprop -id "$DESKTOP_WIN" XdndAware > "$TMPDIR/xdndaware.txt" 2>&1; cat "$TMPDIR/xdndaware.txt"
grep -qE "= (5|BITMAP)" "$TMPDIR/xdndaware.txt" || fail "desktop window not XdndAware"
echo "DESKTOP_DROP_READY_OK"

# --- (1) Files drags onto the desktop ---
MARKHOR_FILES_GEOMETRY=240,90,1200,760 markhor-files "$HOME/Documents" \
    >"$TMPDIR/files.log" 2>&1 &
APP_PIDS="$APP_PIDS $!"
sleep 3
cap light-files-before
# Entry centres (geometry 240,90): first cell 510,300, second 638,300.
# Desktop drop point 1650,700 is right of the Files window,
# below the widgets, clear of the Dock's transparent band.
drag_to_desktop() { # x1 y1 shot [modifier]
    xdotool mousemove "$1" "$2"; sleep 0.5
    xdotool mousedown 1; sleep 0.5
    [ -n "${4:-}" ] && xdotool keydown "$4"
    xdotool mousemove 1000 500; sleep 0.6
    xdotool mousemove 1650 700; sleep 0.9
    cap "$3"
    xdotool mouseup 1; sleep 0.4
    [ -n "${4:-}" ] && xdotool keyup "$4"
    sleep 1
}
# Plain drag = move.
drag_to_desktop 510 300 light-desktop-drop-move
wait_file "$HOME/Desktop/a-move.txt"
[ ! -e "$HOME/Documents/a-move.txt" ] || fail "plain desktop drag did not move (source remains)"
grep -q "DESKTOP_XDND_POSITION accept=true action=move" "$SLOG" \
    || fail "desktop hover did not negotiate move"
grep -q "DESKTOP_DROP_HIGHLIGHT action=move" "$SLOG" || fail "move highlight not shown"
echo "DESKTOP_DROP_MOVE_OK"
# Alt drag = copy (b-copy is now the first cell).
drag_to_desktop 510 300 light-desktop-drop-copy alt
wait_file "$HOME/Desktop/b-copy.txt"
[ -e "$HOME/Documents/b-copy.txt" ] || fail "Alt desktop drag removed the source (not a copy)"
grep -q "DESKTOP_XDND_POSITION accept=true action=copy" "$SLOG" \
    || fail "desktop hover did not negotiate copy under Alt"
echo "DESKTOP_DROP_ALT_COPY_OK"
xdotool mousemove 1650 700; sleep 0.8
cap light-desktop-after

# External X11 source -> root window (desktop).
ROOT_DEC=$DESKTOP_WIN
python3 scripts/xdnd-external-source.py "$ROOT_DEC" "$HOME/ext/external.txt" copy 1650 700 \
    >"$TMPDIR/external.log" 2>&1 || { cat "$TMPDIR/external.log"; fail "external XDND copy to desktop failed"; }
cat "$TMPDIR/external.log"
wait_file "$HOME/Desktop/external.txt"
[ -e "$HOME/ext/external.txt" ] || fail "external copy removed the source"
echo "DESKTOP_DROP_EXTERNAL_COPY_OK"
python3 scripts/xdnd-external-source.py "$ROOT_DEC" "$HOME/ext/external-move.txt" move 1650 700 \
    >"$TMPDIR/external-move.log" 2>&1 || { cat "$TMPDIR/external-move.log"; fail "external XDND move to desktop failed"; }
cat "$TMPDIR/external-move.log"
grep -q "EXTERNAL_XDND_OK action=move" "$TMPDIR/external-move.log" \
    || fail "external move not reported as move"
wait_file "$HOME/Desktop/external-move.txt"
# The external source script is not a file manager: deleting
# the original after a reported move is the source's job
# (XDND convention), so the source file remains here by design.
echo "DESKTOP_DROP_EXTERNAL_MOVE_OK"
grep -q "DESKTOP_XDND_FINISHED success=true action=move" "$SLOG" \
    || fail "no successful move finish in session log"
sleep 2

# Dark pass: highlight + move in dark mode (c-dark is the
# second cell now: b-copy, c-dark remain in Documents).
printf 'mode = "dark"\n' > "$HOME/.config/markhor/theme.toml"; sleep 3
drag_to_desktop 638 300 dark-desktop-drop-move
wait_file "$HOME/Desktop/c-dark.txt"
[ ! -e "$HOME/Documents/c-dark.txt" ] || fail "dark plain desktop drag did not move"
echo "DESKTOP_DROP_DARK_MOVE_OK"
xdotool mousemove 1650 700; sleep 0.8
cap dark-desktop-after
printf 'mode = "light"\n' > "$HOME/.config/markhor/theme.toml"; sleep 2

ls "$HOME/Desktop"
echo "V032_SHOTS $(ls $OUT/*.png | wc -l)"
python3 - "$OUT" <<'PYEOF' || fail "screenshot distinctness"
import glob, hashlib, sys
files = sorted(glob.glob(sys.argv[1] + "/*.png"))
hashes = [hashlib.md5(open(f,'rb').read()).hexdigest() for f in files]
assert len(files) >= 6, files
assert len(set(hashes)) == len(hashes), "duplicate screenshots"
print(f"SHOTS_DISTINCT_OK n={len(files)}")
PYEOF
echo "V032_PROOF_OK"
