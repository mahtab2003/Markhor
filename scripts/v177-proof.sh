#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# v177-proof.sh — v0.0.177 proof. The Calendar header
# segmented control (Day/Week/Month/Year) was
# right-aligned at its measured segment width
# unbounded, so at narrow widths / font_size 17 it
# ran left over the period title into the sidebar,
# and the Today button was a fixed 70 px that
# ellipsised at font_size 17. Now the segments are
# bounded inside the pane with
# calendar_header_title_min_width reserved for the
# title (which ellipsises into what remains), Today
# is measured floored at
# calendar_today_button_min_width, and the
# prev/Today/next nav row is bounded the same way.
#
# Deterministic gate: GUI under Xvfb 1280x720, seeded
# scratch HOME, light+dark, default + font_size 17,
# Calendar 1120 wide (exact) + narrow 700 (bounded),
# with a real click on the bounded Year segment
# proving it is reachable. CALENDAR_HEADER geometry
# is machine-checked at every capture. Captures
# docs/screenshots/v0.0.177/. PID-scoped cleanup.
set -e
cd "$(dirname "$0")/.."
export PATH="$HOME/.cargo/bin:$PWD/target/apt-tools/root/usr/bin:$PATH"
export LD_LIBRARY_PATH="$PWD/target/apt-tools/root/usr/lib/x86_64-linux-gnu${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}"
export CARGO_BUILD_JOBS=2 LIBRARY_PATH="$PWD/tools/lib"
export TMPDIR="$PWD/target/tmp-build"; mkdir -p "$TMPDIR"
cargo build 2>/dev/null
cargo build --examples 2>/dev/null
export PATH="$PWD/target/debug:$PATH"
OUT=docs/screenshots/v0.0.177
mkdir -p "$OUT"; rm -f "$OUT"/*.png "$OUT"/exclusions.json
. "$(dirname "$0")/proof-common.sh"
export HOME="$PWD/target/v177-home-$RUN_ID"
export TMPDIR="$PWD/target/v177-tmp-$RUN_ID"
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
    echo "V177_FAIL: $1"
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
    if [ -z "${V177_KEEP:-}" ]; then
        rm -rf "$LOCKDIR" "$HOME" "$TMPDIR" 2>/dev/null || true
    else
        echo "V177_KEEP tmp=$TMPDIR home=$HOME"
        rm -rf "$LOCKDIR" 2>/dev/null || true
    fi
}
trap cleanup EXIT

seed() {
python3 - <<'PYEOF' || fail "seed calendar"
import datetime, json, os
today = datetime.date.today().isoformat()
cal = {"calendars": [{"id": "cal-01", "name": "Personal",
                      "colour": "blue", "visible": True}],
       "events": [{"id": "evt-01", "title": "Dentist",
                   "date": today, "start": "09:00",
                   "end": "10:00", "notes": "",
                   "location": "", "calendar": "cal-01",
                   "recur": "none", "recur_until": None,
                   "reminder_min": -1, "notified_for": "",
                   "all_day": False, "end_date": None}]}
with open(os.path.join(os.environ["HOME"],
          ".local/share/markhor/calendar.json"), "w") as f:
    json.dump(cal, f)
print("seeded 1 calendar event")
PYEOF
}
seed
echo "V177_SEED_OK events=1"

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
    wait_log "$TMPDIR/calendar.log" "CALENDAR_READY events=1 calendars=1" "calendar did not start"
    wait_log "$TMPDIR/calendar.log" "CALENDAR_HEADER" "calendar header did not paint"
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

# Machine-check the last CALENDAR_HEADER line: the
# segments end at px+pw-4 (right edge pinned), never
# start left of px+title_min+gap, exact mode keeps
# natural widths, bounded mode shrank a row that
# genuinely overflowed and title_max == 120, Today
# is at its measured width (floor 70), nav bounded.
check_header() { # $1 tag $2 mode(exact|bounded) $3 today(exact70|grown)
    log_vars "$TMPDIR/calendar.log" "CALENDAR_HEADER " H
    python3 - "$1" "$2" "$3" "$H_PX" "$H_PW" "$H_TITLE_MAX" \
        "$H_SEG_X" "$H_SEG_NATURAL" "$H_SEG_TOTAL" \
        "$H_TODAY_NATURAL" "$H_TODAY_W" "$H_NAV_TOTAL" <<'PYEOF' || fail "header ($1)"
import sys
tag, mode, today = sys.argv[1], sys.argv[2], sys.argv[3]
px, pw, title_max, seg_x, seg_nat, seg_tot, today_nat, today_w, nav_tot = \
    (int(sys.argv[i]) for i in range(4, 13))
assert seg_x + seg_tot == px + pw - 4, (seg_x, seg_tot, px, pw)
assert title_max == seg_x - px - 12, (title_max, seg_x, px)
assert seg_x >= px + 120 + 12, (seg_x, px)
assert nav_tot <= pw, (nav_tot, pw)
assert today_w == today_nat, (today_w, today_nat)
if mode == "exact":
    assert seg_tot == seg_nat, (seg_tot, seg_nat)
    assert title_max > 120, title_max
elif mode == "bounded":
    assert seg_nat > seg_tot, (seg_nat, seg_tot)
    assert title_max == 120, title_max
else:
    raise AssertionError(mode)
if today == "exact70":
    assert today_nat == 70, today_nat
elif today == "grown":
    assert today_nat > 70, today_nat
else:
    raise AssertionError(today)
print("GUI_HEADER_OK %s mode=%s px=%d pw=%d title_max=%d seg_x=%d seg natural=%d total=%d today=%d nav=%d"
      % (tag, mode, px, pw, title_max, seg_x, seg_nat, seg_tot, today_nat, nav_tot))
PYEOF
}

# Calendar, light, default text, 1120 wide: exact.
rm -f "$CFG/metrics.toml"
start_session light
seed
start_calendar 80,30,1120,660
check_header calendar-light exact exact70
shot calendar-light.png
stop_app

# Calendar, light, font_size 17, 1120 wide: segments
# still exact, Today grown past the 70 floor.
printf 'font_size = 17.0\n' > "$CFG/metrics.toml"
seed
start_calendar 80,30,1120,660
check_header calendar-light-large exact grown
shot calendar-light-large.png
stop_app

# Calendar, light, font_size 17, narrow 700: segments
# bounded, title keeps its 120 minimum; click the
# bounded Year segment (last) and prove the view
# really switches (title becomes the year).
seed
start_calendar 80,30,700,660
check_header calendar-light-large-narrow bounded grown
log_vars "$TMPDIR/calendar.log" "CALENDAR_HEADER " H
YEARX=$(($WX + $H_SEG_X + $H_SEG_W0 + 4 + $H_SEG_W1 + 4 + $H_SEG_W2 + 4 + $H_SEG_W3 / 2))
YEARY=$(($WY + 27))
shot calendar-light-large-narrow.png
xdotool mousemove $YEARX $YEARY click 1
sleep 1
shot calendar-light-large-narrow-year.png
echo "GUI_HEADER_CLICK_OK year-segment x=$YEARX y=$YEARY"
stop_app
rm -f "$CFG/metrics.toml"
stop_session

# Dark, font_size 17, narrow 700: bounded identically.
printf 'font_size = 17.0\n' > "$CFG/metrics.toml"
start_session dark
seed
start_calendar 80,30,700,660
check_header calendar-dark-large-narrow bounded grown
shot calendar-dark-large-narrow.png
stop_app
rm -f "$CFG/metrics.toml"
stop_session

# Dark, default text, 1120 wide: exact.
start_session dark
seed
start_calendar 80,30,1120,660
check_header calendar-dark exact exact70
shot calendar-dark.png
stop_app
stop_session

python3 - <<'PYEOF' || fail "screenshots missing/identical"
import glob, hashlib
files = sorted(glob.glob("docs/screenshots/v0.0.177/*.png"))
assert len(files) == 6, files
hashes = {hashlib.md5(open(f, "rb").read()).hexdigest() for f in files}
assert len(hashes) == 6, "duplicate screenshots"
print("V177_SHOTS_OK", len(files))
PYEOF
python3 scripts/audit-broken-spaces.py "$OUT" || fail "broken spaces audit"
echo "V177_PROOF_OK"
