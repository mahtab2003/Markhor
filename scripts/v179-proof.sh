#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# v179-proof.sh — v0.0.179 proof. The Calendar
# sidebar footer buttons (New Calendar fixed 128,
# Import/Export .ics fixed 100 each) ellipsised at
# font_size 17 in the fixed 236 sidebar. Now they
# are sized from measured labels floored at the
# calendar_new/footer_button_min_width tokens
# (default geometry exact), and the Import/Export
# pair stacks full-width when it no longer fits
# side by side, the calendars-list cap accounting
# for the taller footer.
#
# Deterministic gate: GUI under Xvfb 1280x720, seeded
# scratch HOME, light+dark, default + font_size 17,
# Calendar 1120 wide + narrow 700, with a real click
# on the stacked Export button proving it writes the
# .ics file. CALENDAR_FOOTER geometry is
# machine-checked at every capture. Captures
# docs/screenshots/v0.0.179/. PID-scoped cleanup.
set -e
cd "$(dirname "$0")/.."
export PATH="$HOME/.cargo/bin:$PWD/target/apt-tools/root/usr/bin:$PATH"
export LD_LIBRARY_PATH="$PWD/target/apt-tools/root/usr/lib/x86_64-linux-gnu${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}"
export CARGO_BUILD_JOBS=2 LIBRARY_PATH="$PWD/tools/lib"
export TMPDIR="$PWD/target/tmp-build"; mkdir -p "$TMPDIR"
cargo build 2>/dev/null
cargo build --examples 2>/dev/null
export PATH="$PWD/target/debug:$PATH"
OUT=docs/screenshots/v0.0.179
mkdir -p "$OUT"; rm -f "$OUT"/*.png "$OUT"/exclusions.json
. "$(dirname "$0")/proof-common.sh"
export HOME="$PWD/target/v179-home-$RUN_ID"
export TMPDIR="$PWD/target/v179-tmp-$RUN_ID"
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
    echo "V179_FAIL: $1"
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
    if [ -z "${V179_KEEP:-}" ]; then
        rm -rf "$LOCKDIR" "$HOME" "$TMPDIR" 2>/dev/null || true
    else
        echo "V179_KEEP tmp=$TMPDIR home=$HOME"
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
echo "V179_SEED_OK events=1"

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
    wait_log "$TMPDIR/calendar.log" "CALENDAR_FOOTER" "calendar footer did not paint"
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

# Machine-check the last CALENDAR_FOOTER line:
# exact = old geometry (128/100/100/208, unstacked);
# stacked = measured widths covered, pair full
# width, taller inset; fits = either, but bounded
# inside the sidebar and labels covered.
check_footer() { # $1 tag $2 mode(exact|stacked|fits)
    log_vars "$TMPDIR/calendar.log" "CALENDAR_FOOTER " F
    python3 - "$1" "$2" "$F_SW" "$F_AVAIL" "$F_NEW_W" \
        "$F_IMPORT_W" "$F_EXPORT_W" "$F_EVENT_W" \
        "$F_STACKED" "$F_FOOT_INSET" "$F_NEW_MEASURED" \
        "$F_IMPORT_MEASURED" "$F_EXPORT_MEASURED" <<'PYEOF' || fail "footer ($1)"
import sys
tag, mode = sys.argv[1], sys.argv[2]
(sw, avail, new_w, import_w, export_w, event_w, stacked,
 foot_inset, new_m, import_m, export_m) = \
    (int(sys.argv[i]) for i in range(3, 14))
assert avail == sw - 28, (avail, sw)
assert 0 <= new_w <= avail and event_w == avail
# Labels whole: button widths cover measured labels.
assert new_w >= new_m, (new_w, new_m)
assert import_w >= import_m, (import_w, import_m)
assert export_w >= export_m, (export_w, export_m)
if stacked:
    assert import_w == avail and export_w == avail
    assert foot_inset == 82 + 26 + 12, foot_inset
else:
    assert import_w + 8 + export_w <= avail
    assert foot_inset == 82, foot_inset
if mode == "exact":
    assert (new_w, import_w, export_w, event_w, stacked) == \
        (128, 100, 100, 208, 0), (new_w, import_w, export_w, stacked)
elif mode == "stacked":
    assert stacked == 1
    assert new_w > 128, new_w
elif mode != "fits":
    raise AssertionError(mode)
print("GUI_FOOTER_OK %s mode=%s sw=%d avail=%d new=%d/%d "
      "import=%d/%d export=%d/%d stacked=%d foot_inset=%d"
      % (tag, mode, sw, avail, new_w, new_m, import_w,
         import_m, export_w, export_m, stacked, foot_inset))
PYEOF
}

# Calendar, light, default text, 1120 wide: exact.
rm -f "$CFG/metrics.toml"
start_session light
seed
start_calendar 80,30,1120,660
check_footer calendar-light exact
shot calendar-light.png
stop_app

# Calendar, light, font_size 17, 1120 wide: stacked.
printf 'font_size = 17.0\n' > "$CFG/metrics.toml"
seed
start_calendar 80,30,1120,660
check_footer calendar-light-large stacked
shot calendar-light-large.png
stop_app

# Calendar, light, font_size 17, narrow 700: stacked;
# click the stacked Export button and prove the .ics
# file is written (button fully clickable).
seed
rm -f "$HOME/markhor-calendar.ics"
start_calendar 80,30,700,660
check_footer calendar-light-large-narrow stacked
shot calendar-light-large-narrow.png
log_vars "$TMPDIR/calendar.log" "CALENDAR_FOOTER " F
EXPX=$(($WX + 14 + $F_EXPORT_W / 2))
EXPY=$(($WY + $F_EXPORT_Y + 13))
xdotool mousemove $EXPX $EXPY click 1
i=0
while [ $i -lt 20 ] && [ ! -s "$HOME/markhor-calendar.ics" ]; do
    sleep 0.5; i=$((i + 1))
done
[ -s "$HOME/markhor-calendar.ics" ] || fail "export click wrote no .ics"
grep -q "BEGIN:VCALENDAR" "$HOME/markhor-calendar.ics" || fail "export .ics malformed"
sleep 1
shot calendar-light-large-narrow-exported.png
echo "GUI_FOOTER_CLICK_OK export x=$EXPX y=$EXPY"
stop_app
rm -f "$CFG/metrics.toml"
stop_session

# Dark, font_size 17, narrow 700: stacked identically.
printf 'font_size = 17.0\n' > "$CFG/metrics.toml"
start_session dark
seed
start_calendar 80,30,700,660
check_footer calendar-dark-large-narrow stacked
shot calendar-dark-large-narrow.png
stop_app
rm -f "$CFG/metrics.toml"
stop_session

# Dark, default text, 1120 wide: exact.
start_session dark
seed
start_calendar 80,30,1120,660
check_footer calendar-dark exact
shot calendar-dark.png
stop_app
stop_session

python3 - <<'PYEOF' || fail "screenshots missing/identical"
import glob, hashlib
files = sorted(glob.glob("docs/screenshots/v0.0.179/*.png"))
assert len(files) == 6, files
hashes = {hashlib.md5(open(f, "rb").read()).hexdigest() for f in files}
assert len(hashes) == 6, "duplicate screenshots"
print("V179_SHOTS_OK", len(files))
PYEOF
python3 scripts/audit-broken-spaces.py "$OUT" || fail "broken spaces audit"
echo "V179_PROOF_OK"
