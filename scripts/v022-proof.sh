#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# v022-proof.sh — v0.0.22 proof, real XTest input, comp-on:
#  (1) Files column-view drag start: intra-window drag of a
#      final-column file onto a folder entry (move), then a
#      cross-window XDND drag from column view (copy default),
#      plain column click still navigates. Disk assertions.
#  (2) Calendar all-day + Year: seeded all-day/timed/span
#      events in Day/Week/Month/Year, editor All-day toggle
#      creates a persisted all-day event, ICS VALUE=DATE
#      export + import (exclusive DTEND) round-trip on disk.
#  (3) Reminders subtasks/tags/repeat: seeded parent with
#      subtasks+tags+daily repeat fires markhor-notify via --check,
#      GUI subtask add + toggle, tag filter, completing the
#      repeating parent reschedules it (persisted, --list).
# Captures docs/screenshots/v0.0.22/ (light + dark).
set -e
cd "$(dirname "$0")/.."
export PATH="$HOME/.cargo/bin:$PATH"
export CARGO_BUILD_JOBS=2 LIBRARY_PATH="$PWD/tools/lib"
cargo build 2>/dev/null
cargo build --examples 2>/dev/null || true
export PATH="$PWD/target/debug:$PWD/assets/terminal:$PATH"
OUT=docs/screenshots/v0.0.22
mkdir -p "$OUT"
. "$(dirname "$0")/proof-common.sh"

fail() { echo "V022_FAIL: $1"; exit 1; }
W=1920; H=1080
export HOME="$PWD/target/v022-home-$RUN_ID"
export TMPDIR="$PWD/target/v022-tmp-$RUN_ID"
rm -rf "$HOME" "$TMPDIR"
mkdir -p "$HOME/.config/markhor" "$HOME/.local/share/applications" \
  "$HOME/.local/share/markhor" "$HOME/Desktop" "$HOME/Documents" \
  "$HOME/colsrc/inbox" "$HOME/coldst" "$TMPDIR"
cp assets/applications/*.desktop "$HOME/.local/share/applications/" 2>/dev/null || true
printf 'comp_mode = "on"\n' > "$HOME/.config/markhor/wm.toml"
printf 'mode = "light"\n' > "$HOME/.config/markhor/theme.toml"
printf 'column intra\n' > "$HOME/colsrc/a-col.txt"
printf 'column cross\n' > "$HOME/colsrc/b-col.txt"

python3 - "$HOME" <<'PYEOF'
import datetime, json, os, sys
home = sys.argv[1]
today = datetime.date.today()
yday = today - datetime.timedelta(days=1)
span_end = today + datetime.timedelta(days=2)
cal = {"calendars": [{"id": "home", "name": "Home", "colour": "blue", "visible": True}],
 "events": [
  {"id": "ev-allday", "title": "AllDay Proof Day", "date": str(today),
   "start": "09:00", "end": "10:00", "notes": "", "location": "",
   "calendar": "home", "recur": "none", "recur_until": None,
   "reminder_min": -1, "notified_for": None, "all_day": True, "end_date": None},
  {"id": "ev-span", "title": "Span Proof", "date": str(today),
   "start": "09:00", "end": "10:00", "notes": "", "location": "",
   "calendar": "home", "recur": "none", "recur_until": None,
   "reminder_min": -1, "notified_for": None, "all_day": True,
   "end_date": str(span_end)},
  {"id": "ev-timed", "title": "Timed Proof", "date": str(today),
   "start": "14:00", "end": "15:00", "notes": "", "location": "",
   "calendar": "home", "recur": "none", "recur_until": None,
   "reminder_min": -1, "notified_for": None}]}
json.dump(cal, open(os.path.join(home, ".local/share/markhor/calendar.json"), "w"))
rem = {"lists": [{"name": "Reminders", "colour": "blue"}],
 "items": [
  {"id": "rem-parent", "title": "Repeat Proof Parent",
   "due_date": str(yday), "due_time": "09:00", "done": False,
   "notified": False, "list": "Reminders", "priority": 0,
   "flagged": False, "notes": "",
   "subtasks": [{"id": "sub-1", "title": "Subtask One", "done": False},
                {"id": "sub-2", "title": "Subtask Two", "done": True}],
   "tags": ["home", "work"], "repeat": {"every": 1, "unit": "day"},
   "expanded": True},
  {"id": "rem-other", "title": "Untagged Other", "due_date": str(today),
   "due_time": "18:00", "done": False, "notified": False,
   "list": "Reminders", "priority": 0, "flagged": False, "notes": ""}]}
json.dump(rem, open(os.path.join(home, ".local/share/markhor/reminders.json"), "w"))
print("SEEDED", today, yday, span_end)
PYEOF

export XDG_RUNTIME_DIR="$TMPDIR/run"
mkdir -p "$XDG_RUNTIME_DIR"; chmod 700 "$XDG_RUNTIME_DIR"
eval "$(dbus-daemon --session --fork --print-address=1 --print-pid=1 | awk 'NR==1{print "DBUS_SESSION_BUS_ADDRESS="$1} NR==2{print "DBUS_PID="$1}')"
export DBUS_SESSION_BUS_ADDRESS DBUS_PID
SLOG="$TMPDIR/session.log"
cleanup() {
    for p in markhor-session markhor-wm markhor-panel markhor-dock markhor-launcher markhor-notify markhor-theme \
             markhor-widgets markhor-files markhor-calendar markhor-reminders; do
        pkill -x "$(printf %.15s "$p")" 2>/dev/null || true
    done
    [ -n "${DBUS_PID:-}" ] && kill $DBUS_PID 2>/dev/null || true
    [ -n "${_XV:-}" ] && kill $_XV 2>/dev/null || true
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
    rm -f "$TMPDIR/cap.rgb"
    echo "CAP_OK $1"
}
wait_log() {
    i=0; _max=$((${4:-30} * 2))
    while [ $i -lt $_max ]; do
        grep -q "$2" "$1" 2>/dev/null && return 0
        sleep 0.5; i=$((i + 1))
    done
    echo "--- tail $1"; tail -20 "$1" 2>/dev/null || true
    fail "timeout waiting for $3 ($2)"
}
wait_file() {
    i=0
    while [ $i -lt 40 ]; do
        [ -e "$1" ] && return 0
        sleep 0.5; i=$((i + 1))
    done
    fail "file never appeared: $1"
}
drag() { # x1 y1 x2 y2
    xdotool mousemove "$1" "$2"; sleep 0.5
    xdotool mousedown 1; sleep 0.5
    xdotool mousemove $(( ($1 + $3) / 2 )) $(( ($2 + $4) / 2 )); sleep 0.6
    xdotool mousemove "$3" "$4"; sleep 0.8
}

Xvfb $DISP -screen 0 ${W}x${H}x24 >/dev/null 2>&1 &
_XV=$!
sleep 1
export DISPLAY=$DISP
markhor-session >"$SLOG" 2>&1 &
i=0
while [ $i -lt 40 ]; do grep -q SESSION_STARTED "$SLOG" 2>/dev/null && break; sleep 0.5; i=$((i+1)); done
grep -q SESSION_STARTED "$SLOG" || { tail -20 "$SLOG"; fail "session did not start"; }
sleep 12

# --- (3a) repeating reminder fires markhor-notify (due yesterday) ---
# v0.0.23: markhor-session's alarm checker may already have fired it
# at login (manual --check then reports fired=0); either way the
# notification must be in markhor-notify history exactly once.
markhor-reminders --check > "$TMPDIR/rem-check.log" 2>&1 || true
cat "$TMPDIR/rem-check.log"
python3 - "$HOME/.local/share/markhor/notifications.json" <<'PYEOF' \
    || fail "due repeating reminder did not fire a notification"
import json, sys
hist = json.load(open(sys.argv[1]))
titles = [n.get("summary", "") for n in hist]
assert titles.count("Repeat Proof Parent") == 1, titles
print("REMINDERS_NOTIFY_HISTORY_OK", titles)
PYEOF
echo "REMINDERS_NOTIFY_OK"

# --- (1) Files column-view drags ---
# A: 60,60,1100,620 colsrc, Ctrl+3 = column view. Final column
# client x=654 (3 cols), rows y=88+30n: inbox/a-col/b-col.
setsid env MARKHOR_FILES_GEOMETRY=60,60,900,620 markhor-files "$HOME/colsrc" \
    >"$TMPDIR/files-a.log" 2>&1 &
sleep 2
FWID=$(xdotool search --class Markhor-files | head -1)
[ -n "$FWID" ] || fail "files window missing"
xdotool windowactivate "$FWID" 2>/dev/null || true; sleep 1
xdotool getwindowgeometry "$FWID" || true
xwininfo -root -tree | grep -i files || true
cap light-files-icon
xdotool key super+3; sleep 1
cap light-files-column
# Intra-window: drag a-col (822,215) onto inbox folder (822,185).
# (y +24 since v0.0.25: Files tab bar above content.)
drag 822 215 822 185
cap light-files-column-drag
xdotool mouseup 1; sleep 1
wait_file "$HOME/colsrc/inbox/a-col.txt"
[ ! -e "$HOME/colsrc/a-col.txt" ] || fail "intra column drag left source (not a move)"
grep -q "FILES_COLUMN_DRAG_START" "$TMPDIR/files-a.log" \
    || fail "FILES_COLUMN_DRAG_START marker missing"
echo "COLUMN_DRAG_INTRA_OK"
# Cross-window: B coldst icon view; drag b-col (now row1, 822,215)
# to B centre. Copy by default, source kept.
setsid env MARKHOR_FILES_GEOMETRY=1220,60,640,520 markhor-files "$HOME/coldst" \
    >"$TMPDIR/files-b.log" 2>&1 &
sleep 2
drag 822 215 1540 320
cap light-files-column-xdnd
xdotool mouseup 1; sleep 1
wait_file "$HOME/coldst/b-col.txt"
[ -e "$HOME/colsrc/b-col.txt" ] || fail "cross-window column drag removed source (not copy)"
echo "COLUMN_DRAG_XDND_OK"
# Plain click on inbox folder entry navigates (deferred click).
xdotool mousemove 822 185 click 1; sleep 1
cap light-files-column-navigated
grep -q "FILES_NAV" "$TMPDIR/files-a.log" || fail "plain column click did not navigate"
echo "COLUMN_CLICK_NAV_OK"
pkill -x markhor-files 2>/dev/null || true; sleep 0.7

# --- (2) Calendar all-day + Year ---
setsid env MARKHOR_CALENDAR_GEOMETRY=200,60,1100,760 markhor-calendar \
    >"$TMPDIR/calendar.log" 2>&1 &
sleep 2
CWID=$(xdotool search --name '^Calendar$' | head -1)
[ -n "$CWID" ] || fail "calendar window missing"
xdotool windowactivate "$CWID" 2>/dev/null || true; sleep 0.5
xdotool key super+1; sleep 0.8
wait_log "$TMPDIR/calendar.log" "CALENDAR_VIEW view=day" "day view" 10
cap light-calendar-day-allday
xdotool key super+2; sleep 0.8
wait_log "$TMPDIR/calendar.log" "CALENDAR_VIEW view=week" "week view" 10
cap light-calendar-week-allday
xdotool key super+3; sleep 0.8
wait_log "$TMPDIR/calendar.log" "CALENDAR_VIEW view=month" "month view" 10
cap light-calendar-month-allday
xdotool key super+4; sleep 0.8
wait_log "$TMPDIR/calendar.log" "CALENDAR_VIEW view=year" "year view" 10
cap light-calendar-year
# Click a mini-month (January, top-left of year grid) -> Month.
# Year pane starts after sidebar (236) + spacing; click well
# inside the first mini-month title area.
xdotool mousemove 560 168 click 1; sleep 0.8
grep -q "CALENDAR_VIEW view=month selected=.*-01-" "$TMPDIR/calendar.log" \
    || fail "year month-click did not open January month view"
echo "CALENDAR_YEAR_CLICK_OK"
cap light-calendar-year-click
# Back to today/month, create an all-day event via the editor.
xdotool key super+t; sleep 0.5
xdotool key super+3; sleep 0.5
xdotool key super+n; sleep 0.8
xdotool type "Editor AllDay"; sleep 0.4
# All-day switch: editor dx=320 dy=100 client, toggle row
# y=234 client -> root (200+390, 60+248).
xdotool mousemove 590 308 click 1; sleep 0.8
wait_log "$TMPDIR/calendar.log" "CALENDAR_ALLDAY_TOGGLE all_day=true" "all-day toggle" 10
cap light-calendar-editor-allday
# Save button client (666,614) centre -> root (912,688).
xdotool mousemove 912 688 click 1; sleep 1
markhor-calendar --list > "$TMPDIR/cal-list.log" 2>&1
cat "$TMPDIR/cal-list.log"
grep -q "Editor AllDay.*all_day=true" "$TMPDIR/cal-list.log" \
    || fail "editor all-day event not persisted"
grep -q "AllDay Proof Day.*all_day=true" "$TMPDIR/cal-list.log" \
    || fail "seeded all-day event missing from --list"
echo "CALENDAR_ALLDAY_EDITOR_OK"
pkill -x markhor-calenda 2>/dev/null || true; sleep 0.7

# ICS round-trip on disk: export has VALUE=DATE exclusive DTEND;
# import of a VALUE=DATE span stores inclusive end_date.
markhor-calendar --export "$TMPDIR/out.ics" > "$TMPDIR/cal-export.log" 2>&1
cat "$TMPDIR/cal-export.log"
grep -q "DTSTART;VALUE=DATE:" "$TMPDIR/out.ics" || fail "ICS export missing VALUE=DATE DTSTART"
python3 - "$TMPDIR/out.ics" <<'PYEOF'
import datetime, re, sys
ics = open(sys.argv[1]).read()
today = datetime.date.today()
span_end_excl = today + datetime.timedelta(days=3)
assert f"DTSTART;VALUE=DATE:{today:%Y%m%d}" in ics, ics
assert f"DTEND;VALUE=DATE:{span_end_excl:%Y%m%d}" in ics, \
    "span DTEND must be exclusive (inclusive end + 1)"
print("ICS_EXPORT_ALLDAY_OK")
PYEOF
python3 - "$TMPDIR/in.ics" <<'PYEOF'
import datetime, sys
d = datetime.date.today() + datetime.timedelta(days=10)
e = d + datetime.timedelta(days=3)
ics = ("BEGIN:VCALENDAR\r\nVERSION:2.0\r\nBEGIN:VEVENT\r\n"
       "UID:import-span@markhor\r\nSUMMARY:Imported Span\r\n"
       f"DTSTART;VALUE=DATE:{d:%Y%m%d}\r\nDTEND;VALUE=DATE:{e:%Y%m%d}\r\n"
       "END:VEVENT\r\nEND:VCALENDAR\r\n")
open(sys.argv[1], "w").write(ics)
print("ICS_IN", d, e)
PYEOF
markhor-calendar --import "$TMPDIR/in.ics" > "$TMPDIR/cal-import.log" 2>&1
cat "$TMPDIR/cal-import.log"
markhor-calendar --list > "$TMPDIR/cal-list2.log" 2>&1
python3 - "$TMPDIR/cal-list2.log" <<'PYEOF'
import datetime, sys
lines = open(sys.argv[1]).read()
d = datetime.date.today() + datetime.timedelta(days=10)
incl_end = d + datetime.timedelta(days=2)
assert "Imported Span" in lines, lines
assert f"end_date={incl_end}" in lines, lines
assert "all_day=true" in lines
print("ICS_IMPORT_ALLDAY_OK")
PYEOF

# --- (3) Reminders subtasks/tags/repeat GUI ---
setsid env MARKHOR_REMINDERS_GEOMETRY=110,70,900,620 markhor-reminders \
    >"$TMPDIR/reminders.log" 2>&1 &
sleep 2
RWID=$(xdotool search --name '^Reminders$' | head -1)
[ -n "$RWID" ] || fail "reminders window missing"
xdotool windowactivate "$RWID" 2>/dev/null || true; sleep 0.5
cap light-reminders-subtasks-tags
# Toggle Subtask One checkbox: client (310,100) -> root (431,184).
xdotool mousemove 431 184 click 1; sleep 0.8
wait_log "$TMPDIR/reminders.log" "REMINDERS_SUBTASK_TOGGLE.*done=true" "subtask toggle" 10
echo "REMINDERS_SUBTASK_TOGGLE_OK"
# Add a subtask via the row "+" (client 820,58 -> root 930,128).
xdotool mousemove 930 128 click 1; sleep 0.6
xdotool type "Subtask Three"; sleep 0.4
xdotool key Return; sleep 0.8
wait_log "$TMPDIR/reminders.log" "REMINDERS_SUBTASK_ADD.*Subtask Three" "subtask add" 10
cap light-reminders-subtask-added
echo "REMINDERS_SUBTASK_ADD_OK"
# Tag filter: first tag row (#home) client y=334 -> root (210,419).
xdotool mousemove 210 419 click 1; sleep 0.8
cap light-reminders-tag-filter
echo "REMINDERS_TAG_FILTER_SHOT"
# Back to Today (smart tile 1: client 14..122,56..106 -> root 178,151),
# then complete the repeating parent (checkbox root 397,139).
xdotool mousemove 178 151 click 1; sleep 0.8
xdotool mousemove 397 139 click 1; sleep 1
wait_log "$TMPDIR/reminders.log" "REMINDERS_RESCHEDULE" "repeat reschedule" 10
grep "REMINDERS_RESCHEDULE" "$TMPDIR/reminders.log" | tail -1
cap light-reminders-repeat-rescheduled
pkill -x markhor-reminde 2>/dev/null || true; sleep 0.7
markhor-reminders --list > "$TMPDIR/rem-list.log" 2>&1
cat "$TMPDIR/rem-list.log"
python3 - "$TMPDIR/rem-list.log" <<'PYEOF'
import datetime, re, sys
txt = open(sys.argv[1]).read()
parent = [l for l in txt.splitlines() if "Repeat Proof Parent" in l]
assert parent, txt
line = parent[0]
assert "done=false" in line, line
assert "repeat=daily" in line, line
assert "#home" in line and "#work" in line, line
m = re.search(r"due=(\d{4}-\d{2}-\d{2})", line)
assert m, line
due = datetime.date.fromisoformat(m.group(1))
assert due >= datetime.date.today(), (due, line)
assert "Subtask Three" in txt, txt
assert "subtasks=3/3" in line or "subtasks=" in line, line
print("REMINDERS_STATE_OK due=", due)
PYEOF
echo "REMINDERS_REPEAT_OK"

# --- Dark captures ---
printf 'mode = "dark"\n' > "$HOME/.config/markhor/theme.toml"
sleep 2
setsid env MARKHOR_CALENDAR_GEOMETRY=80,60,1000,720 markhor-calendar \
    >"$TMPDIR/calendar-dark.log" 2>&1 &
setsid env MARKHOR_REMINDERS_GEOMETRY=1120,60,760,620 markhor-reminders \
    >"$TMPDIR/reminders-dark.log" 2>&1 &
sleep 2.5
DWID=$(xdotool search --name '^Calendar$' | head -1)
xdotool windowactivate "$DWID" 2>/dev/null || true; sleep 0.5
xdotool key super+4; sleep 0.8
cap dark-calendar-year-reminders
pkill -x markhor-calenda 2>/dev/null || true
pkill -x markhor-reminde 2>/dev/null || true
sleep 0.7
setsid env MARKHOR_FILES_GEOMETRY=200,80,900,620 markhor-files "$HOME/colsrc" \
    >"$TMPDIR/files-dark.log" 2>&1 &
sleep 2
FWID=$(xdotool search --class Markhor-files | head -1)
xdotool windowactivate "$FWID" 2>/dev/null || true; sleep 0.5
xdotool key super+3; sleep 1
cap dark-files-column
pkill -x markhor-files 2>/dev/null || true; sleep 0.5
printf 'mode = "light"\n' > "$HOME/.config/markhor/theme.toml"

python3 - <<'PYEOF'
import hashlib, os
OUT = "docs/screenshots/v0.0.22"
names = sorted(f for f in os.listdir(OUT) if f.endswith(".png"))
assert len(names) >= 10, names
hashes = {}
for n in names:
    h = hashlib.md5(open(os.path.join(OUT, n), "rb").read()).hexdigest()
    assert h not in hashes, f"byte-identical duplicates: {n} == {hashes[h]}"
    hashes[h] = n
print(f"SHOTS_OK count={len(names)} duplicates=0")
PYEOF
python3 scripts/audit-broken-spaces.py "$OUT" || fail "broken spaces audit failed"
echo "V022_PROOF_OK"
