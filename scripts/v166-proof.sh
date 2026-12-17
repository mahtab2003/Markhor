#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# v166-proof.sh — v0.0.166 proof. Two v0.0.165
# deferred items: (1) the Reminders dialog was a fixed
# 380x150/168 box whose message ellipsised after 2
# lines (a Delete List confirm carrying a long list
# name truncated); it now sizes to its measured
# title/message/field/buttons, wraps at the window
# cap and grows in height. (2) A sidebar with many
# lists/tags had no scroll (rows past the bottom were
# omitted, unreachable); the lists+tags section now
# scrolls (wheel, draggable gutter thumb, track
# click, Up/Down/Home/End with no field focused,
# creating a list reveals it), header/Add List fixed.
#
# Deterministic gate: GUI under Xvfb 1280x720, seeded
# scratch HOME (14 lists incl. one very long name, 8
# tags), light+dark, default + font_size 17, real
# wheel/drag/track/keyboard scrolling to the bottom
# rows, last-tag click, Add List create+reveal,
# right-click Delete List dialog at 17 and in dark,
# long-name prompt dialog. Captures
# docs/screenshots/v0.0.166/. PID-scoped cleanup.
set -e
cd "$(dirname "$0")/.."
export PATH="$HOME/.cargo/bin:$PWD/target/apt-tools/root/usr/bin:$PATH"
export LD_LIBRARY_PATH="$PWD/target/apt-tools/root/usr/lib/x86_64-linux-gnu${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}"
export CARGO_BUILD_JOBS=2 LIBRARY_PATH="$PWD/tools/lib"
export TMPDIR="$PWD/target/tmp-build"; mkdir -p "$TMPDIR"
cargo build 2>/dev/null
cargo build --examples 2>/dev/null
export PATH="$PWD/target/debug:$PATH"
OUT=docs/screenshots/v0.0.166
mkdir -p "$OUT"; rm -f "$OUT"/*.png "$OUT"/exclusions.json
. "$(dirname "$0")/proof-common.sh"
export HOME="$PWD/target/v166-home-$RUN_ID"
export TMPDIR="$PWD/target/v166-tmp-$RUN_ID"
rm -rf "$HOME" "$TMPDIR"
mkdir -p "$HOME/.config/markhor" "$HOME/.cache/markhor" "$HOME/Desktop" \
  "$HOME/Documents" "$HOME/Downloads" "$HOME/Pictures" "$HOME/Music" \
  "$HOME/.local/share/markhor" "$HOME/.local/share/applications" "$TMPDIR"
printf 'comp_mode = "on"\n' > "$HOME/.config/markhor/wm.toml"
printf 'dnd = true\n' > "$HOME/.config/markhor/notify.toml"
export XDG_RUNTIME_DIR="$TMPDIR/run"; mkdir -p "$XDG_RUNTIME_DIR"; chmod 700 "$XDG_RUNTIME_DIR"
export SDL_AUDIODRIVER=dummy
CFG="$HOME/.config/markhor"

fail() {
    echo "V166_FAIL: $1"
    tail -30 "$TMPDIR/session.log" 2>/dev/null || true
    tail -30 "$TMPDIR/reminders.log" 2>/dev/null || true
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
    if [ -z "${V166_KEEP:-}" ]; then
        rm -rf "$LOCKDIR" "$HOME" "$TMPDIR" 2>/dev/null || true
    else
        echo "V166_KEEP tmp=$TMPDIR home=$HOME"
        rm -rf "$LOCKDIR" 2>/dev/null || true
    fi
}
trap cleanup EXIT

python3 - <<'PYEOF' || fail "seed reminders store"
import datetime, json, os
today = datetime.date.today()
def d(off): return (today + datetime.timedelta(days=off)).isoformat()
long_name = "Quarterly planning and household projects for the whole family"
lists = [{"name": long_name, "colour": "blue"}] + [
    {"name": "List %02d" % i, "colour": c}
    for i, c in enumerate(
        ["orange", "green", "pink", "purple", "teal", "yellow", "red"] * 2, start=2)
][:13]
tags = ["alpha", "bravo", "charlie", "delta", "echo", "foxtrot", "golf", "hotel"]
items = []
for i, tag in enumerate(tags):
    items.append({
        "id": "p166%c" % (97 + i), "title": "Proof166 item %s" % tag,
        "due_date": d(1), "due_time": "09:00", "done": False,
        "notified": True, "list": lists[i % len(lists)]["name"],
        "priority": 0, "flagged": False, "notes": "", "tags": [tag],
        "repeat": None, "expanded": True, "subtasks": []})
home = os.environ["HOME"]
json.dump({"lists": lists, "items": items},
          open(os.path.join(home, ".local/share/markhor/reminders.json"), "w"))
print("V166_SEED_OK items=8 lists=14 tags=8 long_name_chars=%d" % len(long_name))
PYEOF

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
    WID=$(xdotool search --class markhor-reminders | head -1)
    [ -n "$WID" ] || WID=$(xdotool search --name "^Reminders$" | head -1)
    [ -n "$WID" ] || fail "reminders window not found"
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
start_reminders() {
    : > "$TMPDIR/reminders.log"
    markhor-reminders >"$TMPDIR/reminders.log" 2>&1 &
    APP_PID=$!
    wait_log "$TMPDIR/reminders.log" "REMINDERS_READY" "reminders did not start"
    sleep 1
    win_xy
}
# Parse the last REMINDERS_SIDEBAR / REMINDERS_DIALOG /
# REMINDERS_LINES line into shell vars (S_*, D_*, L_*).
log_vars() {
    eval "$(python3 - "$TMPDIR/reminders.log" <<'PYEOF'
import re, sys
last = {}
for l in open(sys.argv[1], errors="replace"):
    for key in ("REMINDERS_SIDEBAR", "REMINDERS_DIALOG", "REMINDERS_LINES"):
        if l.startswith(key + " "):
            last[key] = dict((k, int(v)) for k, v in re.findall(r"(\w+)=(-?\d+)", l))
for key, pre in (("REMINDERS_SIDEBAR", "S"), ("REMINDERS_DIALOG", "D"),
                 ("REMINDERS_LINES", "L")):
    for k, v in last.get(key, {}).items():
        print("%s_%s=%d" % (pre, k.upper(), v))
PYEOF
)"
}
check_sidebar() { # $1 tag $2 expected offset (-1 = max)
    log_vars
    python3 - "$1" "$2" "$S_LISTS" "$S_TAGS" "$S_TOP" "$S_VIEW_H" \
        "$S_CONTENT_H" "$S_MAX_OFF" "$S_OFFSET" "$S_THUMB_Y" "$S_THUMB_H" <<'PYEOF' || fail "sidebar geometry ($1)"
import sys
tag, want = sys.argv[1], int(sys.argv[2])
lists, tags, top, view, content, max_off, off, ty, th = (
    int(sys.argv[i]) for i in range(3, 12))
assert lists >= 14 and tags == 8, (lists, tags)
assert content > view and max_off == content - view, (content, view, max_off)
assert 0 <= off <= max_off, off
if want >= 0:
    assert off == want, (off, want)
else:
    assert off == max_off, (off, max_off)
# Thumb inside the track, at the bottom when scrolled
# to the end (last rows reachable), at top at offset 0.
assert top <= ty and ty + th <= top + view, (ty, th, top, view)
if off == max_off:
    assert ty + th == top + view, (ty, th)
if off == 0:
    assert ty == top, ty
print("GUI_REMINDERS_SIDEBAR_OK %s lists=%d tags=%d view_h=%d content_h=%d "
      "max_off=%d offset=%d thumb=%d+%d" % (tag, lists, tags, view, content,
                                            max_off, off, ty, th))
PYEOF
}
check_dialog() { # $1 tag
    log_vars
    python3 - "$1" "$WW" "$WH" "$D_DW" "$D_DH" "$D_DX" "$D_DY" "$D_INNER" \
        "$D_MSG_W" "$D_MSG_LINES" "$D_MSG_MAX_LINES" "$D_CANCEL_X" \
        "$D_CANCEL_W" "$D_OK_X" "$D_OK_W" "$D_BUTTONS_Y" <<'PYEOF' || fail "dialog geometry ($1)"
import sys
tag = sys.argv[1]
ww, wh, dw, dh, dx, dy, inner, msg_w, lines, max_lines = (
    int(sys.argv[i]) for i in range(2, 12))
cx, cw, ox, ow, by = (int(sys.argv[i]) for i in range(12, 17))
# Sized to the message: wider than the old fixed 380,
# message fits whole (no ellipsis cap), inside window.
assert dw > 380, dw
assert max_lines == 0, max_lines
assert msg_w <= inner or lines > 1, (msg_w, inner, lines)
assert dx >= 8 and dy >= 8 and dx + dw <= ww - 8 and dy + dh <= wh - 8, (
    dx, dy, dw, dh, ww, wh)
# Buttons fit whole inside the content inset.
assert cx >= 20 and ox + ow == dw - 20 and cx + cw < ox, (cx, cw, ox, ow, dw)
assert by + 26 < dh, (by, dh)
print("GUI_REMINDERS_DIALOG_OK %s dw=%d dh=%d inner=%d msg_w=%d lines=%d "
      "cancel=%d+%d ok=%d+%d" % (tag, dw, dh, inner, msg_w, lines, cx, cw, ox, ow))
PYEOF
}
wheel_sidebar() { # $1 button $2 notches
    i=0
    while [ $i -lt "$2" ]; do
        xdotool mousemove $(($WX + 100)) $(($WY + 400)) click "$1"
        sleep 0.3; i=$((i + 1))
    done
    sleep 1
}
delete_dialog() { # right-click long list row 0, Delete List
    xdotool windowactivate --sync "$WID" 2>/dev/null || true
    xdotool mousemove $(($WX + 100)) $(($WY + 330)) click 3
    sleep 1
    grep -q "REMINDERS_MENU_LIST" "$TMPDIR/reminders.log" \
        || fail "list menu did not open"
    # Menu card top-left is the click point; Delete List
    # row centre is +79 (pad 5 + 26 + 26 + sep 9 + 13).
    xdotool mousemove $(($WX + 140)) $(($WY + 409)) click 1
    sleep 1
    grep -q "REMINDERS_DIALOG dlg kind=list:delete" "$TMPDIR/reminders.log" \
        || fail "delete dialog did not open"
}
cancel_dialog() {
    log_vars
    click_rel $((D_DX + D_CANCEL_X + D_CANCEL_W / 2)) $((D_DY + D_BUTTONS_Y + 13)) 1
    grep -q "Quarterly planning" "$HOME/.local/share/markhor/reminders.json" \
        || fail "cancel deleted the long list"
    echo "GUI_REMINDERS_DIALOG_CANCEL_OK list_kept=1"
}

# Light, default text: sidebar overflow + scrolling.
rm -f "$CFG/metrics.toml"
start_session light
start_reminders
check_sidebar light-top 0
shot light-sidebar-top.png
wheel_sidebar 5 8
grep -q "REMINDERS_SIDE_SCROLL" "$TMPDIR/reminders.log" || fail "wheel did not scroll sidebar"
check_sidebar light-bottom -1
shot light-sidebar-scrolled.png
# Last tag row (hotel) is now reachable: its row bottom
# is the content bottom, centred 18 px above the
# viewport bottom.
log_vars
click_rel 100 $((S_TOP + S_VIEW_H - 18)) 1
shot light-sidebar-last-tag.png
wheel_sidebar 4 8
check_sidebar light-back-top 0
# Thumb drag: grab the thumb, drag down, release.
log_vars
xdotool mousemove $(($WX + S_TRACK_X + 3)) $(($WY + S_THUMB_Y + S_THUMB_H / 2)) mousedown 1
sleep 0.5
xdotool mousemove $(($WX + S_TRACK_X + 3)) $(($WY + S_TOP + S_VIEW_H / 2))
sleep 0.5
xdotool mouseup 1
sleep 1
grep -q "REMINDERS_SIDE_SB_DRAG_END" "$TMPDIR/reminders.log" || fail "thumb drag did not end"
log_vars
[ "$S_OFFSET" -gt 0 ] || fail "thumb drag did not scroll (offset=$S_OFFSET)"
echo "GUI_REMINDERS_SIDE_DRAG_OK offset=$S_OFFSET max=$S_MAX_OFF"
shot light-sidebar-drag.png
# Track click above the thumb pages back up.
click_rel $((S_TRACK_X + 3)) $((S_TOP + 4)) 1
grep -q "REMINDERS_SIDE_SB_TRACK" "$TMPDIR/reminders.log" || fail "track click did not page"
log_vars
echo "GUI_REMINDERS_SIDE_TRACK_OK offset=$S_OFFSET max=$S_MAX_OFF"
# Keyboard: Down scrolls one pitch, End to bottom,
# Home back to top (no field focused).
xdotool windowactivate --sync "$WID" 2>/dev/null || true
click_rel 100 100 1
xdotool key Home; sleep 1
check_sidebar light-key-home-first 0
xdotool key Down; sleep 1
check_sidebar light-key-down "$S_PITCH"
xdotool key End; sleep 1
check_sidebar light-key-end -1
xdotool key Home; sleep 1
check_sidebar light-key-home 0
# Add List create reveals the appended list.
log_vars
click_rel $((L_ADD_LIST_X + L_ADD_LIST_W / 2)) 295 1
grep -q "REMINDERS_DIALOG dlg kind=list:new" "$TMPDIR/reminders.log" \
    || fail "new list dialog did not open"
xdotool type "Proof166 revealed list"; sleep 1
xdotool key Return; sleep 1
grep -q "REMINDERS_LIST_NEW name=Proof166 revealed list" "$TMPDIR/reminders.log" \
    || fail "list create failed"
log_vars
[ "$S_OFFSET" -gt 0 ] || fail "created list not revealed (offset=$S_OFFSET)"
echo "GUI_REMINDERS_SIDE_REVEAL_OK offset=$S_OFFSET max=$S_MAX_OFF lists=$S_LISTS"
shot light-sidebar-revealed.png
stop_app

# Light, font_size 17: long-name delete dialog + prompt.
printf 'font_size = 17.0\n' > "$CFG/metrics.toml"
start_reminders
check_sidebar light-large-top 0
delete_dialog
check_dialog light-large-delete
shot light-dialog-large.png
cancel_dialog
log_vars
click_rel $((L_ADD_LIST_X + L_ADD_LIST_W / 2)) 295 1
sleep 1
xdotool type --delay 40 "A brand new list with a deliberately long name for dialog sizing"
sleep 1
check_dialog light-large-prompt
log_vars
[ "$D_DW" -gt 560 ] || fail "prompt dialog did not size to full field text (dw=$D_DW)"
shot light-dialog-prompt-large.png
xdotool key Escape; sleep 1
stop_app
rm -f "$CFG/metrics.toml"
stop_session

# Dark, default: scrolled sidebar + delete dialog.
start_session dark
start_reminders
wheel_sidebar 5 8
check_sidebar dark-bottom -1
shot dark-sidebar-scrolled.png
wheel_sidebar 4 8
check_sidebar dark-top 0
delete_dialog
check_dialog dark-delete
shot dark-dialog.png
cancel_dialog
stop_app

# Dark, font_size 17: sidebar top with thumb.
printf 'font_size = 17.0\n' > "$CFG/metrics.toml"
start_reminders
check_sidebar dark-large-top 0
shot dark-sidebar-large.png
stop_app
rm -f "$CFG/metrics.toml"
stop_session

python3 - <<'PYEOF' || fail "screenshots missing/identical"
import glob, hashlib
files = sorted(glob.glob("docs/screenshots/v0.0.166/*.png"))
assert len(files) == 10, files
hashes = {hashlib.md5(open(f, "rb").read()).hexdigest() for f in files}
assert len(hashes) == 10, "duplicate screenshots"
print("V166_SHOTS_OK", len(files))
PYEOF
python3 scripts/audit-broken-spaces.py "$OUT" || fail "broken spaces audit"
echo "V166_PROOF_OK"
