#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# v169-proof.sh — v0.0.169 proof. The Notes folder
# tree painted unbounded and pushed the notes list
# off the sidebar: at client h~572 about nine folders
# put list_top past h-110, so zero notes painted and
# folder rows ran over the New Note row. Now the tree
# scrolls in px inside a capped viewport (wheel,
# draggable gutter thumb, track click,
# PageUp/PageDown — Up/Down/Home/End keep their
# editor/search meaning), creating/selecting a folder
# reveals its row, and the notes list keeps half the
# space below the tree.
#
# Deterministic gate: GUI under Xvfb 1280x720,
# seeded scratch HOME with 14 real folders (a note
# in each, root notes, one trashed note), light+dark,
# default + font_size 17, real wheel/drag/track/
# keyboard scrolling to Recently Deleted, clicking it
# filters, creating a folder that sorts last reveals
# its row. Captures docs/screenshots/v0.0.169/.
# PID-scoped cleanup. Natural scrolling is the
# default token: wheel button 4 moves down,
# button 5 up (the Files/Preview sidebar convention).
set -e
cd "$(dirname "$0")/.."
export PATH="$HOME/.cargo/bin:$PWD/target/apt-tools/root/usr/bin:$PATH"
export LD_LIBRARY_PATH="$PWD/target/apt-tools/root/usr/lib/x86_64-linux-gnu${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}"
export CARGO_BUILD_JOBS=2 LIBRARY_PATH="$PWD/tools/lib"
export TMPDIR="$PWD/target/tmp-build"; mkdir -p "$TMPDIR"
cargo build 2>/dev/null
cargo build --examples 2>/dev/null
export PATH="$PWD/target/debug:$PATH"
OUT=docs/screenshots/v0.0.169
mkdir -p "$OUT"; rm -f "$OUT"/*.png "$OUT"/exclusions.json
. "$(dirname "$0")/proof-common.sh"
export HOME="$PWD/target/v169-home-$RUN_ID"
export TMPDIR="$PWD/target/v169-tmp-$RUN_ID"
rm -rf "$HOME" "$TMPDIR"
mkdir -p "$HOME/.config/markhor" "$HOME/.cache/markhor" "$HOME/Desktop" \
  "$HOME/Documents" "$HOME/Downloads" "$HOME/Pictures" "$HOME/Music" \
  "$HOME/.local/share/markhor" "$HOME/.local/share/applications" "$TMPDIR"
printf 'comp_mode = "on"\n' > "$HOME/.config/markhor/wm.toml"
printf 'dnd = true\n' > "$HOME/.config/markhor/notify.toml"
export XDG_RUNTIME_DIR="$TMPDIR/run"; mkdir -p "$XDG_RUNTIME_DIR"; chmod 700 "$XDG_RUNTIME_DIR"
export SDL_AUDIODRIVER=dummy
CFG="$HOME/.config/markhor"
NOTES="$HOME/.local/share/markhor/notes"

fail() {
    echo "V169_FAIL: $1"
    tail -30 "$TMPDIR/session.log" 2>/dev/null || true
    tail -30 "$TMPDIR/notes.log" 2>/dev/null || true
    exit 1
}
kill_pid() { [ -n "${1:-}" ] && kill "$1" 2>/dev/null || true; }
APP_PID=""
stop_app() { kill_pid "$APP_PID"; APP_PID=""; sleep 1; }
cleanup() {
    stop_app
    if [ -n "${SES_PID:-}" ]; then
        for c in $(pgrep -P "$SES_PID" 2>/dev/null || true); do kill_pid "$c"; done
        kill_pid "$SES_PID"
    fi
    sleep 1
    kill_pid "${_XV:-}"; kill_pid "${DBUS_PID:-}"
    if [ -z "${V169_KEEP:-}" ]; then
        rm -rf "$LOCKDIR" "$HOME" "$TMPDIR" 2>/dev/null || true
    else
        echo "V169_KEEP tmp=$TMPDIR home=$HOME"
        rm -rf "$LOCKDIR" 2>/dev/null || true
    fi
}
trap cleanup EXIT

python3 - <<'PYEOF' || fail "seed folders"
import os
notes = os.path.join(os.environ["HOME"], ".local/share/markhor/notes")
os.makedirs(os.path.join(notes, ".trash"))
for i in range(1, 15):
    d = os.path.join(notes, "Folder %02d" % i)
    os.makedirs(d)
    with open(os.path.join(d, "note-%02d.md" % i), "w") as f:
        f.write("Folder %02d note\n\nSeeded note inside folder %02d.\n" % (i, i))
for i in range(1, 9):
    with open(os.path.join(notes, "root-%02d.md" % i), "w") as f:
        f.write("Root note %02d\n\nSeeded root note %02d for the list.\n" % (i, i))
with open(os.path.join(notes, ".trash", "old.md"), "w") as f:
    f.write("Trashed note\n\nSeeded recently-deleted note.\n")
print("seeded 14 folders")
PYEOF
markhor-notes --list | grep -q "NOTES_LIST_OK" || fail "notes store unreadable"
echo "V169_SEED_OK folders=14"

Xvfb $DISP -screen 0 1280x720x24 >/dev/null 2>&1 &
_XV=$!; sleep 1; export DISPLAY=$DISP
eval "$(dbus-daemon --session --fork --print-address=1 --print-pid=1 | awk 'NR==1{print "DBUS_SESSION_BUS_ADDRESS="$1} NR==2{print "DBUS_PID="$1}')"
export DBUS_SESSION_BUS_ADDRESS

start_session() { # $1 mode
    printf 'mode = "%s"\n' "$1" > "$CFG/theme.toml"
    : > "$TMPDIR/session.log"
    markhor-session >"$TMPDIR/session.log" 2>&1 &
    SES_PID=$!
    i=0
    while [ $i -lt 60 ]; do
        grep -q "SESSION_STARTED" "$TMPDIR/session.log" 2>/dev/null && break
        sleep 0.5; i=$((i + 1))
    done
    grep -q "SESSION_STARTED" "$TMPDIR/session.log" || fail "session did not start ($1)"
    sleep 2
}
stop_session() {
    if [ -n "${SES_PID:-}" ]; then
        for c in $(pgrep -P "$SES_PID" 2>/dev/null || true); do kill_pid "$c"; done
        kill_pid "$SES_PID"; SES_PID=""
    fi
    sleep 1
}
win_xy() {
    WID=$(xdotool search --class Markhor-notes | head -1)
    [ -n "$WID" ] || WID=$(xdotool search --class markhor-notes | head -1)
    [ -n "$WID" ] || fail "notes window not found"
    WX=$(xwininfo -id "$WID" | awk '/Absolute upper-left X/ {print $4}')
    WY=$(xwininfo -id "$WID" | awk '/Absolute upper-left Y/ {print $4}')
    WW=$(xwininfo -id "$WID" | awk '/Width:/ {print $2}')
    WH=$(xwininfo -id "$WID" | awk '/Height:/ {print $2}')
}
click_rel() { xdotool mousemove $(($WX + $1)) $(($WY + $2)) click 1; sleep "${3:-1}"; }
shot() { sh scripts/ov-capture.sh "$OUT/$1" 1280 720 || fail "capture $1"; [ -s "$OUT/$1" ] || fail "capture $1 empty"; }
wait_log() {
    i=0
    while [ $i -lt 40 ]; do
        grep -q "$2" "$1" 2>/dev/null && return 0
        sleep 0.5; i=$((i + 1))
    done
    fail "$3"
}
start_notes() {
    : > "$TMPDIR/notes.log"
    MARKHOR_NOTES_GEOMETRY=190,60,900,572 markhor-notes >"$TMPDIR/notes.log" 2>&1 &
    APP_PID=$!
    wait_log "$TMPDIR/notes.log" "NOTES_READY notes=22 folders=14" "notes did not start"
    sleep 1
    win_xy
}
# Parse the last NOTES_FOLDERS line into S_* vars.
log_vars() {
    eval "$(python3 - "$TMPDIR/notes.log" <<'PYEOF'
import re, sys
last = {}
for l in open(sys.argv[1], errors="replace"):
    if l.startswith("NOTES_FOLDERS "):
        last = dict((k, int(v)) for k, v in re.findall(r"(\w+)=(-?\d+)", l))
for k, v in last.items():
    print("S_%s=%d" % (k.upper(), v))
PYEOF
)"
}
check_tree() { # $1 tag $2 expected offset (-1 = max) $3 folders
    log_vars
    python3 - "$1" "$2" "$3" "$S_FOLDERS" "$S_ROWS" "$S_TOP" "$S_VIEW_H" \
        "$S_CONTENT_H" "$S_MAX_OFF" "$S_OFFSET" "$S_THUMB_Y" "$S_THUMB_H" \
        "$S_LIST_TOP" <<'PYEOF' || fail "tree geometry ($1)"
import sys
tag, want, folders = sys.argv[1], int(sys.argv[2]), int(sys.argv[3])
got, rows, top, view, content, max_off, off, ty, th, list_top = (
    int(sys.argv[i]) for i in range(4, 14))
assert got == folders, (got, folders)
assert rows == folders + 2, rows
assert content == rows * 34, content
assert content > view and max_off == content - view, (content, view, max_off)
assert list_top == top + view + 38, (list_top, top, view)
# Notes list stays reachable: at least 3 cards fit
# between list_top and the h-110 foot at h=572.
visible = (572 - 110 - list_top) // 64 + 1
assert visible >= 3, visible
assert 0 <= off <= max_off, off
if want >= 0:
    assert off == want, (off, want)
else:
    assert off == max_off, (off, max_off)
assert top <= ty and ty + th <= top + view, (ty, th, top, view)
if off == max_off:
    assert ty + th == top + view, (ty, th)
if off == 0:
    assert ty == top, ty
print("GUI_NOTES_TREE_OK %s folders=%d view_h=%d content_h=%d "
      "max_off=%d offset=%d list_top=%d visible_notes=%d thumb=%d+%d"
      % (tag, folders, view, content, max_off, off, list_top, visible, ty, th))
PYEOF
}
wheel_tree() { # $1 button $2 notches (natural: 4=down 5=up)
    i=0
    while [ $i -lt "$2" ]; do
        xdotool mousemove $(($WX + 150)) $(($WY + 150)) click "$1"
        sleep 0.3; i=$((i + 1))
    done
    sleep 1
}
click_trash() { # Recently Deleted centre at max offset
    log_vars
    click_rel 150 $((S_TOP + S_VIEW_H - 19)) 1
    check_tree trash-click -1 14
    echo "GUI_NOTES_TRASH_OK"
}

# Light, default text: tree overflow + scrolling,
# notes list still painted below it.
rm -f "$CFG/metrics.toml"
start_session light
start_notes
check_tree light-top 0 14
shot light-folders-top.png
wheel_tree 4 4
grep -q "NOTES_FOLDER_SCROLL" "$TMPDIR/notes.log" || fail "wheel did not scroll tree"
check_tree light-bottom -1 14
shot light-folders-scrolled.png
click_trash
shot light-folders-trash.png
# Wheel back to top, then PageDown/PageUp page the
# tree by one viewport, clamped at both ends.
wheel_tree 5 4
check_tree light-back-top 0 14
xdotool windowactivate --sync "$WID" 2>/dev/null || true
click_rel 600 200 1
xdotool key Next; sleep 1
log_vars; [ "$S_OFFSET" -eq "$S_VIEW_H" ] || fail "PageDown did not page ($S_OFFSET)"
xdotool key Next; sleep 1
xdotool key Next; sleep 1
check_tree light-key-end -1 14
xdotool key Prior; sleep 1
log_vars; [ "$S_OFFSET" -eq $((S_MAX_OFF - S_VIEW_H)) ] || fail "PageUp did not page ($S_OFFSET)"
xdotool key Prior; sleep 1
xdotool key Prior; sleep 1
check_tree light-key-top 0 14
echo "GUI_NOTES_TREE_KEY_OK"
# Thumb drag: grab the thumb, drag down, release.
log_vars
xdotool mousemove $(($WX + S_TRACK_X + 3)) $(($WY + S_THUMB_Y + S_THUMB_H / 2)) mousedown 1
sleep 0.5
xdotool mousemove $(($WX + S_TRACK_X + 3)) $(($WY + S_TOP + S_VIEW_H / 2))
sleep 0.5
xdotool mouseup 1
sleep 1
grep -q "NOTES_FOLDER_SB_DRAG_END" "$TMPDIR/notes.log" || fail "thumb drag did not end"
log_vars
[ "$S_OFFSET" -gt 0 ] || fail "thumb drag did not scroll (offset=$S_OFFSET)"
echo "GUI_NOTES_TREE_DRAG_OK offset=$S_OFFSET max=$S_MAX_OFF"
shot light-folders-drag.png
# Track click above the thumb pages back up.
click_rel $((S_TRACK_X + 3)) $((S_TOP + 4)) 1
grep -q "NOTES_FOLDER_SB_TRACK" "$TMPDIR/notes.log" || fail "track click did not page"
log_vars
echo "GUI_NOTES_TREE_TRACK_OK offset=$S_OFFSET max=$S_MAX_OFF"
# Create a folder that sorts last: its row is
# revealed past the fold.
click_rel 230 62 1
xdotool type "Zzz Archive"; sleep 0.5
xdotool key Return; sleep 1
grep -q "NOTES_FOLDER_NEW name=Zzz Archive" "$TMPDIR/notes.log" \
    || fail "folder create failed"
grep -q "NOTES_FOLDER_REVEAL index=15" "$TMPDIR/notes.log" \
    || fail "create did not reveal the new folder row"
check_tree light-created 371 15
echo "GUI_NOTES_CREATE_REVEAL_OK"
shot light-folders-created.png
stop_app
rm -rf "$NOTES/Zzz Archive"

# Light, font_size 17: overflow + bottom rows.
printf 'font_size = 17.0\n' > "$CFG/metrics.toml"
start_notes
check_tree light-large-top 0 14
shot light-folders-large.png
wheel_tree 4 4
check_tree light-large-bottom -1 14
shot light-folders-large-scrolled.png
stop_app
rm -f "$CFG/metrics.toml"
stop_session

# Dark, default: scrolled tree + Recently Deleted.
start_session dark
start_notes
wheel_tree 4 4
check_tree dark-bottom -1 14
shot dark-folders-scrolled.png
click_trash
shot dark-folders-trash.png
stop_app

# Dark, font_size 17: tree top with thumb.
printf 'font_size = 17.0\n' > "$CFG/metrics.toml"
start_notes
check_tree dark-large-top 0 14
shot dark-folders-large.png
stop_app
rm -f "$CFG/metrics.toml"
stop_session

python3 - <<'PYEOF' || fail "screenshots missing/identical"
import glob, hashlib
files = sorted(glob.glob("docs/screenshots/v0.0.169/*.png"))
assert len(files) == 10, files
hashes = {hashlib.md5(open(f, "rb").read()).hexdigest() for f in files}
assert len(hashes) == 10, "duplicate screenshots"
print("V169_SHOTS_OK", len(files))
PYEOF
python3 scripts/audit-broken-spaces.py "$OUT" || fail "broken spaces audit"
echo "V169_PROOF_OK"
