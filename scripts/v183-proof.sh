#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# v183-proof.sh — v0.0.183 proof. The Calendar
# Day timed card kept a fixed 120 px time column
# with the title at a fixed px+140 offset, so at
# font_size 17 the time range ellipsised and at
# narrow widths the title column was squeezed;
# the "All-day" label was unbounded draw_text and
# the empty state used a fixed 600 px box that
# clipped past a narrow pane. Now the time column
# is measured (widest possible range) floored at
# calendar_day_time_min_width (default geometry
# exact), the title column is bounded inside the
# card with calendar_day_title_min_width
# preserved, and the label / empty state are
# pane-bounded.
#
# Deterministic gate: GUI under Xvfb 1280x720, seeded
# scratch HOME (2 all-day + 3 timed today), light+dark,
# default + font_size 17, Calendar 1120 wide + narrow
# 700, Day view via a real segment click, with real
# next/Today nav clicks (empty day) and a real click
# on a timed card. CALENDAR_DAY geometry is
# machine-checked at every capture. Captures
# docs/screenshots/v0.0.183/. PID-scoped cleanup.
set -e
cd "$(dirname "$0")/.."
export PATH="$HOME/.cargo/bin:$PWD/target/apt-tools/root/usr/bin:$PATH"
export LD_LIBRARY_PATH="$PWD/target/apt-tools/root/usr/lib/x86_64-linux-gnu${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}"
export CARGO_BUILD_JOBS=2 LIBRARY_PATH="$PWD/tools/lib"
export TMPDIR="$PWD/target/tmp-build"; mkdir -p "$TMPDIR"
cargo build 2>/dev/null
cargo build --examples 2>/dev/null
export PATH="$PWD/target/debug:$PATH"
OUT=docs/screenshots/v0.0.183
mkdir -p "$OUT"; rm -f "$OUT"/*.png "$OUT"/exclusions.json
. "$(dirname "$0")/proof-common.sh"
export HOME="$PWD/target/v183-home-$RUN_ID"
export TMPDIR="$PWD/target/v183-tmp-$RUN_ID"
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
    echo "V183_FAIL: $1"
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
    if [ -z "${V183_KEEP:-}" ]; then
        rm -rf "$LOCKDIR" "$HOME" "$TMPDIR" 2>/dev/null || true
    else
        echo "V183_KEEP tmp=$TMPDIR home=$HOME"
        rm -rf "$LOCKDIR" 2>/dev/null || true
    fi
}
trap cleanup EXIT

seed() {
python3 - <<'PYEOF' || fail "seed calendar"
import datetime, json, os
today = datetime.date.today()
ev = []
def add(title, all_day, start="09:00", end="10:00",
        location="", notes=""):
    ev.append({"id": "evt-%02d" % (len(ev) + 1), "title": title,
               "date": today.isoformat(), "start": start, "end": end,
               "notes": notes, "location": location,
               "calendar": "cal-01",
               "recur": "none", "recur_until": None,
               "reminder_min": -1, "notified_for": "",
               "all_day": all_day, "end_date": None})
add("Company-wide planning conference and workshop day", True)
add("Public holiday", True)
add("Quarterly planning review meeting with the whole team",
    False, "09:00", "10:30",
    "Downtown office, meeting room four",
    "Bring the printed roadmap and budget sheets")
add("Dentist appointment downtown", False, "08:08", "18:18")
add("Late-night release window", False, "23:00", "23:59")
cal = {"calendars": [{"id": "cal-01", "name": "Personal",
                      "colour": "blue", "visible": True}],
       "events": ev}
with open(os.path.join(os.environ["HOME"],
          ".local/share/markhor/calendar.json"), "w") as f:
    json.dump(cal, f)
print("seeded 5 calendar events")
PYEOF
}
seed
echo "V183_SEED_OK events=5"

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
    wait_log "$TMPDIR/calendar.log" "CALENDAR_READY events=5 calendars=1" "calendar did not start"
    wait_log "$TMPDIR/calendar.log" "CALENDAR_MONTH" "calendar month did not paint"
    sleep 1
    win_xy
    log_vars "$TMPDIR/calendar.log" "CALENDAR_HEADER " H
    SEG_X=$(($WX + $H_SEG_X + $H_SEG_W0 / 2))
    xdotool mousemove $SEG_X $(($WY + 27)) click 1
    wait_log "$TMPDIR/calendar.log" "CALENDAR_DAY " "calendar day did not paint"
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

# Machine-check the last CALENDAR_DAY line:
# exact = old geometry (120 time column, title at
# +140, width pw-156); grown = time column past
# the widest measured range, title shifted with
# the spacing_xs gap and bounded inside the card
# keeping the 120 title minimum; "All-day" label
# and empty state pane-bounded (2 all-day + 3
# timed seeded).
check_day() { # $1 tag $2 mode(exact|grown)
    log_vars "$TMPDIR/calendar.log" "CALENDAR_DAY " M
    python3 - "$1" "$2" "$M_PW" "$M_TIME_W" "$M_TIME_COL" \
        "$M_TIME_X" "$M_TITLE_X" "$M_TITLE_W" "$M_ALLDAY_W" \
        "$M_ALLDAY_MAX_W" "$M_ALLDAY_H" "$M_EMPTY_W" "$M_ALL_DAY" \
        "$M_TIMED" "$M_EMPTY" <<'PYEOF' || fail "day ($1)"
import sys
tag, mode = sys.argv[1], sys.argv[2]
(pw, time_w, time_col, time_x, title_x, title_w, allday_w,
 allday_max_w, allday_h, empty_w, all_day, timed,
 empty) = (int(sys.argv[i]) for i in range(3, 16))
assert time_col > time_w, (time_col, time_w)
assert time_x == 16, time_x
assert title_x == time_x + time_col + 4, (title_x, time_col)
assert title_w == pw - title_x - 16, (title_w, pw, title_x)
assert title_w >= 120, title_w
assert allday_max_w == pw and allday_w <= pw, (allday_w, pw)
assert empty_w == pw, (empty_w, pw)
assert (all_day, timed, empty) == (2, 3, 0), (all_day, timed, empty)
if mode == "exact":
    assert (time_col, title_x, title_w) == (120, 140, pw - 156), \
        (time_col, title_x, title_w, pw)
    assert allday_h == 16, allday_h
elif mode == "grown":
    assert time_col > 120, time_col
    assert allday_h > 16, allday_h
else:
    raise AssertionError(mode)
print("GUI_DAY_OK %s mode=%s pw=%d time=%d/%d title_x=%d "
      "title_w=%d allday=%d/%d allday_h=%d empty_w=%d"
      % (tag, mode, pw, time_col, time_w, title_x, title_w,
         allday_w, allday_max_w, allday_h, empty_w))
PYEOF
}

# Calendar, light, default text, 1120 wide: exact.
rm -f "$CFG/metrics.toml"
start_session light
seed
start_calendar 80,30,1120,660
check_day calendar-light exact
shot calendar-light.png
stop_app

# Calendar, light, font_size 17, 1120 wide: grown.
printf 'font_size = 17.0\n' > "$CFG/metrics.toml"
seed
start_calendar 80,30,1120,660
check_day calendar-light-large grown
shot calendar-light-large.png
stop_app

# Calendar, light, font_size 17, narrow 700: grown;
# click next (empty tomorrow), Today back, then a
# timed card (editor opens).
seed
start_calendar 80,30,700,660
check_day calendar-light-large-narrow grown
shot calendar-light-large-narrow.png
log_vars "$TMPDIR/calendar.log" "CALENDAR_HEADER " H
NEXT_X=$(($WX + $H_PX + 40 + 8 + $H_TODAY_W + 8 + 20))
xdotool mousemove $NEXT_X $(($WY + 66)) click 1
sleep 1
log_vars "$TMPDIR/calendar.log" "CALENDAR_DAY " M
[ "$M_EMPTY" = 1 ] || fail "next day not empty (empty=$M_EMPTY)"
[ "$M_EMPTY_W" = "$M_PW" ] || fail "empty state not pane-bounded"
shot calendar-light-large-narrow-empty.png
echo "GUI_DAY_EMPTY_OK pw=$M_PW empty_w=$M_EMPTY_W"
TODAY_X=$(($WX + $H_PX + 40 + 8 + $H_TODAY_W / 2))
xdotool mousemove $TODAY_X $(($WY + 66)) click 1
sleep 1
log_vars "$TMPDIR/calendar.log" "CALENDAR_DAY " M
[ "$M_EMPTY" = 0 ] || fail "today did not return"
CARD_X=$(($WX + $M_PX + $M_PW / 2))
CARD_Y=$(($WY + $M_GY + 6 + $M_ALLDAY_H + $M_ALL_DAY * 28 + 8 + 28))
xdotool mousemove $CARD_X $CARD_Y click 1
sleep 1
wait_log "$TMPDIR/calendar.log" "CALENDAR_EVENT_OPEN" \
    "timed card click did not open the editor"
shot calendar-light-large-narrow-clicked.png
echo "GUI_DAY_CLICK_OK x=$CARD_X y=$CARD_Y"
stop_app
rm -f "$CFG/metrics.toml"
stop_session

# Dark, font_size 17, narrow 700: grown identically.
printf 'font_size = 17.0\n' > "$CFG/metrics.toml"
start_session dark
seed
start_calendar 80,30,700,660
check_day calendar-dark-large-narrow grown
shot calendar-dark-large-narrow.png
stop_app
rm -f "$CFG/metrics.toml"
stop_session

# Dark, default text, 1120 wide: exact.
start_session dark
seed
start_calendar 80,30,1120,660
check_day calendar-dark exact
shot calendar-dark.png
stop_app
stop_session

python3 - <<'PYEOF' || fail "screenshots missing/identical"
import glob, hashlib
files = sorted(glob.glob("docs/screenshots/v0.0.183/*.png"))
assert len(files) == 7, files
hashes = {hashlib.md5(open(f, "rb").read()).hexdigest() for f in files}
assert len(hashes) == 7, "duplicate screenshots"
print("V183_SHOTS_OK", len(files))
PYEOF
python3 scripts/audit-broken-spaces.py "$OUT" || fail "broken spaces audit"
echo "V183_PROOF_OK"
