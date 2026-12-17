#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# v181-proof.sh — v0.0.181 proof. The Calendar
# Month day number sat in a fixed 22x22 box (today
# circle r=11), so at font_size 17 every two-digit
# day ellipsised to "..." even at 1120 wide, and
# "+n more" was unbounded. Now the day box / today
# circle grows from the widest measured two-digit
# day floored at calendar_month_day_min_size
# (default geometry exact), chips shift below it
# and "+n more" is cell-bounded.
#
# Deterministic gate: GUI under Xvfb 1280x720, seeded
# scratch HOME (6 events today: chips + "+n more"),
# light+dark, default + font_size 17, Calendar 1120
# wide + narrow 700, with a real click on a two-digit
# day cell. CALENDAR_MONTH geometry is machine-checked
# at every capture. Captures docs/screenshots/v0.0.181/.
# PID-scoped cleanup.
set -e
cd "$(dirname "$0")/.."
export PATH="$HOME/.cargo/bin:$PWD/target/apt-tools/root/usr/bin:$PATH"
export LD_LIBRARY_PATH="$PWD/target/apt-tools/root/usr/lib/x86_64-linux-gnu${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}"
export CARGO_BUILD_JOBS=2 LIBRARY_PATH="$PWD/tools/lib"
export TMPDIR="$PWD/target/tmp-build"; mkdir -p "$TMPDIR"
cargo build 2>/dev/null
cargo build --examples 2>/dev/null
export PATH="$PWD/target/debug:$PATH"
OUT=docs/screenshots/v0.0.181
mkdir -p "$OUT"; rm -f "$OUT"/*.png "$OUT"/exclusions.json
. "$(dirname "$0")/proof-common.sh"
export HOME="$PWD/target/v181-home-$RUN_ID"
export TMPDIR="$PWD/target/v181-tmp-$RUN_ID"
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
    echo "V181_FAIL: $1"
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
    if [ -z "${V181_KEEP:-}" ]; then
        rm -rf "$LOCKDIR" "$HOME" "$TMPDIR" 2>/dev/null || true
    else
        echo "V181_KEEP tmp=$TMPDIR home=$HOME"
        rm -rf "$LOCKDIR" 2>/dev/null || true
    fi
}
trap cleanup EXIT

seed() {
python3 - <<'PYEOF' || fail "seed calendar"
import datetime, json, os
today = datetime.date.today().isoformat()
titles = ["Dentist", "Gym", "Standup", "Lunch", "Review", "Call"]
events = [{"id": "evt-%02d" % (i + 1), "title": t,
           "date": today, "start": "%02d:00" % (9 + i),
           "end": "%02d:00" % (10 + i), "notes": "",
           "location": "", "calendar": "cal-01",
           "recur": "none", "recur_until": None,
           "reminder_min": -1, "notified_for": "",
           "all_day": False, "end_date": None}
          for i, t in enumerate(titles)]
cal = {"calendars": [{"id": "cal-01", "name": "Personal",
                      "colour": "blue", "visible": True}],
       "events": events}
with open(os.path.join(os.environ["HOME"],
          ".local/share/markhor/calendar.json"), "w") as f:
    json.dump(cal, f)
print("seeded 6 calendar events")
PYEOF
}
seed
echo "V181_SEED_OK events=6"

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
shot() { sh scripts/ov-capture.sh "$OUT/$1" 1280 720 || fail "capture $1"; [ -s "$OUT/$1" ] || fail "capture $1 empty"; }
wait_log() {
    i=0
    while [ $i -lt 40 ]; do
        grep -q "$2" "$1" 2>/dev/null && return 0
        sleep 0.5; i=$((i + 1))
    done
    fail "$3"
}
start_calendar() { # $1 geometry
    : > "$TMPDIR/calendar.log"
    MARKHOR_CALENDAR_GEOMETRY=$1 markhor-calendar >"$TMPDIR/calendar.log" 2>&1 &
    APP_PID=$!
    wait_log "$TMPDIR/calendar.log" "CALENDAR_READY events=6 calendars=1" "calendar did not start"
    wait_log "$TMPDIR/calendar.log" "CALENDAR_MONTH" "calendar month did not paint"
    sleep 1
    win_xy
}
# Parse the last matching log line into prefixed vars.
log_vars() { # $1 file $2 prefix $3 varprefix
    eval "$(python3 - "$1" "$2" "$3" <<'PYEOF'
import re, sys
last = {}
for l in open(sys.argv[1], errors="replace"):
    if l.startswith(sys.argv[2]):
        last = dict((k, int(v)) for k, v in
                    re.findall(r"(\w+)=(-?\d+)", l))
for k, v in last.items():
    print("%s_%s=%d" % (sys.argv[3], k.upper(), v))
PYEOF
)"
}

# Machine-check the last CALENDAR_MONTH line:
# exact = old geometry (22 box, chips at +30);
# grown = box past the measured two-digit day,
# chips below it, weekday header and "+n more"
# bounded inside the cell.
check_month() { # $1 tag $2 mode(exact|grown)
    log_vars "$TMPDIR/calendar.log" "CALENDAR_MONTH " M
    python3 - "$1" "$2" "$M_CELL_W" "$M_CELL_H" "$M_DAY_W" \
        "$M_DAY_H" "$M_DAY_D" "$M_CHIP_Y" "$M_MAX_CHIPS" \
        "$M_WEEKDAY_W" "$M_MORE_MAX_W" <<'PYEOF' || fail "month ($1)"
import sys
tag, mode = sys.argv[1], sys.argv[2]
(cell_w, cell_h, day_w, day_h, day_d, chip_y, max_chips,
 weekday_w, more_max_w) = (int(sys.argv[i]) for i in range(3, 12))
assert day_d > day_w, (day_d, day_w)
assert day_d >= day_h, (day_d, day_h)
assert day_d <= cell_w - 10, (day_d, cell_w)
assert chip_y == 4 + day_d + 4, (chip_y, day_d)
assert max_chips >= 1, max_chips
assert chip_y + max_chips * 23 <= cell_h - 2, (chip_y, max_chips, cell_h)
assert weekday_w <= cell_w, (weekday_w, cell_w)
assert more_max_w == cell_w - 16, (more_max_w, cell_w)
if mode == "exact":
    assert (day_d, chip_y) == (22, 30), (day_d, chip_y)
elif mode == "grown":
    assert day_d > 22, day_d
else:
    raise AssertionError(mode)
print("GUI_MONTH_OK %s mode=%s cell=%dx%d day=%d/%dx%d "
      "chip_y=%d max_chips=%d weekday_w=%d more_max_w=%d"
      % (tag, mode, cell_w, cell_h, day_d, day_w, day_h,
         chip_y, max_chips, weekday_w, more_max_w))
PYEOF
}

# Calendar, light, default text, 1120 wide: exact.
rm -f "$CFG/metrics.toml"
start_session light
seed
start_calendar 80,30,1120,660
check_month calendar-light exact
shot calendar-light.png
stop_app

# Calendar, light, font_size 17, 1120 wide: grown.
printf 'font_size = 17.0\n' > "$CFG/metrics.toml"
seed
start_calendar 80,30,1120,660
check_month calendar-light-large grown
shot calendar-light-large.png
stop_app

# Calendar, light, font_size 17, narrow 700: grown;
# click a two-digit day cell (20th, or 21st if today
# is the 20th) and prove selection lands there.
seed
start_calendar 80,30,700,660
check_month calendar-light-large-narrow grown
shot calendar-light-large-narrow.png
log_vars "$TMPDIR/calendar.log" "CALENDAR_MONTH " M
eval "$(python3 - "$WX" "$WY" "$M_PX" "$M_GY" "$M_CELL_W" "$M_CELL_H" <<'PYEOF'
import datetime, sys
wx, wy, px, gy, cw, ch = (int(a) for a in sys.argv[1:7])
today = datetime.date.today()
day = 21 if today.day == 20 else 20
first = today.replace(day=1)
lead = first.weekday()
idx = lead + day - 1
x = wx + px + (idx % 7) * cw + cw // 2
y = wy + gy + 24 + (idx // 7) * ch + ch // 2
print("CLICK_X=%d CLICK_Y=%d CLICK_DATE=%s"
      % (x, y, today.replace(day=day).isoformat()))
PYEOF
)"
xdotool mousemove $CLICK_X $CLICK_Y click 1
sleep 1
# Re-click the Month segment (header geometry from
# the log) so set_view logs the selected date;
# Ctrl+3 is a WM space keybind, not the app's.
log_vars "$TMPDIR/calendar.log" "CALENDAR_HEADER " H
SEG_X=$(($WX + $H_SEG_X + $H_SEG_W0 + 4 + $H_SEG_W1 + 4 + $H_SEG_W2 / 2))
xdotool mousemove $SEG_X $(($WY + 27)) click 1
sleep 1
wait_log "$TMPDIR/calendar.log" \
    "CALENDAR_VIEW view=month selected=$CLICK_DATE" \
    "day click did not select $CLICK_DATE"
shot calendar-light-large-narrow-clicked.png
echo "GUI_MONTH_CLICK_OK date=$CLICK_DATE x=$CLICK_X y=$CLICK_Y"
stop_app
rm -f "$CFG/metrics.toml"
stop_session

# Dark, font_size 17, narrow 700: grown identically.
printf 'font_size = 17.0\n' > "$CFG/metrics.toml"
start_session dark
seed
start_calendar 80,30,700,660
check_month calendar-dark-large-narrow grown
shot calendar-dark-large-narrow.png
stop_app
rm -f "$CFG/metrics.toml"
stop_session

# Dark, default text, 1120 wide: exact.
start_session dark
seed
start_calendar 80,30,1120,660
check_month calendar-dark exact
shot calendar-dark.png
stop_app
stop_session

python3 - <<'PYEOF' || fail "screenshots missing/identical"
import glob, hashlib
files = sorted(glob.glob("docs/screenshots/v0.0.181/*.png"))
assert len(files) == 6, files
hashes = {hashlib.md5(open(f, "rb").read()).hexdigest() for f in files}
assert len(hashes) == 6, "duplicate screenshots"
print("V181_SHOTS_OK", len(files))
PYEOF
python3 scripts/audit-broken-spaces.py "$OUT" || fail "broken spaces audit"
echo "V181_PROOF_OK"
