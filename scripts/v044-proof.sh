#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# v044-proof.sh — v0.0.44 proof: retained-scene migration,
# ecosystem tranche 2: markhor-calendar (backdrop/sidebar/
# header/content/status/editor/dialog nodes), markhor-reminders
# (backdrop/sidebar/content/form/dialog), markhor-weather
# (backdrop/sidebar/header/content/status).
# MARKHOR_SCENE_STATS segment assertions:
#  - calendar day select repaints content only; re-click
#    is 0/0; search typing repaints sidebar + content;
#    editor typing repaints the overlay only and Enter
#    persists the event to calendar.json.
#  - reminders re-clicking the active filter is 0/0;
#    selecting a reminder repaints content + form; form
#    typing repaints the form only; Update persists.
#  - weather (offline, seeded Open-Meteo cache) units
#    toggle repaints header + content; re-clicking the
#    active Forecast tab is 0/0; place-name typing
#    repaints the sidebar only.
# Captures docs/screenshots/v0.0.44/ (light + dark).
# Cleanup is PID-scoped only (no name-based pkill).
set -e
cd "$(dirname "$0")/.."
export PATH="$HOME/.cargo/bin:$PATH"
export CARGO_BUILD_JOBS=2 LIBRARY_PATH="$PWD/tools/lib"
export TMPDIR="$PWD/target/tmp-build"; mkdir -p "$TMPDIR"
cargo build 2>/dev/null
export PATH="$PWD/target/debug:$PATH"
OUT=docs/screenshots/v0.0.44
mkdir -p "$OUT"; rm -f "$OUT"/*.png
. "$(dirname "$0")/proof-common.sh"
fail() {
    echo "V044_FAIL: $1"
    tail -20 "$TMPDIR/cal.log" 2>/dev/null || true
    tail -20 "$TMPDIR/rem.log" 2>/dev/null || true
    tail -20 "$TMPDIR/wea.log" 2>/dev/null || true
    exit 1
}
W=1920; H=1080
export HOME="$PWD/target/v044-home-$RUN_ID"
export TMPDIR="$PWD/target/v044-tmp-$RUN_ID"
rm -rf "$HOME" "$TMPDIR"
mkdir -p "$HOME/.config/markhor" "$HOME/.local/share/markhor" "$HOME/.cache/markhor" "$TMPDIR"
printf 'mode = "light"\n' > "$HOME/.config/markhor/theme.toml"
python3 - "$HOME" <<'PYEOF'
import datetime, json, os, sys, time
home = sys.argv[1]
today = datetime.date.today()
tomorrow = today + datetime.timedelta(days=1)
cal = {"calendars": [
        {"id": "home", "name": "Home", "colour": "blue", "visible": True},
        {"id": "work", "name": "Work", "colour": "orange", "visible": True}],
       "events": [
        {"id": "ev-alpha", "title": "Alpha Planning", "date": str(today),
         "start": "09:00", "end": "10:00", "notes": "", "location": "Office",
         "calendar": "work", "recur": "none", "recur_until": None,
         "reminder_min": -1, "notified_for": "", "all_day": False, "end_date": None},
        {"id": "ev-beta", "title": "Beta Review", "date": str(tomorrow),
         "start": "14:00", "end": "15:00", "notes": "", "location": "",
         "calendar": "home", "recur": "none", "recur_until": None,
         "reminder_min": -1, "notified_for": "", "all_day": False, "end_date": None}]}
json.dump(cal, open(os.path.join(home, ".local/share/markhor/calendar.json"), "w"))
rem = {"lists": [{"name": "Reminders", "colour": "blue"}],
       "items": [
        {"id": "rem-alpha", "title": "Alpha reminder", "due_date": str(today),
         "due_time": "23:59", "done": False, "notified": False, "list": "Reminders",
         "priority": 2, "flagged": True, "notes": "Seeded for the scene proof",
         "subtasks": [], "tags": ["proof"], "repeat": None, "expanded": True},
        {"id": "rem-beta", "title": "Beta reminder", "due_date": str(today),
         "due_time": "23:59", "done": False, "notified": False, "list": "Reminders",
         "priority": 0, "flagged": False, "notes": "",
         "subtasks": [], "tags": [], "repeat": None, "expanded": True}]}
json.dump(rem, open(os.path.join(home, ".local/share/markhor/reminders.json"), "w"))
hours = [(today + datetime.timedelta(days=d)).isoformat() + "T%02d:00" % h
         for d in range(2) for h in range(24)]
data = {"current": {"time": str(today) + "T09:00", "temperature_2m": 21.0,
                    "relative_humidity_2m": 40, "apparent_temperature": 20.0,
                    "weather_code": 1, "wind_speed_10m": 8.0, "pressure_msl": 1015.0},
        "hourly": {"time": hours,
                   "temperature_2m": [18.0 + (i % 8) for i in range(48)],
                   "apparent_temperature": [17.0 + (i % 8) for i in range(48)],
                   "weather_code": [1] * 48,
                   "precipitation_probability": [10] * 48,
                   "precipitation": [0.0] * 48,
                   "wind_speed_10m": [8.0] * 48,
                   "relative_humidity_2m": [40] * 48,
                   "is_day": [1] * 48},
        "daily": {"time": [str(today + datetime.timedelta(days=d)) for d in range(10)],
                  "weather_code": [1, 2, 3, 61, 1, 2, 1, 3, 2, 1],
                  "temperature_2m_max": [26.0] * 10,
                  "temperature_2m_min": [15.0] * 10,
                  "sunrise": [str(today) + "T06:30"] * 10,
                  "sunset": [str(today) + "T18:45"] * 10,
                  "uv_index_max": [5.0] * 10}}
json.dump({"fetched_at": int(time.time()), "data": data},
          open(os.path.join(home, ".cache/markhor/weather-Lahore.json"), "w"))
print("V044_SEED_OK", today)
PYEOF
export MARKHOR_SCENE_STATS="$TMPDIR/scene.log"
: > "$MARKHOR_SCENE_STATS"
export XDG_RUNTIME_DIR="$TMPDIR/run"; mkdir -p "$XDG_RUNTIME_DIR"; chmod 700 "$XDG_RUNTIME_DIR"
kill_pid() { [ -n "${1:-}" ] && kill "$1" 2>/dev/null || true; }
cleanup() {
    kill_pid "${CAL_PID:-}"; kill_pid "${REM_PID:-}"; kill_pid "${WEA_PID:-}"
    kill_pid "${_XV:-}"
    if [ -z "${V044_KEEP:-}" ]; then
        rm -rf "$LOCKDIR" "$HOME" "$TMPDIR" 2>/dev/null || true
    else
        echo "V044_KEEP tmp=$TMPDIR home=$HOME"
        rm -rf "$LOCKDIR" 2>/dev/null || true
    fi
}
trap cleanup EXIT
cap() { scrot -a "$2" -o "$OUT/$1.png" || fail "capture $1"; echo "CAP_OK $1"; }
CAL_GEO=120,70,980,600
REM_GEO=110,70,980,640
WEA_GEO=140,80,900,600
mark() { wc -l < "$MARKHOR_SCENE_STATS" 2>/dev/null || echo 0; }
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
focus_win() {
    _wid=$(xdotool search --onlyvisible --name "$1" | head -1)
    [ -n "$_wid" ] || fail "window $1 not found"
    xdotool windowfocus --sync "$_wid" 2>/dev/null || true
    sleep 0.3
}
Xvfb $DISP -screen 0 ${W}x${H}x24 >/dev/null 2>&1 &
_XV=$!; sleep 1; export DISPLAY=$DISP
xdotool mousemove 10 10

# --- Calendar (light): day select, unchanged, search, editor.
MARKHOR_CALENDAR_GEOMETRY="120,70,980,600" markhor-calendar >"$TMPDIR/cal.log" 2>&1 &
CAL_PID=$!
sleep 2
grep -q CALENDAR_READY "$TMPDIR/cal.log" || fail "calendar did not start"
focus_win "Calendar"
cap light-calendar $CAL_GEO
# Select a day cell (rel 607,300), then another (rel 508,300):
# the second select is content-only (same month header).
xdotool mousemove 727 370 click 1; sleep 0.7
M=$(mark)
xdotool mousemove 628 370 click 1; sleep 1
seg_check "$M" cal-day-select "$CAL_PID" 5 5 \
  "any(f[2] == 1 and 0 < f[1] < 980*600 for f in frames) and all(f[2] <= 1 for f in frames)"
# Re-clicking the active Month view button (rel 858,28) is
# 0/0 (re-clicking the selected day opens the editor by
# design, so it cannot be the unchanged probe).
M=$(mark)
xdotool mousemove 978 98 click 1; sleep 1
seg_check "$M" cal-unchanged "$CAL_PID" 5 5 \
  "any(f[2] == 0 and f[1] == 0 for f in frames) and all(f[2] == 0 for f in frames)"
# Search typing: sidebar + content.
xdotool mousemove 230 98 click 1; sleep 0.5
M=$(mark)
xdotool type "Alpha"; sleep 1
seg_check "$M" cal-search-typing "$CAL_PID" 5 5 \
  "any(f[2] == 2 for f in frames) and all(f[2] <= 2 for f in frames)"
cap light-calendar-search $CAL_GEO
xdotool key ctrl+a; xdotool key BackSpace; sleep 0.5
# Editor: New Event button (rel 110,570), type title, Enter.
xdotool mousemove 230 640 click 1; sleep 1
cap light-calendar-editor $CAL_GEO
M=$(mark)
xdotool type "Proof Event"; sleep 1
seg_check "$M" cal-editor-typing "$CAL_PID" 6 6 \
  "any(f[2] == 1 for f in frames) and all(f[2] <= 1 for f in frames)"
xdotool key Return; sleep 1
grep -q "Proof Event" "$HOME/.local/share/markhor/calendar.json" \
  || fail "editor event not persisted to calendar.json"
kill_pid "$CAL_PID"; sleep 0.5; CAL_PID=""

# --- Reminders (light): unchanged, select, form typing, update.
MARKHOR_REMINDERS_GEOMETRY="110,70,980,640" markhor-reminders >"$TMPDIR/rem.log" 2>&1 &
REM_PID=$!
sleep 2
grep -q REMINDERS_READY "$TMPDIR/rem.log" || fail "reminders did not start"
focus_win "Reminders"
cap light-reminders $REM_GEO
# Re-click the active Today tile (rel 60,88): 0/0.
M=$(mark)
xdotool mousemove 170 158 click 1; sleep 1
seg_check "$M" rem-unchanged "$REM_PID" 4 4 \
  "any(f[2] == 0 and f[1] == 0 for f in frames) and all(f[2] == 0 for f in frames)"
# Select the first reminder row (rel 500,68): content + form.
M=$(mark)
xdotool mousemove 610 138 click 1; sleep 1
seg_check "$M" rem-select "$REM_PID" 4 4 \
  "any(f[2] == 2 for f in frames) and all(f[2] <= 2 for f in frames)"
cap light-reminders-selected $REM_GEO
# Title field is focused by selection; typing is form-only.
M=$(mark)
xdotool type "Z"; sleep 1
seg_check "$M" rem-form-typing "$REM_PID" 4 4 \
  "any(f[2] == 1 for f in frames) and all(f[2] <= 1 for f in frames)"
# Update button (rel 330,614) persists the edited title.
xdotool mousemove 440 684 click 1; sleep 1
grep -q "Alpha reminderZ" "$HOME/.local/share/markhor/reminders.json" \
  || fail "reminder update not persisted to reminders.json"
kill_pid "$REM_PID"; sleep 0.5; REM_PID=""

# --- Weather (light, offline cache): units, unchanged, typing.
MARKHOR_WEATHER_OFFLINE=1 MARKHOR_WEATHER_GEOMETRY="140,80,900,600" markhor-weather >"$TMPDIR/wea.log" 2>&1 &
WEA_PID=$!
sleep 2
grep -q WEATHER_READY "$TMPDIR/wea.log" || fail "weather did not start"
grep -q "WEATHER_OFFLINE data=true" "$TMPDIR/wea.log" || fail "weather cache not loaded"
focus_win "Weather"
cap light-weather $WEA_GEO
# Units toggle (rel 738,30): header + content.
M=$(mark)
xdotool mousemove 878 110 click 1; sleep 1
seg_check "$M" wea-units "$WEA_PID" 5 5 \
  "any(f[2] == 2 for f in frames) and all(f[2] <= 2 for f in frames)"
grep -q "WEATHER_UNITS fahrenheit=true" "$TMPDIR/wea.log" || fail "units toggle not applied"
cap light-weather-fahrenheit $WEA_GEO
# Re-click the active Forecast tab (rel 570,30): 0/0.
M=$(mark)
xdotool mousemove 710 110 click 1; sleep 1
seg_check "$M" wea-unchanged "$WEA_PID" 5 5 \
  "any(f[2] == 0 and f[1] == 0 for f in frames) and all(f[2] == 0 for f in frames)"
# Add-location typing (field rel 110,528): sidebar only.
xdotool mousemove 250 608 click 1; sleep 0.5
M=$(mark)
xdotool type "Kar"; sleep 1
seg_check "$M" wea-typing "$WEA_PID" 5 5 \
  "any(f[2] == 1 for f in frames) and all(f[2] <= 1 for f in frames)"
kill_pid "$WEA_PID"; sleep 0.5; WEA_PID=""

# --- Dark captures (restart each app under dark theme). ---
printf 'mode = "dark"\n' > "$HOME/.config/markhor/theme.toml"
MARKHOR_CALENDAR_GEOMETRY="120,70,980,600" markhor-calendar >"$TMPDIR/cal.log" 2>&1 &
CAL_PID=$!; sleep 2; cap dark-calendar $CAL_GEO
kill_pid "$CAL_PID"; sleep 0.5; CAL_PID=""
MARKHOR_REMINDERS_GEOMETRY="110,70,980,640" markhor-reminders >"$TMPDIR/rem.log" 2>&1 &
REM_PID=$!; sleep 2; cap dark-reminders $REM_GEO
kill_pid "$REM_PID"; sleep 0.5; REM_PID=""
MARKHOR_WEATHER_OFFLINE=1 MARKHOR_WEATHER_GEOMETRY="140,80,900,600" markhor-weather >"$TMPDIR/wea.log" 2>&1 &
WEA_PID=$!; sleep 2; cap dark-weather $WEA_GEO
kill_pid "$WEA_PID"; sleep 0.5; WEA_PID=""
python3 - <<'PYEOF' || fail "screenshots missing/identical"
import glob, hashlib
files = sorted(glob.glob("docs/screenshots/v0.0.44/*.png"))
assert len(files) == 10, files
hashes = {hashlib.md5(open(f, "rb").read()).hexdigest() for f in files}
assert len(hashes) == 10, "duplicate screenshots"
print("V044_SHOTS_OK", len(files))
PYEOF
echo "V044_PROOF_OK"
