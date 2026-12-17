#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# v184-proof.sh — v0.0.184 proof. The Calendar
# search-results header was unbounded draw_text
# and its empty state used the fixed 600 px box
# centred at (px+w)/2, so a long query at
# font_size 17 / narrow widths ran past the pane
# and the empty state clipped past a narrow pane
# off-centre. Now the header ellipsises inside
# the pane, the empty state is pane-bounded
# (calendar_search_empty_max_width) and centred
# on the pane, and the result-row text width is
# clamped at 0.
#
# Deterministic gate: GUI under Xvfb 1280x720, seeded
# scratch HOME (5 events, 2 matching a long query),
# light+dark, default + font_size 17, Calendar 1120
# wide + narrow 700, long query typed into the real
# search field, a real click on the first result
# (editor opens), and a long non-matching query
# (empty state). CALENDAR_SEARCH geometry is
# machine-checked at every capture. Captures
# docs/screenshots/v0.0.184/. PID-scoped cleanup.
set -e
cd "$(dirname "$0")/.."
export PATH="$HOME/.cargo/bin:$PWD/target/apt-tools/root/usr/bin:$PATH"
export LD_LIBRARY_PATH="$PWD/target/apt-tools/root/usr/lib/x86_64-linux-gnu${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}"
export CARGO_BUILD_JOBS=2 LIBRARY_PATH="$PWD/tools/lib"
export TMPDIR="$PWD/target/tmp-build"; mkdir -p "$TMPDIR"
cargo build 2>/dev/null
cargo build --examples 2>/dev/null
export PATH="$PWD/target/debug:$PATH"
OUT=docs/screenshots/v0.0.184
mkdir -p "$OUT"; rm -f "$OUT"/*.png "$OUT"/exclusions.json
. "$(dirname "$0")/proof-common.sh"
export HOME="$PWD/target/v184-home-$RUN_ID"
export TMPDIR="$PWD/target/v184-tmp-$RUN_ID"
rm -rf "$HOME" "$TMPDIR"
mkdir -p "$HOME/.config/markhor" "$HOME/.cache/markhor" "$HOME/Desktop" \
  "$HOME/Documents" "$HOME/Downloads" "$HOME/Pictures" "$HOME/Music" \
  "$HOME/.local/share/markhor" "$HOME/.local/share/applications" "$TMPDIR"
printf 'comp_mode = "on"\n' > "$HOME/.config/markhor/wm.toml"
printf 'dnd = true\n' > "$HOME/.config/markhor/notify.toml"
export XDG_RUNTIME_DIR="$TMPDIR/run"; mkdir -p "$XDG_RUNTIME_DIR"; chmod 700 "$XDG_RUNTIME_DIR"
export SDL_AUDIODRIVER=dummy
CFG="$HOME/.config/markhor"
QUERY="quarterly planning review meeting with the whole team and all stakeholders"
EMPTY_QUERY="zzzz quarterly planning review meeting with the whole team and stakeholders xyz"

fail() {
    echo "V184_FAIL: $1"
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
    if [ -z "${V184_KEEP:-}" ]; then
        rm -rf "$LOCKDIR" "$HOME" "$TMPDIR" 2>/dev/null || true
    else
        echo "V184_KEEP tmp=$TMPDIR home=$HOME"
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
add("Quarterly planning review meeting with the whole team and all stakeholders",
    False, "09:00", "10:30",
    "Downtown office, meeting room four",
    "Bring the printed roadmap and budget sheets")
add("Follow-up: quarterly planning review meeting with the whole team and all stakeholders",
    False, "13:00", "14:00", "Video call")
add("Dentist appointment downtown", False, "08:08", "18:18")
add("Public holiday", True)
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
echo "V184_SEED_OK events=5"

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
start_calendar() { # $1 geometry $2 query
    : > "$TMPDIR/calendar.log"
    MARKHOR_CALENDAR_GEOMETRY=$1 markhor-calendar >"$TMPDIR/calendar.log" 2>&1 &
    APP_PID=$!
    wait_log "$TMPDIR/calendar.log" "CALENDAR_READY events=5 calendars=1" "calendar did not start"
    wait_log "$TMPDIR/calendar.log" "CALENDAR_MONTH" "calendar month did not paint"
    sleep 1
    win_xy
    # Real click into the sidebar search field, then
    # type the long query.
    xdotool mousemove $(($WX + 110)) $(($WY + 28)) click 1
    sleep 0.5
    xdotool type --delay 5 "$2"
    sleep 1.5
    win_xy
}

# Machine-check the last CALENDAR_SEARCH line:
# header bounded to the pane, empty state capped
# at calendar_search_empty_max_width (600) and
# centred on the pane, row text inside the pane.
# mode exact = default width (empty box stays
# 600, header fits whole); bounded = font_size
# 17 / narrow (measured header past the pane, so
# it must ellipsise; empty box pane-bounded).
check_search() { # $1 tag $2 mode(exact|bounded) $3 results
    log_vars "$TMPDIR/calendar.log" "CALENDAR_SEARCH " M
    python3 - "$1" "$2" "$3" "$M_PX" "$M_PW" "$M_HEADER_W" \
        "$M_HEADER_MAX_W" "$M_EMPTY_CX" "$M_EMPTY_W" \
        "$M_ROW_TEXT_W" "$M_RESULTS" <<'PYEOF' || fail "search ($1)"
import sys
tag, mode, want = sys.argv[1], sys.argv[2], int(sys.argv[3])
(px, pw, header_w, header_max_w, empty_cx, empty_w,
 row_text_w, results) = (int(sys.argv[i]) for i in range(4, 12))
assert header_max_w == pw, (header_max_w, pw)
assert empty_w == min(600, pw), (empty_w, pw)
assert empty_cx == px + pw // 2, (empty_cx, px, pw)
assert row_text_w == pw - 20, (row_text_w, pw)
assert results == want, (results, want)
if mode == "exact":
    assert empty_w == 600, empty_w
    assert header_w <= header_max_w, (header_w, header_max_w)
elif mode == "bounded":
    assert header_w > header_max_w, (header_w, header_max_w)
else:
    raise AssertionError(mode)
print("GUI_SEARCH_OK %s mode=%s px=%d pw=%d header=%d/%d "
      "empty_cx=%d empty_w=%d row_text_w=%d results=%d"
      % (tag, mode, px, pw, header_w, header_max_w,
         empty_cx, empty_w, row_text_w, results))
PYEOF
}

# Calendar, light, default text, 1120 wide, long
# matching query: exact (header whole, 600 box).
rm -f "$CFG/metrics.toml"
start_session light
seed
start_calendar 80,30,1120,660 "$QUERY"
shot calendar-light.png
check_search calendar-light exact 2
stop_app

# Calendar, light, font_size 17, 1120 wide: the
# measured header runs past the pane, bounded.
printf 'font_size = 17.0\n' > "$CFG/metrics.toml"
seed
start_calendar 80,30,1120,660 "$QUERY"
shot calendar-light-large.png
check_search calendar-light-large bounded 2
stop_app

# Calendar, light, font_size 17, narrow 700:
# bounded; real click on the first result opens
# the editor.
seed
start_calendar 80,30,700,660 "$QUERY"
shot calendar-light-large-narrow.png
check_search calendar-light-large-narrow bounded 2
log_vars "$TMPDIR/calendar.log" "CALENDAR_SEARCH " M
ROW_X=$(($WX + $M_PX + $M_PW / 2))
ROW_Y=$(($WY + 126 + 20))
xdotool mousemove $ROW_X $ROW_Y click 1
sleep 1
wait_log "$TMPDIR/calendar.log" "CALENDAR_EVENT_OPEN" \
    "result click did not open the editor"
shot calendar-light-large-narrow-clicked.png
echo "GUI_SEARCH_CLICK_OK x=$ROW_X y=$ROW_Y"
stop_app

# Calendar, light, font_size 17, narrow 700, long
# non-matching query: empty state pane-bounded.
seed
start_calendar 80,30,700,660 "$EMPTY_QUERY"
shot calendar-light-large-narrow-empty.png
check_search calendar-light-large-narrow-empty bounded 0
stop_app
rm -f "$CFG/metrics.toml"
stop_session

# Dark, font_size 17, narrow 700: bounded.
printf 'font_size = 17.0\n' > "$CFG/metrics.toml"
start_session dark
seed
start_calendar 80,30,700,660 "$QUERY"
shot calendar-dark-large-narrow.png
check_search calendar-dark-large-narrow bounded 2
stop_app
rm -f "$CFG/metrics.toml"
stop_session

# Dark, default text, 1120 wide, non-matching:
# exact 600 empty box centred on the pane.
start_session dark
seed
start_calendar 80,30,1120,660 "$EMPTY_QUERY"
shot calendar-dark.png
check_search calendar-dark exact 0
stop_app
stop_session

python3 - <<'PYEOF' || fail "screenshots missing/identical"
import glob, hashlib
files = sorted(glob.glob("docs/screenshots/v0.0.184/*.png"))
assert len(files) == 7, files
hashes = {hashlib.md5(open(f, "rb").read()).hexdigest() for f in files}
assert len(hashes) == 7, "duplicate screenshots"
print("V184_SHOTS_OK", len(files))
PYEOF
python3 scripts/audit-broken-spaces.py "$OUT" || fail "broken spaces audit"
echo "V184_PROOF_OK"
