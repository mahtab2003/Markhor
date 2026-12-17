#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# v170-proof.sh — v0.0.170 proof. The Calendar
# calendars list painted unbounded from y=82 and the
# New Calendar button followed it: at client h~572
# twelve calendars put New Calendar over the
# Import .ics row and fourteen ran the rows over
# Import/Export and New Event. Now the list scrolls
# in px inside a capped viewport (wheel, draggable
# gutter thumb, track click, PageUp/PageDown —
# Left/Right keep their view-shift meaning), the
# bottom buttons stay fixed and clear, toggling the
# last calendar filters its event, and creating a
# calendar reveals its row.
#
# Deterministic gate: GUI under Xvfb 1280x720,
# seeded scratch HOME with 14 real calendars (an
# event in each today), light+dark, default +
# font_size 17, real wheel/drag/track/keyboard
# scrolling to the last calendar. Captures
# docs/screenshots/v0.0.170/. PID-scoped cleanup.
# Natural scrolling is the default token: wheel
# button 4 moves down, button 5 up (the
# Files/Notes sidebar convention).
set -e
cd "$(dirname "$0")/.."
export PATH="$HOME/.cargo/bin:$PWD/target/apt-tools/root/usr/bin:$PATH"
export LD_LIBRARY_PATH="$PWD/target/apt-tools/root/usr/lib/x86_64-linux-gnu${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}"
export CARGO_BUILD_JOBS=2 LIBRARY_PATH="$PWD/tools/lib"
export TMPDIR="$PWD/target/tmp-build"; mkdir -p "$TMPDIR"
cargo build 2>/dev/null
cargo build --examples 2>/dev/null
export PATH="$PWD/target/debug:$PATH"
OUT=docs/screenshots/v0.0.170
mkdir -p "$OUT"; rm -f "$OUT"/*.png "$OUT"/exclusions.json
. "$(dirname "$0")/proof-common.sh"
export HOME="$PWD/target/v170-home-$RUN_ID"
export TMPDIR="$PWD/target/v170-tmp-$RUN_ID"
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
    echo "V170_FAIL: $1"
    tail -30 "$TMPDIR/session.log" 2>/dev/null || true
    tail -30 "$TMPDIR/calendar.log" 2>/dev/null || true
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
    if [ -z "${V170_KEEP:-}" ]; then
        rm -rf "$LOCKDIR" "$HOME" "$TMPDIR" 2>/dev/null || true
    else
        echo "V170_KEEP tmp=$TMPDIR home=$HOME"
        rm -rf "$LOCKDIR" 2>/dev/null || true
    fi
}
trap cleanup EXIT

seed() {
python3 - <<'PYEOF' || fail "seed calendars"
import datetime, json, os
today = datetime.date.today().isoformat()
colours = ["red", "orange", "yellow", "green",
           "teal", "blue", "purple", "pink"]
cals, events = [], []
for i in range(1, 15):
    cid = "cal-%02d" % i
    cals.append({"id": cid, "name": "Calendar %02d" % i,
                 "colour": colours[(i - 1) % len(colours)],
                 "visible": True})
    events.append({"id": "evt-%02d" % i,
                   "title": "Zulu Event" if i == 14 else "Event %02d" % i,
                   "date": today, "start": "09:00", "end": "10:00",
                   "notes": "", "location": "", "calendar": cid,
                   "recur": "none", "recur_until": None,
                   "reminder_min": -1, "notified_for": "",
                   "all_day": False, "end_date": None})
store = {"calendars": cals, "events": events}
path = os.path.join(os.environ["HOME"],
                    ".local/share/markhor/calendar.json")
with open(path, "w") as f:
    json.dump(store, f)
print("seeded 14 calendars")
PYEOF
}
seed
markhor-calendar --list | grep -q "CALENDAR_LIST events=14" || fail "calendar store unreadable"
echo "V170_SEED_OK calendars=14"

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
    WID=$(xdotool search --class Markhor-calendar | head -1)
    [ -n "$WID" ] || WID=$(xdotool search --class markhor-calendar | head -1)
    [ -n "$WID" ] || fail "calendar window not found"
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
start_calendar() {
    : > "$TMPDIR/calendar.log"
    MARKHOR_CALENDAR_GEOMETRY=190,60,900,572 markhor-calendar >"$TMPDIR/calendar.log" 2>&1 &
    APP_PID=$!
    wait_log "$TMPDIR/calendar.log" "CALENDAR_READY events=14 calendars=14" "calendar did not start"
    sleep 1
    win_xy
}
# Parse the last CALENDAR_CALS line into S_* vars.
log_vars() {
    eval "$(python3 - "$TMPDIR/calendar.log" <<'PYEOF'
import re, sys
last = {}
for l in open(sys.argv[1], errors="replace"):
    if l.startswith("CALENDAR_CALS "):
        last = dict((k, int(v)) for k, v in re.findall(r"(\w+)=(-?\d+)", l))
for k, v in last.items():
    print("S_%s=%d" % (k.upper(), v))
PYEOF
)"
}
check_cals() { # $1 tag $2 expected offset (-1 = max) $3 calendars
    log_vars
    python3 - "$1" "$2" "$3" "$S_CALENDARS" "$S_ROWS" "$S_TOP" "$S_VIEW_H" \
        "$S_CONTENT_H" "$S_MAX_OFF" "$S_OFFSET" "$S_THUMB_Y" "$S_THUMB_H" \
        "$S_NEW_Y" <<'PYEOF' || fail "calendars geometry ($1)"
import sys
tag, want, cals = sys.argv[1], int(sys.argv[2]), int(sys.argv[3])
got, rows, top, view, content, max_off, off, ty, th, new_y = (
    int(sys.argv[i]) for i in range(4, 14))
assert got == cals and rows == cals, (got, rows, cals)
assert content == rows * 32, content
assert (top, view, new_y) == (82, 368, 456), (top, view, new_y)
assert content > view and max_off == content - view, (content, view, max_off)
# New Calendar (456..482) clear of Import (490) at h=572.
assert new_y + 26 <= 572 - 82 - 8, new_y
assert 0 <= off <= max_off, off
if want >= 0:
    assert off == want, (off, want)
else:
    assert off == max_off, (off, max_off)
assert top <= ty and ty + th <= top + view, (ty, th, top, view)
if off == max_off:
    assert ty + th == top + view, (ty, th)
    # Last row bottom exactly at the viewport foot.
    assert (rows - 1) * 32 + 32 - off == view
if off == 0:
    assert ty == top, ty
print("GUI_CALENDAR_CALS_OK %s calendars=%d view_h=%d content_h=%d "
      "max_off=%d offset=%d new_y=%d thumb=%d+%d"
      % (tag, cals, view, content, max_off, off, new_y, ty, th))
PYEOF
}
wheel_cals() { # $1 button $2 notches (natural: 4=down 5=up)
    i=0
    while [ $i -lt "$2" ]; do
        xdotool mousemove $(($WX + 120)) $(($WY + 250)) click "$1"
        sleep 0.3; i=$((i + 1))
    done
    sleep 1
}
click_last_toggle() { # last calendar checkbox at max offset
    log_vars
    click_rel 24 $((S_TOP + S_VIEW_H - 19)) 1
}

# Light, default text: list overflow + scrolling,
# bottom buttons fixed below it.
rm -f "$CFG/metrics.toml"
start_session light
start_calendar
check_cals light-top 0 14
shot light-cals-top.png
wheel_cals 4 2
grep -q "CALENDAR_CALS_SCROLL" "$TMPDIR/calendar.log" || fail "wheel did not scroll list"
check_cals light-bottom -1 14
shot light-cals-scrolled.png
# Toggle the last calendar off: its event filters
# out and the store records visible=false.
click_last_toggle
grep -q "CALENDAR_CAL_TOGGLE id=cal-14 visible=false" "$TMPDIR/calendar.log" \
    || fail "last calendar toggle did not fire"
python3 - <<'PYEOF' || fail "toggle not persisted"
import json, os
store = json.load(open(os.path.join(
    os.environ["HOME"], ".local/share/markhor/calendar.json")))
cal = [c for c in store["calendars"] if c["id"] == "cal-14"][0]
assert cal["visible"] is False, cal
print("GUI_CALENDAR_TOGGLE_PERSIST_OK")
PYEOF
check_cals light-toggled -1 14
shot light-cals-toggled.png
click_last_toggle
grep -q "CALENDAR_CAL_TOGGLE id=cal-14 visible=true" "$TMPDIR/calendar.log" \
    || fail "last calendar toggle-back did not fire"
echo "GUI_CALENDAR_TOGGLE_OK"
# Wheel back to top, then PageDown/PageUp page the
# list by one viewport, clamped at both ends.
wheel_cals 5 2
check_cals light-back-top 0 14
xdotool windowactivate --sync "$WID" 2>/dev/null || true
click_rel 600 200 1
xdotool key Next; sleep 1
check_cals light-key-end -1 14
xdotool key Next; sleep 1
check_cals light-key-clamped -1 14
xdotool key Prior; sleep 1
check_cals light-key-top 0 14
echo "GUI_CALENDAR_CALS_KEY_OK"
# Thumb drag: grab the thumb, drag to mid-viewport.
log_vars
xdotool mousemove $(($WX + S_TRACK_X + 3)) $(($WY + S_THUMB_Y + S_THUMB_H / 2)) mousedown 1
sleep 0.5
xdotool mousemove $(($WX + S_TRACK_X + 3)) $(($WY + S_TOP + S_VIEW_H / 2))
sleep 0.5
xdotool mouseup 1
sleep 1
grep -q "CALENDAR_CALS_SB_DRAG_END" "$TMPDIR/calendar.log" || fail "thumb drag did not end"
log_vars
[ "$S_OFFSET" -gt 0 ] && [ "$S_OFFSET" -lt "$S_MAX_OFF" ] \
    || fail "thumb drag did not scroll mid-list (offset=$S_OFFSET)"
echo "GUI_CALENDAR_CALS_DRAG_OK offset=$S_OFFSET max=$S_MAX_OFF"
shot light-cals-drag.png
# Track click above the thumb pages back up.
click_rel $((S_TRACK_X + 3)) $((S_TOP + 4)) 1
grep -q "CALENDAR_CALS_SB_TRACK" "$TMPDIR/calendar.log" || fail "track click did not page"
check_cals light-track-top 0 14
echo "GUI_CALENDAR_CALS_TRACK_OK"
# Create a calendar: it lands last, past the fold,
# and its row is revealed.
log_vars
click_rel 78 $((S_NEW_Y + 13)) 1
xdotool type "Zzz Archive"; sleep 0.5
xdotool key Return; sleep 1
grep -q "CALENDAR_CAL_NEW name=Zzz Archive" "$TMPDIR/calendar.log" \
    || fail "calendar create failed"
grep -q "CALENDAR_CALS_REVEAL index=14" "$TMPDIR/calendar.log" \
    || fail "create did not reveal the new calendar row"
check_cals light-created -1 15
echo "GUI_CALENDAR_CREATE_REVEAL_OK"
shot light-cals-created.png
stop_app
seed

# Light, font_size 17: overflow + bottom rows.
printf 'font_size = 17.0\n' > "$CFG/metrics.toml"
start_calendar
check_cals light-large-top 0 14
shot light-cals-large.png
wheel_cals 4 2
check_cals light-large-bottom -1 14
shot light-cals-large-scrolled.png
stop_app
rm -f "$CFG/metrics.toml"
stop_session

# Dark, default: scrolled list + last toggle.
start_session dark
start_calendar
wheel_cals 4 2
check_cals dark-bottom -1 14
shot dark-cals-scrolled.png
click_last_toggle
grep -q "CALENDAR_CAL_TOGGLE id=cal-14 visible=false" "$TMPDIR/calendar.log" \
    || fail "dark last calendar toggle did not fire"
shot dark-cals-toggled.png
stop_app
seed

# Dark, font_size 17: list top with thumb.
printf 'font_size = 17.0\n' > "$CFG/metrics.toml"
start_calendar
check_cals dark-large-top 0 14
shot dark-cals-large.png
stop_app
rm -f "$CFG/metrics.toml"
stop_session

python3 - <<'PYEOF' || fail "screenshots missing/identical"
import glob, hashlib
files = sorted(glob.glob("docs/screenshots/v0.0.170/*.png"))
assert len(files) == 10, files
hashes = {hashlib.md5(open(f, "rb").read()).hexdigest() for f in files}
assert len(hashes) == 10, "duplicate screenshots"
print("V170_SHOTS_OK", len(files))
PYEOF
python3 scripts/audit-broken-spaces.py "$OUT" || fail "broken spaces audit"
echo "V170_PROOF_OK"
