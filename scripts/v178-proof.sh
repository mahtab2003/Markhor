#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# v178-proof.sh — v0.0.178 proof. The Calendar Year
# view kept natural mini-month type whatever the
# cell size, so at narrow widths / font_size 17
# month names and weekday letters ellipsised and
# two-digit day numbers collided across cells and
# rows. Now the mini-month type scales down from
# measured widths to fit block/cell, floored at
# calendar_year_min_font_size, exact at default.
#
# Deterministic gate: GUI under Xvfb 1280x720, seeded
# scratch HOME, light+dark, default + font_size 17,
# Calendar 1120 wide (exact) + narrow 700 (scaled),
# Year view reached by a real click on the Year
# segment, with a real click on a bounded day cell
# proving it opens that day. CALENDAR_YEAR geometry
# is machine-checked at every capture. Captures
# docs/screenshots/v0.0.178/. PID-scoped cleanup.
set -e
cd "$(dirname "$0")/.."
export PATH="$HOME/.cargo/bin:$PWD/target/apt-tools/root/usr/bin:$PATH"
export LD_LIBRARY_PATH="$PWD/target/apt-tools/root/usr/lib/x86_64-linux-gnu${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}"
export CARGO_BUILD_JOBS=2 LIBRARY_PATH="$PWD/tools/lib"
export TMPDIR="$PWD/target/tmp-build"; mkdir -p "$TMPDIR"
cargo build 2>/dev/null
cargo build --examples 2>/dev/null
export PATH="$PWD/target/debug:$PATH"
OUT=docs/screenshots/v0.0.178
mkdir -p "$OUT"; rm -f "$OUT"/*.png "$OUT"/exclusions.json
. "$(dirname "$0")/proof-common.sh"
export HOME="$PWD/target/v178-home-$RUN_ID"
export TMPDIR="$PWD/target/v178-tmp-$RUN_ID"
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
    echo "V178_FAIL: $1"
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
    if [ -z "${V178_KEEP:-}" ]; then
        rm -rf "$LOCKDIR" "$HOME" "$TMPDIR" 2>/dev/null || true
    else
        echo "V178_KEEP tmp=$TMPDIR home=$HOME"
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
echo "V178_SEED_OK events=1"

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

# Click the Year segment (geometry from the last
# CALENDAR_HEADER line) and wait for the Year paint.
open_year() {
    log_vars "$TMPDIR/calendar.log" "CALENDAR_HEADER " H
    YEARX=$(($WX + $H_SEG_X + $H_SEG_W0 + 4 + $H_SEG_W1 + 4 + $H_SEG_W2 + 4 + $H_SEG_W3 / 2))
    YEARY=$(($WY + 27))
    xdotool mousemove $YEARX $YEARY click 1
    wait_log "$TMPDIR/calendar.log" "CALENDAR_YEAR " "year view did not paint"
    sleep 1
    win_xy
}

# Machine-check the last CALENDAR_YEAR line: type
# never above natural, scaled widths fit their
# block/cell, day type within the cell height.
# exact = natural sizes kept; scaled = heading and
# day genuinely shrank; fits = either, but bounded.
check_year() { # $1 tag $2 mode(exact|scaled|fits)
    log_vars "$TMPDIR/calendar.log" "CALENDAR_YEAR " Y
    python3 - "$1" "$2" "$Y_PW" "$Y_BLOCK_W" "$Y_CELL_W" \
        "$Y_CELL_H" "$Y_MONTH_W" "$Y_WEEKDAY_W" "$Y_DAY_W" \
        "$Y_HEADING_NAT" "$Y_CAPTION_NAT" "$Y_DAY_NAT" \
        "$Y_HEADING" "$Y_CAPTION" "$Y_DAY" <<'PYEOF' || fail "year ($1)"
import sys
tag, mode = sys.argv[1], sys.argv[2]
(pw, block_w, cell_w, cell_h, month_w, weekday_w, day_w,
 h_nat, c_nat, d_nat, heading, caption, day) = \
    (int(sys.argv[i]) for i in range(3, 16))
assert heading <= h_nat and caption <= c_nat and day <= d_nat
assert heading >= 80 and caption >= 80 and day >= 80
# Scaled measured widths fit (x10 rounding slack).
assert month_w * heading <= (block_w + 1) * h_nat, (month_w, heading, block_w)
assert weekday_w * caption <= (cell_w + 1) * c_nat, (weekday_w, caption, cell_w)
assert day_w * day <= (cell_w + 1) * d_nat, (day_w, day, cell_w)
assert day <= (cell_h - 4) * 10 + 5, (day, cell_h)
if mode == "exact":
    assert (heading, caption, day) == (h_nat, c_nat, d_nat), \
        (heading, caption, day, h_nat, c_nat, d_nat)
elif mode == "scaled":
    assert heading < h_nat, (heading, h_nat)
    assert day < d_nat, (day, d_nat)
elif mode != "fits":
    raise AssertionError(mode)
print("GUI_YEAR_OK %s mode=%s pw=%d block_w=%d cell=%dx%d "
      "fonts heading=%d/%d caption=%d/%d day=%d/%d"
      % (tag, mode, pw, block_w, cell_w, cell_h,
         heading, h_nat, caption, c_nat, day, d_nat))
PYEOF
}

# Calendar, light, default text, 1120 wide: exact.
rm -f "$CFG/metrics.toml"
start_session light
seed
start_calendar 80,30,1120,660
open_year
check_year calendar-light-year exact
shot calendar-light-year.png
stop_app

# Calendar, light, font_size 17, 1120 wide: bounded.
printf 'font_size = 17.0\n' > "$CFG/metrics.toml"
seed
start_calendar 80,30,1120,660
open_year
check_year calendar-light-large-year fits
shot calendar-light-large-year.png
stop_app

# Calendar, light, font_size 17, narrow 700: type
# scaled to the cells; click a bounded day cell in
# the January mini-month and prove it opens Day.
seed
start_calendar 80,30,700,660
open_year
check_year calendar-light-large-narrow-year scaled
shot calendar-light-large-narrow-year.png
log_vars "$TMPDIR/calendar.log" "CALENDAR_YEAR " Y
DAYX=$(($WX + $Y_PX + 3 * $Y_CELL_W + $Y_CELL_W / 2))
DAYY=$(($WY + $Y_GY + $Y_HEADER_H + $Y_WD_H + $Y_CELL_H + $Y_CELL_H / 2))
xdotool mousemove $DAYX $DAYY click 1
wait_log "$TMPDIR/calendar.log" "CALENDAR_VIEW view=day" "day cell click did not open Day"
sleep 1
shot calendar-light-large-narrow-day.png
echo "GUI_YEAR_CLICK_OK day-cell x=$DAYX y=$DAYY"
stop_app
rm -f "$CFG/metrics.toml"
stop_session

# Dark, font_size 17, narrow 700: scaled identically.
printf 'font_size = 17.0\n' > "$CFG/metrics.toml"
start_session dark
seed
start_calendar 80,30,700,660
open_year
check_year calendar-dark-large-narrow-year scaled
shot calendar-dark-large-narrow-year.png
stop_app
rm -f "$CFG/metrics.toml"
stop_session

# Dark, default text, 1120 wide: exact.
start_session dark
seed
start_calendar 80,30,1120,660
open_year
check_year calendar-dark-year exact
shot calendar-dark-year.png
stop_app
stop_session

python3 - <<'PYEOF' || fail "screenshots missing/identical"
import glob, hashlib
files = sorted(glob.glob("docs/screenshots/v0.0.178/*.png"))
assert len(files) == 6, files
hashes = {hashlib.md5(open(f, "rb").read()).hexdigest() for f in files}
assert len(hashes) == 6, "duplicate screenshots"
print("V178_SHOTS_OK", len(files))
PYEOF
python3 scripts/audit-broken-spaces.py "$OUT" || fail "broken spaces audit"
echo "V178_PROOF_OK"
