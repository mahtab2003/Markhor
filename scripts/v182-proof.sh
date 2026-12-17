#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# v182-proof.sh — v0.0.182 proof. The Calendar
# Week today circle was a fixed r=13 while its
# day number is heading type, so at font_size 17
# a two-digit today spilled outside the circle,
# and the all-day "+n more" line was unbounded
# and painted over the timed cards. Now the day
# box / today circle grows from the widest
# measured two-digit day floored at
# calendar_week_day_min_size (default geometry
# exact), the header shifts below it, and the
# "+n more" row is reserved and column-bounded.
#
# Deterministic gate: GUI under Xvfb 1280x720, seeded
# scratch HOME (5 all-day + 2 timed today, timed
# neighbours; today two-digit in the run window),
# light+dark, default + font_size 17, Calendar 1120
# wide + narrow 700, Week view via a real segment
# click, with a real click on a day header.
# CALENDAR_WEEK geometry is machine-checked at
# every capture. Captures docs/screenshots/v0.0.182/.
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
OUT=docs/screenshots/v0.0.182
mkdir -p "$OUT"; rm -f "$OUT"/*.png "$OUT"/exclusions.json
. "$(dirname "$0")/proof-common.sh"
export HOME="$PWD/target/v182-home-$RUN_ID"
export TMPDIR="$PWD/target/v182-tmp-$RUN_ID"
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
    echo "V182_FAIL: $1"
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
    if [ -z "${V182_KEEP:-}" ]; then
        rm -rf "$LOCKDIR" "$HOME" "$TMPDIR" 2>/dev/null || true
    else
        echo "V182_KEEP tmp=$TMPDIR home=$HOME"
        rm -rf "$LOCKDIR" 2>/dev/null || true
    fi
}
trap cleanup EXIT

seed() {
python3 - <<'PYEOF' || fail "seed calendar"
import datetime, json, os
today = datetime.date.today()
ev = []
def add(title, d, all_day, start="09:00", end="10:00"):
    ev.append({"id": "evt-%02d" % (len(ev) + 1), "title": title,
               "date": d.isoformat(), "start": start, "end": end,
               "notes": "", "location": "", "calendar": "cal-01",
               "recur": "none", "recur_until": None,
               "reminder_min": -1, "notified_for": "",
               "all_day": all_day, "end_date": None})
for t in ["Conference", "Birthday party", "Public holiday",
          "Workshop day", "Extra all-day thing"]:
    add(t, today, True)
add("Quarterly planning review meeting", today, False, "09:00", "10:30")
add("Dentist appointment downtown", today, False, "11:00", "12:00")
add("Standup", today + datetime.timedelta(days=1), False)
add("Lunch with the whole team", today - datetime.timedelta(days=1), False)
cal = {"calendars": [{"id": "cal-01", "name": "Personal",
                      "colour": "blue", "visible": True}],
       "events": ev}
with open(os.path.join(os.environ["HOME"],
          ".local/share/markhor/calendar.json"), "w") as f:
    json.dump(cal, f)
print("seeded 9 calendar events")
PYEOF
}
seed
echo "V182_SEED_OK events=9"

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
    wait_log "$TMPDIR/calendar.log" "CALENDAR_READY events=9 calendars=1" "calendar did not start"
    wait_log "$TMPDIR/calendar.log" "CALENDAR_MONTH" "calendar month did not paint"
    sleep 1
    win_xy
    log_vars "$TMPDIR/calendar.log" "CALENDAR_HEADER " H
    SEG_X=$(($WX + $H_SEG_X + $H_SEG_W0 + 4 + $H_SEG_W1 / 2))
    xdotool mousemove $SEG_X $(($WY + 27)) click 1
    wait_log "$TMPDIR/calendar.log" "CALENDAR_WEEK" "calendar week did not paint"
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

# Machine-check the last CALENDAR_WEEK line:
# exact = old geometry (26 box/circle, header 60);
# grown = box past the measured two-digit day,
# header below it, weekday label and "+n more"
# bounded inside the column, "+n more" row
# reserved inside all_day_h (5 seeded all-day).
check_week() { # $1 tag $2 mode(exact|grown)
    log_vars "$TMPDIR/calendar.log" "CALENDAR_WEEK " M
    python3 - "$1" "$2" "$M_COL_W" "$M_DAY_W" "$M_DAY_H" \
        "$M_DAY_D" "$M_DAY_TOP" "$M_HEADER_H" "$M_WEEKDAY_W" \
        "$M_ALL_DAY_ROWS" "$M_ALL_DAY_H" "$M_MORE_MAX_W" \
        "$M_MORE_H" "$M_OVERFLOW" <<'PYEOF' || fail "week ($1)"
import sys
tag, mode = sys.argv[1], sys.argv[2]
(col_w, day_w, day_h, day_d, day_top, header_h, weekday_w,
 rows, all_day_h, more_max_w, more_h,
 overflow) = (int(sys.argv[i]) for i in range(3, 15))
assert day_d > day_w, (day_d, day_w)
assert day_d >= day_h, (day_d, day_h)
assert day_d <= col_w - 10, (day_d, col_w)
assert day_top == 27, day_top
assert header_h == max(60, day_top + day_d + 4), (header_h, day_d)
assert weekday_w <= col_w, (weekday_w, col_w)
assert more_max_w == col_w - 16, (more_max_w, col_w)
assert (rows, overflow) == (3, 1), (rows, overflow)
assert all_day_h == 3 * 24 + more_h + 4, (all_day_h, more_h)
if mode == "exact":
    assert (day_d, header_h) == (26, 60), (day_d, header_h)
elif mode == "grown":
    assert day_d > 26, day_d
else:
    raise AssertionError(mode)
print("GUI_WEEK_OK %s mode=%s col_w=%d day=%d/%dx%d "
      "header_h=%d weekday_w=%d rows=%d all_day_h=%d "
      "more_max_w=%d more_h=%d"
      % (tag, mode, col_w, day_d, day_w, day_h,
         header_h, weekday_w, rows, all_day_h,
         more_max_w, more_h))
PYEOF
}

# Calendar, light, default text, 1120 wide: exact.
rm -f "$CFG/metrics.toml"
start_session light
seed
start_calendar 80,30,1120,660
check_week calendar-light exact
shot calendar-light.png
stop_app

# Calendar, light, font_size 17, 1120 wide: grown.
printf 'font_size = 17.0\n' > "$CFG/metrics.toml"
seed
start_calendar 80,30,1120,660
check_week calendar-light-large grown
shot calendar-light-large.png
stop_app

# Calendar, light, font_size 17, narrow 700: grown;
# click tomorrow's day header (or yesterday's on a
# Sunday) and prove selection lands there.
seed
start_calendar 80,30,700,660
check_week calendar-light-large-narrow grown
shot calendar-light-large-narrow.png
log_vars "$TMPDIR/calendar.log" "CALENDAR_WEEK " M
eval "$(python3 - "$WX" "$WY" "$M_PX" "$M_GY" "$M_COL_W" "$M_HEADER_H" <<'PYEOF'
import datetime, sys
wx, wy, px, gy, cw, hh = (int(a) for a in sys.argv[1:7])
today = datetime.date.today()
ws = today - datetime.timedelta(days=today.weekday())
idx = today.weekday() + 1 if today.weekday() < 6 else 5
x = wx + px + idx * cw + cw // 2
y = wy + gy + hh // 2
print("CLICK_X=%d CLICK_Y=%d CLICK_DATE=%s"
      % (x, y, (ws + datetime.timedelta(days=idx)).isoformat()))
PYEOF
)"
xdotool mousemove $CLICK_X $CLICK_Y click 1
sleep 1
# Re-click the Week segment (header geometry from
# the log) so set_view logs the selected date.
log_vars "$TMPDIR/calendar.log" "CALENDAR_HEADER " H
SEG_X=$(($WX + $H_SEG_X + $H_SEG_W0 + 4 + $H_SEG_W1 / 2))
xdotool mousemove $SEG_X $(($WY + 27)) click 1
sleep 1
wait_log "$TMPDIR/calendar.log" \
    "CALENDAR_VIEW view=week selected=$CLICK_DATE" \
    "day click did not select $CLICK_DATE"
shot calendar-light-large-narrow-clicked.png
echo "GUI_WEEK_CLICK_OK date=$CLICK_DATE x=$CLICK_X y=$CLICK_Y"
stop_app
rm -f "$CFG/metrics.toml"
stop_session

# Dark, font_size 17, narrow 700: grown identically.
printf 'font_size = 17.0\n' > "$CFG/metrics.toml"
start_session dark
seed
start_calendar 80,30,700,660
check_week calendar-dark-large-narrow grown
shot calendar-dark-large-narrow.png
stop_app
rm -f "$CFG/metrics.toml"
stop_session

# Dark, default text, 1120 wide: exact.
start_session dark
seed
start_calendar 80,30,1120,660
check_week calendar-dark exact
shot calendar-dark.png
stop_app
stop_session

python3 - <<'PYEOF' || fail "screenshots missing/identical"
import glob, hashlib
files = sorted(glob.glob("docs/screenshots/v0.0.182/*.png"))
assert len(files) == 6, files
hashes = {hashlib.md5(open(f, "rb").read()).hexdigest() for f in files}
assert len(hashes) == 6, "duplicate screenshots"
print("V182_SHOTS_OK", len(files))
PYEOF
python3 scripts/audit-broken-spaces.py "$OUT" || fail "broken spaces audit"
echo "V182_PROOF_OK"
