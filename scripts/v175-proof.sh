#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# v175-proof.sh — v0.0.175 proof. The Contacts editor
# label column was a fixed 110 px with labels drawn
# unbounded, so at font_size 17 "First name" touched
# the field box; the Calendar event editor had the
# same class at a fixed 96 px ("Repeat until" ran
# under the field). Both now use the appkit measured
# form_label_column: widest label + spacing_md gap,
# floored at the *_label_column_min_width token
# (default geometry exact), clamped to keep
# form_field_min_width of field in a narrow pane
# with labels ellipsising into label_max.
#
# Deterministic gate: GUI under Xvfb 1280x720, seeded
# scratch HOME, light+dark, default + font_size 17,
# Contacts 900 wide + narrow 560 (clamp), Calendar
# event editor opened via the real New Event button.
# CONTACTS_LABEL_COL / CALENDAR_LABEL_COL geometry is
# machine-checked at every capture. Captures
# docs/screenshots/v0.0.175/. PID-scoped cleanup.
set -e
cd "$(dirname "$0")/.."
export PATH="$HOME/.cargo/bin:$PWD/target/apt-tools/root/usr/bin:$PATH"
export LD_LIBRARY_PATH="$PWD/target/apt-tools/root/usr/lib/x86_64-linux-gnu${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}"
export CARGO_BUILD_JOBS=2 LIBRARY_PATH="$PWD/tools/lib"
export TMPDIR="$PWD/target/tmp-build"; mkdir -p "$TMPDIR"
cargo build 2>/dev/null
cargo build --examples 2>/dev/null
export PATH="$PWD/target/debug:$PATH"
OUT=docs/screenshots/v0.0.175
mkdir -p "$OUT"; rm -f "$OUT"/*.png "$OUT"/exclusions.json
. "$(dirname "$0")/proof-common.sh"
export HOME="$PWD/target/v175-home-$RUN_ID"
export TMPDIR="$PWD/target/v175-tmp-$RUN_ID"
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
    echo "V175_FAIL: $1"
    tail -30 "$TMPDIR/session.log" 2>/dev/null || true
    tail -30 "$TMPDIR/contacts.log" 2>/dev/null || true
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
    if [ -z "${V175_KEEP:-}" ]; then
        rm -rf "$LOCKDIR" "$HOME" "$TMPDIR" 2>/dev/null || true
    else
        echo "V175_KEEP tmp=$TMPDIR home=$HOME"
        rm -rf "$LOCKDIR" 2>/dev/null || true
    fi
}
trap cleanup EXIT

seed() {
python3 - <<'PYEOF' || fail "seed contacts"
import json, os
contacts = [
    {"id": "c-ada", "first": "Ada", "last": "Lovelace",
     "phones": ["555-0102"], "emails": ["ada@example.com"],
     "address": "12 Analytical Way", "birthday": "1815-12-10",
     "org": "Analytical Engines", "notes": "First programmer"},
    {"id": "c-grace", "first": "Grace", "last": "Hopper",
     "phones": ["555-0103"], "emails": [], "address": "",
     "birthday": "", "org": "", "notes": ""},
    {"id": "c-zulu", "first": "Zulu", "last": "Zed",
     "phones": ["555-0140"], "emails": [], "address": "",
     "birthday": "", "org": "", "notes": ""},
]
store = {"groups": [], "sort": "first", "contacts": contacts}
path = os.path.join(os.environ["HOME"],
                    ".local/share/markhor/contacts.json")
with open(path, "w") as f:
    json.dump(store, f)
print("seeded 3 contacts")
import datetime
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
PYEOF
}
seed
markhor-contacts --list | grep -q "CONTACTS_LIST_OK count=3" || fail "contacts store unreadable"
echo "V175_SEED_OK contacts=3"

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
    WID=$(xdotool search --class Markhor-contacts | head -1)
    [ -n "$WID" ] || WID=$(xdotool search --class markhor-contacts | head -1)
    [ -n "$WID" ] || fail "contacts window not found"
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
start_contacts() { # $1 geometry
    : > "$TMPDIR/contacts.log"
    MARKHOR_CONTACTS_GEOMETRY=$1 markhor-contacts >"$TMPDIR/contacts.log" 2>&1 &
    APP_PID=$!
    wait_log "$TMPDIR/contacts.log" "CONTACTS_READY count=3" "contacts did not start"
    sleep 1
    win_xy
    # Select Ada (first row, list top 110, pitch 52).
    xdotool mousemove $(($WX + 120)) $(($WY + 133)) click 1
    sleep 1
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

# Machine-check the last label-column log line:
# label box + spacing_md gap never crosses the field,
# column + field fills the pane, and the mode holds
# (floor = old fixed column exact; grow = column past
# the floor with the widest label fully inside
# label_max; clamp = field at its 160 minimum with
# labels ellipsising).
check_label_col() { # $1 tag $2 logfile $3 prefix $4 pane_w $5 floor $6 mode
    log_vars "$2" "$3" L
    python3 - "$1" "$4" "$5" "$6" "$L_WIDEST" "$L_COL" \
        "$L_LABEL_MAX" "$L_FIELD_W" <<'PYEOF' || fail "label column ($1)"
import sys
tag, pane, floor, mode = sys.argv[1], int(sys.argv[2]), int(sys.argv[3]), sys.argv[4]
widest, col, label_max, field_w = (int(sys.argv[i]) for i in range(5, 9))
assert label_max + 12 <= col, (label_max, col)
assert col + field_w == pane, (col, field_w, pane)
if mode == "floor":
    assert col == floor, (col, floor)
    assert widest <= label_max, (widest, label_max)
elif mode == "grow":
    assert col > floor, (col, floor)
    assert widest <= label_max, (widest, label_max)
    assert col == widest + 12, (col, widest)
elif mode == "clamp":
    assert field_w == 160, field_w
    assert label_max < widest, (label_max, widest)
else:
    raise AssertionError(mode)
print("GUI_LABEL_COL_OK %s widest=%d col=%d label_max=%d field_w=%d mode=%s"
      % (tag, widest, col, label_max, field_w, mode))
PYEOF
}
start_calendar() {
    : > "$TMPDIR/calendar.log"
    MARKHOR_CALENDAR_GEOMETRY=190,60,900,572 markhor-calendar >"$TMPDIR/calendar.log" 2>&1 &
    APP_PID=$!
    wait_log "$TMPDIR/calendar.log" "CALENDAR_READY events=1 calendars=1" "calendar did not start"
    sleep 1
    WID=$(xdotool search --class Markhor-calendar | head -1)
    [ -n "$WID" ] || WID=$(xdotool search --class markhor-calendar | head -1)
    [ -n "$WID" ] || fail "calendar window not found"
    WX=$(xwininfo -id "$WID" | awk '/Absolute upper-left X/ {print $4}')
    WY=$(xwininfo -id "$WID" | awk '/Absolute upper-left Y/ {print $4}')
    WH=$(xwininfo -id "$WID" | awk '/Height:/ {print $2}')
    # Real New Event button (14, h-44, 208 wide).
    xdotool mousemove $(($WX + 118)) $(($WY + $WH - 31)) click 1
    sleep 1
    wait_log "$TMPDIR/calendar.log" "CALENDAR_LABEL_COL" "event editor did not open"
}

# Contacts, light, default text: old 110 column exact.
rm -f "$CFG/metrics.toml"
start_session light
seed
start_contacts 190,60,900,572
check_label_col contacts-light "$TMPDIR/contacts.log" "CONTACTS_LABEL_COL " 552 110 floor
shot contacts-light.png
stop_app

# Contacts, light, font_size 17: column grows so
# "First name" clears the field by spacing_md.
printf 'font_size = 17.0\n' > "$CFG/metrics.toml"
seed
start_contacts 190,60,900,572
check_label_col contacts-light-large "$TMPDIR/contacts.log" "CONTACTS_LABEL_COL " 552 110 grow
shot contacts-light-large.png
stop_app

# Contacts, light, font_size 17, narrow 560: column
# clamps, field keeps 160, labels ellipsise.
seed
start_contacts 190,60,560,572
check_label_col contacts-light-large-narrow "$TMPDIR/contacts.log" "CONTACTS_LABEL_COL " 212 110 clamp
shot contacts-light-large-narrow.png
stop_app

# Calendar event editor, light, font_size 17: column
# grows past the old 96 ("Repeat until" clear).
seed
start_calendar
check_label_col calendar-light-large "$TMPDIR/calendar.log" "CALENDAR_LABEL_COL " 416 96 grow
shot calendar-light-large.png
stop_app
rm -f "$CFG/metrics.toml"

# Calendar event editor, light, default: old 96 exact.
seed
start_calendar
check_label_col calendar-light "$TMPDIR/calendar.log" "CALENDAR_LABEL_COL " 416 96 floor
shot calendar-light.png
stop_app
stop_session

# Dark, font_size 17: both editors grow identically.
printf 'font_size = 17.0\n' > "$CFG/metrics.toml"
start_session dark
seed
start_contacts 190,60,900,572
check_label_col contacts-dark-large "$TMPDIR/contacts.log" "CONTACTS_LABEL_COL " 552 110 grow
shot contacts-dark-large.png
stop_app
seed
start_calendar
check_label_col calendar-dark-large "$TMPDIR/calendar.log" "CALENDAR_LABEL_COL " 416 96 grow
shot calendar-dark-large.png
stop_app
rm -f "$CFG/metrics.toml"
stop_session

# Dark, default text, Contacts floor geometry.
start_session dark
seed
start_contacts 190,60,900,572
check_label_col contacts-dark "$TMPDIR/contacts.log" "CONTACTS_LABEL_COL " 552 110 floor
shot contacts-dark.png
stop_app
stop_session

python3 - <<'PYEOF' || fail "screenshots missing/identical"
import glob, hashlib
files = sorted(glob.glob("docs/screenshots/v0.0.175/*.png"))
assert len(files) == 8, files
hashes = {hashlib.md5(open(f, "rb").read()).hexdigest() for f in files}
assert len(hashes) == 8, "duplicate screenshots"
print("V175_SHOTS_OK", len(files))
PYEOF
python3 scripts/audit-broken-spaces.py "$OUT" || fail "broken spaces audit"
echo "V175_PROOF_OK"
