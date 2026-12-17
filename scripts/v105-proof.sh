#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# v105-proof.sh — v0.0.105 proof: Calendar search
# results scroll to every match.
#
# Audit: the results list painted rows until ry
# passed h - 70 and broke, with no scrollbar or wheel
# handling for the list, so matches past the viewport
# were unreachable there (rows are clickable and open
# the editor; Enter opens the first result only).
# v0.0.105 scrolls every match in pixel units inside
# the same list area under the fixed result-count
# header, clipped to it: gutter thumb per
# scrollbar_visibility, shared appkit math, thumb
# drag (grab preserved), track click per
# scrollbar_click before the other hits, wheel over
# the list only, clamped at both ends, reset when
# the query/results change or search closes,
# retained-scene fingerprint carries the offset.
#
# Deterministic gate: GUI under Xvfb, seeded scratch
# HOME with 24 events matching "zqxw" today (last
# "Zqxw last match"). At 980x620 the list is x=260
# w=696 y=126 h=450, content 1194, max offset 744,
# gutter track x=961: wheel outside the list scrolls
# nothing, wheel over it 1 notch reaches offset 50
# (one row pitch), thumb drag reaches max 744 with
# the last match painted at the list bottom (light +
# dark captures docs/screenshots/v0.0.105/), track
# click pages back a list (744 -> 294), closing and
# reopening search resets the offset, wheel clamps
# at both ends, and clicking the last match at max
# offset opens its editor. PID-scoped cleanup.
set -e
cd "$(dirname "$0")/.."
export PATH="$HOME/.cargo/bin:$PWD/target/apt-tools/root/usr/bin:$PATH"
export LD_LIBRARY_PATH="$PWD/target/apt-tools/root/usr/lib/x86_64-linux-gnu${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}"
export CARGO_BUILD_JOBS=2 LIBRARY_PATH="$PWD/tools/lib"
export TMPDIR="$PWD/target/tmp-build"; mkdir -p "$TMPDIR"
cargo build 2>/dev/null
cargo build --examples 2>/dev/null
export PATH="$PWD/target/debug:$PATH"
OUT=docs/screenshots/v0.0.105
mkdir -p "$OUT"; rm -f "$OUT"/*.png "$OUT"/exclusions.json
. "$(dirname "$0")/proof-common.sh"
export HOME="$PWD/target/v105-home-$RUN_ID"
export TMPDIR="$PWD/target/v105-tmp-$RUN_ID"
rm -rf "$HOME" "$TMPDIR"
mkdir -p "$HOME/.config/markhor" "$HOME/Desktop" "$HOME/Documents" \
  "$HOME/Downloads" "$HOME/Pictures" "$HOME/Music" \
  "$HOME/.local/share/markhor" "$TMPDIR"
printf 'comp_mode = "on"\n' > "$HOME/.config/markhor/wm.toml"
python3 - "$HOME" <<'PYEOF'
import datetime, json, os, sys
home = sys.argv[1]
today = datetime.date.today().isoformat()
def ev(i, title, start, end):
    return {"id": "evt-%d" % i, "title": title, "date": today,
            "start": start, "end": end, "notes": "", "location": "",
            "calendar": "home", "recur": "none", "recur_until": None,
            "reminder_min": -1, "notified_for": "",
            "all_day": False, "end_date": None}
events = []
for i in range(24):
    title = "Zqxw last match" if i == 23 else "Zqxw match %d of 24" % (i + 1)
    events.append(ev(i + 1, title, "%02d:00" % i, "%02d:45" % i))
store = {"calendars": [{"id": "home", "name": "Home",
                        "colour": "blue", "visible": True}],
         "events": events}
with open(os.path.join(home, ".local/share/markhor/calendar.json"), "w") as f:
    json.dump(store, f)
print("V105_SEED_OK events=24 matches=24 last=Zqxw-last-match date=" + today)
PYEOF
export XDG_RUNTIME_DIR="$TMPDIR/run"; mkdir -p "$XDG_RUNTIME_DIR"; chmod 700 "$XDG_RUNTIME_DIR"
export SDL_AUDIODRIVER=dummy
fail() {
    echo "V105_FAIL: $1"
    tail -20 "$TMPDIR/session.log" 2>/dev/null || true
    tail -30 "$TMPDIR/calendar.log" 2>/dev/null || true
    exit 1
}
kill_pid() { [ -n "${1:-}" ] && kill "$1" 2>/dev/null || true; }
stop_session() {
    if [ -n "${SES_PID:-}" ]; then
        for c in $(pgrep -P "$SES_PID" 2>/dev/null || true); do kill_pid "$c"; done
        kill_pid "$SES_PID"; SES_PID=""
    fi
    kill_pid "${CAL_PID:-}"; CAL_PID=""
    sleep 1
}
cleanup() {
    stop_session
    kill_pid "${_XV:-}"; kill_pid "${DBUS_PID:-}"
    if [ -z "${V105_KEEP:-}" ]; then
        rm -rf "$LOCKDIR" "$HOME" "$TMPDIR" 2>/dev/null || true
    else
        echo "V105_KEEP tmp=$TMPDIR home=$HOME"
        rm -rf "$LOCKDIR" 2>/dev/null || true
    fi
}
trap cleanup EXIT

Xvfb $DISP -screen 0 1280x800x24 >/dev/null 2>&1 &
_XV=$!; sleep 1; export DISPLAY=$DISP
eval "$(dbus-daemon --session --fork --print-address=1 --print-pid=1 | awk 'NR==1{print "DBUS_SESSION_BUS_ADDRESS="$1} NR==2{print "DBUS_PID="$1}')"
export DBUS_SESSION_BUS_ADDRESS

# List client coords at 980x620: list x=260 w=696
# y=126 h=450, gutter track x=961..967, content
# 1194, max offset 744; at max the last row (Zqxw
# last match) bottom sits exactly at the list bottom.
click_rel() { xdotool mousemove $(($WX + $1)) $(($WY + $2)) click 1; sleep "${3:-1}"; }
last_offset() {
    grep "$2" "$1" | tail -1 | sed -n 's/.*offset=\([0-9]*\).*/\1/p'
}
type_query() {
    click_rel 120 28 0.8
    xdotool type --delay 60 zqxw; sleep 1
}

start_calendar() { # $1 mode
    printf 'mode = "%s"\n' "$1" > "$HOME/.config/markhor/theme.toml"
    : > "$TMPDIR/session.log"
    markhor-session >"$TMPDIR/session.log" 2>&1 &
    SES_PID=$!
    sleep 5
    grep -q "SESSION_STARTED" "$TMPDIR/session.log" || fail "session did not start ($1)"
    : > "$TMPDIR/calendar.log"
    MARKHOR_CALENDAR_GEOMETRY=110,70,980,620 markhor-calendar >"$TMPDIR/calendar.log" 2>&1 &
    CAL_PID=$!
    sleep 3
    grep -q "CALENDAR_READY events=24" "$TMPDIR/calendar.log" \
      || fail "calendar did not start ($1): $(tail -3 "$TMPDIR/calendar.log")"
    CWID=$(xdotool search --class markhor-calendar | head -1)
    [ -n "$CWID" ] || CWID=$(xdotool search --name "^Calendar$" | head -1)
    [ -n "$CWID" ] || fail "calendar window not found ($1)"
    WX=$(xwininfo -id "$CWID" | awk '/Absolute upper-left X/ {print $4}')
    WY=$(xwininfo -id "$CWID" | awk '/Absolute upper-left Y/ {print $4}')
    type_query
    echo "SEARCH_WINDOW x=$WX y=$WY list_y=126 list_h=450 track_x=961 max=744"
    sleep 1
}

run_mode() { # $1 mode, $2 shot
    start_calendar "$1"
    # Wheel outside the list (sidebar) scrolls nothing.
    xdotool mousemove $(($WX + 100)) $(($WY + 300))
    xdotool click 4; sleep 0.5
    N=$(grep -c "^CALENDAR_SEARCH_SCROLL " "$TMPDIR/calendar.log" || true)
    [ "$N" = "0" ] || fail "wheel outside list scrolled ($N, $1)"
    # Wheel over the list: one row pitch to offset 50.
    xdotool mousemove $(($WX + 600)) $(($WY + 300))
    xdotool click 4; sleep 0.8
    WOFF=$(last_offset "$TMPDIR/calendar.log" "^CALENDAR_SEARCH_SCROLL offset=")
    [ "$WOFF" = "50" ] || fail "wheel to offset 50 (offset=$WOFF, $1)"
    grep -q "^CALENDAR_SEARCH_SCROLL offset=50 max=744 results=24$" \
      "$TMPDIR/calendar.log" || fail "wheel max/results ($1)"
    echo "GUI_SEARCH_WHEEL_OK $1 offset=50 max=744"
    # Drag the thumb to the bottom: offset reaches max
    # 744, last match painted at the list bottom.
    THUMB_Y=$(python3 -c "
max_off = 744
thumb_h = max(28, 450 * 450 // (max_off + 450))
print(126 + (450 - thumb_h) * 50 // max_off + 10)")
    xdotool mousemove $(($WX + 964)) $(($WY + $THUMB_Y)) mousedown 1; sleep 0.5
    grep -q "CALENDAR_SEARCH_SB_DRAG_BEGIN offset=50 max=744 " \
      "$TMPDIR/calendar.log" || fail "drag begin at 50, no jump ($1)"
    xdotool mousemove $(($WX + 964)) $(($WY + 600)); sleep 0.4
    xdotool mouseup 1; sleep 0.8
    grep -q "^CALENDAR_SEARCH_SB_DRAG_END offset=744 max=744" \
      "$TMPDIR/calendar.log" || fail "drag end at max 744 ($1)"
    sh scripts/ov-capture.sh "$OUT/$2" || fail "capture ($1)"
    echo "GUI_SEARCH_SB_DRAG_OK $1 offset=max=744 last-match-at-list-bottom"
    # Track click above the thumb pages back a list
    # (744 -> 294).
    click_rel 964 140 1
    TOFF=$(last_offset "$TMPDIR/calendar.log" "^CALENDAR_SEARCH_SB_TRACK offset=")
    [ "$TOFF" = "294" ] \
      || fail "track page back (744 -> $TOFF, $1)"
    # Closing search (Escape in the field) and
    # reopening the same query resets: one wheel
    # notch lands at 50, not 294 + 50.
    click_rel 120 28 0.8
    xdotool key Escape; sleep 0.8
    type_query
    xdotool mousemove $(($WX + 600)) $(($WY + 300))
    xdotool click 4; sleep 0.8
    ROFF=$(last_offset "$TMPDIR/calendar.log" "^CALENDAR_SEARCH_SCROLL offset=")
    [ "$ROFF" = "50" ] || fail "search reopen reset (offset=$ROFF, $1)"
    # Wheel clamps at both ends: up past the top,
    # down past the bottom.
    xdotool click --repeat 3 --delay 60 5; sleep 0.8
    WTOP=$(last_offset "$TMPDIR/calendar.log" "^CALENDAR_SEARCH_SCROLL offset=")
    [ "$WTOP" = "0" ] || fail "wheel clamps at top (offset=$WTOP, $1)"
    xdotool click --repeat 20 --delay 60 4; sleep 0.8
    WBOT=$(last_offset "$TMPDIR/calendar.log" "^CALENDAR_SEARCH_SCROLL offset=")
    [ "$WBOT" = "744" ] || fail "wheel clamps at bottom (offset=$WBOT, $1)"
    echo "GUI_SEARCH_TRACK_OK $1 page-back reopen-reset clamped-both-ends"
    # The last match is openable, not just painted:
    # click its row at max offset (row y 532..576)
    # and its editor opens.
    click_rel 600 554 1
    grep -q "^CALENDAR_EVENT_OPEN id=evt-24 " "$TMPDIR/calendar.log" \
      || fail "last match did not open ($1)"
    xdotool key Escape; sleep 0.8
    echo "GUI_SEARCH_OPEN_OK $1 last-match evt-24 editor opened"
    kill_pid "$CAL_PID"; CAL_PID=""; sleep 0.5
    stop_session
}

run_mode light "light-calendar-search.png"
run_mode dark "dark-calendar-search.png"

python3 - <<'PYEOF' || fail "screenshots missing/identical"
import glob, hashlib
files = sorted(glob.glob("docs/screenshots/v0.0.105/*.png"))
assert len(files) == 2, files
hashes = {hashlib.md5(open(f, "rb").read()).hexdigest() for f in files}
assert len(hashes) == 2, "duplicate screenshots"
print("V105_SHOTS_OK", len(files))
PYEOF
python3 scripts/audit-broken-spaces.py "$OUT" || fail "broken spaces audit"
echo "V105_PROOF_OK"
