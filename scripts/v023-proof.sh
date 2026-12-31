#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# v023-proof.sh — v0.0.23 proof, real XTest input, comp-on:
#  (1) Calendar alarms fire with the app CLOSED: markhor-session's
#      periodic checker (markhor-calendar/markhor-reminders/markhor-clock
#      --check) fires a due event alarm as a real markhor-notify
#      banner + history entry, once (notified_for persisted);
#      a not-yet-due alarm does not fire; ICS VALARM export.
#  (2) Notes nested subfolders: seeded Work/Projects/Deep
#      tree in the sidebar, GUI create subfolder under Work,
#      folder filter, global search finds a nested note,
#      GUI move of a root note into Work/Projects, persisted
#      across restart (--list + screenshot).
#  (3) Calculator unit conversion: Ctrl+U convert mode,
#      1 mi = 1.609344 km, 212 °F = 100 °C (offset), 1 GB in
#      GiB — asserted from CALCULATOR_CONVERT_EVAL markers.
# Captures docs/screenshots/v0.0.23/ (light + dark).
set -e
cd "$(dirname "$0")/.."
export PATH="$HOME/.cargo/bin:$PATH"
export CARGO_BUILD_JOBS=2 LIBRARY_PATH="$PWD/tools/lib"
cargo build 2>/dev/null
cargo build --examples 2>/dev/null || true
export PATH="$PWD/target/debug:$PWD/assets/terminal:$PATH"
OUT=docs/screenshots/v0.0.23
mkdir -p "$OUT"
. "$(dirname "$0")/proof-common.sh"

fail() { echo "V023_FAIL: $1"; exit 1; }
W=1920; H=1080
export HOME="$PWD/target/v023-home-$RUN_ID"
export TMPDIR="$PWD/target/v023-tmp-$RUN_ID"
rm -rf "$HOME" "$TMPDIR"
mkdir -p "$HOME/.config/markhor" "$HOME/.local/share/applications" \
  "$HOME/.local/share/markhor/notes/Personal" \
  "$HOME/.local/share/markhor/notes/Work/Projects/Deep" \
  "$HOME/Desktop" "$HOME/Documents" "$TMPDIR"
cp assets/applications/*.desktop "$HOME/.local/share/applications/" 2>/dev/null || true
printf 'comp_mode = "on"\n' > "$HOME/.config/markhor/wm.toml"
printf 'mode = "light"\n' > "$HOME/.config/markhor/theme.toml"

python3 - "$HOME" <<'PYEOF'
import datetime, json, os, sys
home = sys.argv[1]
now = datetime.datetime.now()
due = now + datetime.timedelta(minutes=10)   # alarm 15m before: fire time passed
later = now + datetime.timedelta(hours=3)    # alarm 15m before: not due
def ev(i, title, start, rem):
    end = start + datetime.timedelta(hours=1)
    return {"id": i, "title": title, "date": str(start.date()),
     "start": start.strftime("%H:%M"), "end": end.strftime("%H:%M"),
     "notes": "", "location": "", "calendar": "home", "recur": "none",
     "recur_until": None, "reminder_min": rem, "notified_for": None}
cal = {"calendars": [{"id": "home", "name": "Home", "colour": "blue", "visible": True}],
 "events": [ev("ev-alarm", "Alarm Proof Event", due, 15),
            ev("ev-later", "Later Proof Event", later, 15)]}
json.dump(cal, open(os.path.join(home, ".local/share/markhor/calendar.json"), "w"))
notes = os.path.join(home, ".local/share/markhor/notes")
seed = {
 "root.md": "# Root Note\nA note at the root.\n",
 "Personal/personal.md": "# Personal Note\nGroceries and such.\n",
 "Work/work.md": "# Work Note\nStandup notes.\n",
 "Work/Projects/idea.md": "# Project Idea\nA quixotic nested idea.\n",
 "Work/Projects/Deep/deep.md": "# Deep Note\nThree levels down.\n",
}
for rel, text in seed.items():
    open(os.path.join(notes, rel), "w").write(text)
print("SEEDED due", due, "later", later)
PYEOF
# Root note newest so it is the first list row.
touch -d '2020-01-01' "$HOME/.local/share/markhor/notes/Personal/personal.md" \
  "$HOME/.local/share/markhor/notes/Work/work.md" \
  "$HOME/.local/share/markhor/notes/Work/Projects/idea.md" \
  "$HOME/.local/share/markhor/notes/Work/Projects/Deep/deep.md"

export XDG_RUNTIME_DIR="$TMPDIR/run"
mkdir -p "$XDG_RUNTIME_DIR"; chmod 700 "$XDG_RUNTIME_DIR"
eval "$(dbus-daemon --session --fork --print-address=1 --print-pid=1 | awk 'NR==1{print "DBUS_SESSION_BUS_ADDRESS="$1} NR==2{print "DBUS_PID="$1}')"
export DBUS_SESSION_BUS_ADDRESS DBUS_PID
SLOG="$TMPDIR/session.log"
cleanup() {
    for p in markhor-session markhor-wm markhor-panel markhor-dock markhor-launcher markhor-notify markhor-theme \
             markhor-widgets markhor-notes markhor-calendar markhor-calculator; do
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

Xvfb $DISP -screen 0 ${W}x${H}x24 >/dev/null 2>&1 &
_XV=$!
sleep 1
export DISPLAY=$DISP
markhor-session >"$SLOG" 2>&1 &
i=0
while [ $i -lt 40 ]; do grep -q SESSION_STARTED "$SLOG" 2>/dev/null && break; sleep 0.5; i=$((i+1)); done
grep -q SESSION_STARTED "$SLOG" || { tail -20 "$SLOG"; fail "session did not start"; }
grep -q "alarm checker armed" "$SLOG" || { tail -20 "$SLOG"; fail "alarm checker not armed"; }
echo "ALARM_CHECKER_ARMED_OK"

# --- (1) due calendar alarm fires with Calendar never opened ---
HIST="$HOME/.local/share/markhor/notifications.json"
# Tight poll: the banner lives 5 s, so capture the moment the
# history entry lands (grep+sleep polling missed it once).
python3 - "$HIST" <<'PYEOF' || fail "due calendar alarm did not fire via session checker (no notify history)"
import sys, time
hist = sys.argv[1]
for _ in range(800):
    try:
        if "Alarm Proof Event" in open(hist).read():
            sys.exit(0)
    except OSError:
        pass
    time.sleep(0.05)
sys.exit(1)
PYEOF
sleep 1
cap light-calendar-alarm-banner
echo "CALENDAR_ALARM_FIRED_OK"
python3 - "$HOME" <<'PYEOF'
import json, os, sys
home = sys.argv[1]
cal = json.load(open(os.path.join(home, ".local/share/markhor/calendar.json")))
evs = {e["id"]: e for e in cal["events"]}
assert evs["ev-alarm"].get("notified_for"), evs["ev-alarm"]
assert not evs["ev-later"].get("notified_for"), evs["ev-later"]
hist = json.load(open(os.path.join(home, ".local/share/markhor/notifications.json")))
titles = [n.get("summary", "") for n in hist]
assert titles.count("Alarm Proof Event") == 1, titles
assert "Later Proof Event" not in titles, titles
print("CALENDAR_ALARM_STATE_OK", titles)
PYEOF
# VALARM round-trip on disk: export carries the 15-minute trigger.
markhor-calendar --export "$TMPDIR/out.ics" > "$TMPDIR/cal-export.log" 2>&1
grep -q "BEGIN:VALARM" "$TMPDIR/out.ics" || fail "ICS export missing VALARM"
grep -q "TRIGGER:-PT15M" "$TMPDIR/out.ics" || fail "ICS export missing TRIGGER:-PT15M"
echo "CALENDAR_VALARM_ICS_OK"
sleep 8

# --- (2) Notes nested subfolders ---
# Window 80,60. Folder rows client y: All 78, Personal 108,
# Work 138, Projects 168, Deep 198, Trash 228 (h 26, step 30).
setsid env MARKHOR_NOTES_GEOMETRY=80,60,1000,720 markhor-notes \
    >"$TMPDIR/notes.log" 2>&1 &
sleep 2.5
NWID=$(xdotool search --name '^Notes$' | head -1)
[ -n "$NWID" ] || fail "notes window missing"
xdotool windowactivate "$NWID" 2>/dev/null || true; sleep 0.5
cap light-notes-subfolder-tree
# Right-click Work row (client 150,151 -> root 230,211),
# menu item 1 "New Subfolder" centre = click + (60,44).
xdotool mousemove 230 211 click 3; sleep 1
wait_log "$TMPDIR/notes.log" "NOTES_MENU_FOLDER name=Work" "folder menu" 10
cap light-notes-folder-menu
xdotool mousemove 290 255 click 1; sleep 1
xdotool type "Archive"; sleep 0.4
xdotool key Return; sleep 1
wait_log "$TMPDIR/notes.log" "NOTES_FOLDER_NEW name=Work/Archive" "subfolder create" 10
[ -d "$HOME/.local/share/markhor/notes/Work/Archive" ] \
    || fail "Work/Archive not created on disk"
echo "NOTES_SUBFOLDER_CREATE_OK"
cap light-notes-subfolder-created
# Filter to Work/Projects (row now: All 78, Personal 108, Work 138,
# Archive 168, Projects 198, Deep 228, Trash 258).
xdotool mousemove 230 289 click 1; sleep 1
cap light-notes-projects-filter
# All Notes, then global search finds the nested idea note.
xdotool mousemove 230 151 click 1; sleep 0.8
xdotool mousemove 230 88 click 1; sleep 0.5
xdotool type "quixotic"; sleep 1
cap light-notes-search-nested
xdotool key ctrl+a; sleep 0.3
xdotool key BackSpace; sleep 0.8
# Move Root Note (first list row; list_top ~326 after 7 folder
# rows: 78+7*30=288, +6+10+22=326; row centre client y ~352
# -> root 412) into Work/Projects via context menu Move to.
xdotool mousemove 230 442 click 3; sleep 1
wait_log "$TMPDIR/notes.log" "NOTES_MENU_NOTE rel=root.md" "note menu" 10
cap light-notes-note-menu
# Hover "Move to" (item 2: click + (60, 5+2*26+13=70)).
xdotool mousemove 290 512; sleep 1.5
cap light-notes-move-submenu
# Submenu items: Personal, Work, Work/Archive, Work/Projects,
# Work/Projects/Deep, Notes (root). Item 3 centre y = submenu
# top (menu y + 5 + 2*26 = 412+57=469) + 5 + 3*26 + 13 = 565.
# Submenu x starts at menu right edge; click well inside it.
xdotool mousemove 560 595 click 1; sleep 1
wait_log "$TMPDIR/notes.log" "NOTES_MOVE rel=root.md to=Work/Projects/root.md" "move note" 10
[ -f "$HOME/.local/share/markhor/notes/Work/Projects/root.md" ] \
    || fail "moved note not on disk in Work/Projects"
[ ! -e "$HOME/.local/share/markhor/notes/root.md" ] \
    || fail "moved note still at root"
echo "NOTES_MOVE_NESTED_OK"
cap light-notes-moved
pkill -x markhor-notes 2>/dev/null || true; sleep 0.7
markhor-notes --list > "$TMPDIR/notes-list.log" 2>&1
cat "$TMPDIR/notes-list.log"
grep -q "^Work/Projects/root.md | Root Note" "$TMPDIR/notes-list.log" \
    || fail "--list missing moved nested note"
grep -q "^Work/Projects/Deep/deep.md | Deep Note" "$TMPDIR/notes-list.log" \
    || fail "--list missing deep nested note"
echo "NOTES_LIST_NESTED_OK"

# --- (3) Calculator unit conversion ---
setsid env MARKHOR_CALCULATOR_GEOMETRY=200,120,700,560 markhor-calculator \
    >"$TMPDIR/calc.log" 2>&1 &
sleep 2.5
KWID=$(xdotool search --name '^Calculator$' | head -1)
[ -n "$KWID" ] || fail "calculator window missing"
xdotool windowactivate "$KWID" 2>/dev/null || true; sleep 0.5
xdotool key ctrl+u; sleep 0.8
wait_log "$TMPDIR/calc.log" "CALCULATOR_CONVERT on=true category=length" "convert on" 10
xdotool type "1"; sleep 0.5
cap light-calculator-convert-length
xdotool key Return; sleep 0.8
wait_log "$TMPDIR/calc.log" "CALCULATOR_CONVERT_EVAL 1 mi = 1.609344 km" "mile conversion" 10
echo "CALC_CONVERT_LENGTH_OK"
# Category menu: button client (24..172,24..56) centre root
# (298,160); Temperature is item 3, centre = click+(40,96).
xdotool mousemove 298 160 click 1; sleep 1
cap light-calculator-category-menu
xdotool mousemove 338 256 click 1; sleep 0.8
wait_log "$TMPDIR/calc.log" "CALCULATOR_CONVERT_CATEGORY category=temperature" "temperature category" 10
xdotool key Escape; sleep 0.3
xdotool type "212"; sleep 0.5
cap light-calculator-convert-temperature
xdotool key Return; sleep 0.8
wait_log "$TMPDIR/calc.log" "CALCULATOR_CONVERT_EVAL 212 °F = 100 °C" "temperature conversion" 10
echo "CALC_CONVERT_TEMPERATURE_OK"
# Data category (item 4): 1 GB -> GiB.
xdotool mousemove 298 160 click 1; sleep 1
xdotool mousemove 338 282 click 1; sleep 0.8
wait_log "$TMPDIR/calc.log" "CALCULATOR_CONVERT_CATEGORY category=data" "data category" 10
xdotool key Escape; sleep 0.3
xdotool type "1"; sleep 0.5
cap light-calculator-convert-data
xdotool key Return; sleep 0.8
wait_log "$TMPDIR/calc.log" "CALCULATOR_CONVERT_EVAL 1 GB = 0.9313" "data conversion" 10
echo "CALC_CONVERT_DATA_OK"
pkill -x markhor-calcula 2>/dev/null || true; sleep 0.7

# --- Dark captures ---
printf 'mode = "dark"\n' > "$HOME/.config/markhor/theme.toml"
sleep 2
setsid env MARKHOR_NOTES_GEOMETRY=80,60,1000,720 markhor-notes \
    >"$TMPDIR/notes-dark.log" 2>&1 &
setsid env MARKHOR_CALCULATOR_GEOMETRY=1150,120,700,560 markhor-calculator \
    >"$TMPDIR/calc-dark.log" 2>&1 &
sleep 2.5
cap dark-notes-calculator-convert
pkill -x markhor-notes 2>/dev/null || true
pkill -x markhor-calcula 2>/dev/null || true
sleep 0.7
setsid env MARKHOR_CALENDAR_GEOMETRY=200,60,1100,760 markhor-calendar \
    >"$TMPDIR/calendar-dark.log" 2>&1 &
sleep 2.5
cap dark-calendar-alarm-event
pkill -x markhor-calenda 2>/dev/null || true; sleep 0.5
printf 'mode = "light"\n' > "$HOME/.config/markhor/theme.toml"

python3 - <<'PYEOF'
import hashlib, os
OUT = "docs/screenshots/v0.0.23"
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
echo "V023_PROOF_OK"
