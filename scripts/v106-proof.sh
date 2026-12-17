#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# v106-proof.sh — v0.0.106 proof: Calendar Week view
# timed grid scrolls to every timed event.
#
# Audit: draw_week painted timed cards per column
# until ey + 44 passed the column bottom and broke,
# with no scrollbar, wheel or "+N more" summary for
# the column, so timed events past the column bottom
# were unreachable in Week view. v0.0.106 scrolls the
# whole timed grid as one under the fixed day
# headers + all-day row (macOS week behaviour, one
# gutter thumb, columns stay aligned) in pixel units,
# clipped to the timed area: gutter thumb per
# scrollbar_visibility, shared appkit math, thumb
# drag (grab preserved), track click per
# scrollbar_click before the other hits, wheel over
# the timed area only, clamped at both ends, reset
# on week/view change, retained-scene fingerprint
# carries the offset.
#
# Deterministic gate: GUI under Xvfb, seeded scratch
# HOME with today holding 20 timed events (last
# "Zqxw last"). At 980x620 the timed area is x=260
# w=696 y=160 h=416, content 954, max offset 538,
# gutter track x=961: wheel outside the timed area
# scrolls nothing, wheel over it 1 notch reaches
# offset 48 (one card pitch), thumb drag reaches
# max 538 with the last event painted at the column
# bottom (light + dark captures
# docs/screenshots/v0.0.106/), track click pages
# back a page (538 -> 122), a view switch resets
# the offset, wheel clamps at both ends, and
# clicking the last event at max offset opens its
# editor. PID-scoped cleanup.
set -e
cd "$(dirname "$0")/.."
export PATH="$HOME/.cargo/bin:$PWD/target/apt-tools/root/usr/bin:$PATH"
export LD_LIBRARY_PATH="$PWD/target/apt-tools/root/usr/lib/x86_64-linux-gnu${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}"
export CARGO_BUILD_JOBS=2 LIBRARY_PATH="$PWD/tools/lib"
export TMPDIR="$PWD/target/tmp-build"; mkdir -p "$TMPDIR"
cargo build 2>/dev/null
cargo build --examples 2>/dev/null
export PATH="$PWD/target/debug:$PATH"
OUT=docs/screenshots/v0.0.106
mkdir -p "$OUT"; rm -f "$OUT"/*.png "$OUT"/exclusions.json
. "$(dirname "$0")/proof-common.sh"
export HOME="$PWD/target/v106-home-$RUN_ID"
export TMPDIR="$PWD/target/v106-tmp-$RUN_ID"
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
for i in range(20):
    title = "Zqxw last" if i == 19 else "Timed %d of 20" % (i + 1)
    events.append(ev(i + 1, title, "%02d:00" % i, "%02d:45" % i))
store = {"calendars": [{"id": "home", "name": "Home",
                        "colour": "blue", "visible": True}],
         "events": events}
with open(os.path.join(home, ".local/share/markhor/calendar.json"), "w") as f:
    json.dump(store, f)
print("V106_SEED_OK events=20 timed=20 last=Zqxw-last date=" + today)
PYEOF
export XDG_RUNTIME_DIR="$TMPDIR/run"; mkdir -p "$XDG_RUNTIME_DIR"; chmod 700 "$XDG_RUNTIME_DIR"
export SDL_AUDIODRIVER=dummy
fail() {
    echo "V106_FAIL: $1"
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
    if [ -z "${V106_KEEP:-}" ]; then
        rm -rf "$LOCKDIR" "$HOME" "$TMPDIR" 2>/dev/null || true
    else
        echo "V106_KEEP tmp=$TMPDIR home=$HOME"
        rm -rf "$LOCKDIR" 2>/dev/null || true
    fi
}
trap cleanup EXIT

Xvfb $DISP -screen 0 1280x800x24 >/dev/null 2>&1 &
_XV=$!; sleep 1; export DISPLAY=$DISP
eval "$(dbus-daemon --session --fork --print-address=1 --print-pid=1 | awk 'NR==1{print "DBUS_SESSION_BUS_ADDRESS="$1} NR==2{print "DBUS_PID="$1}')"
export DBUS_SESSION_BUS_ADDRESS

# Timed-area client coords at 980x620: x=260 w=696
# y=160 h=416, gutter track x=961..967, content
# 954, max offset 538; at max the last card (Zqxw
# last) bottom sits exactly at the column bottom.
# Today's column centre x depends on the weekday
# (Mon=0, col_w=99 from x=260).
COL_X=$(python3 -c "import datetime; print(260 + datetime.date.today().weekday() * 99 + 49)")
click_rel() { xdotool mousemove $(($WX + $1)) $(($WY + $2)) click 1; sleep "${3:-1}"; }
last_offset() {
    grep "$2" "$1" | tail -1 | sed -n 's/.*offset=\([0-9]*\).*/\1/p'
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
    grep -q "CALENDAR_READY events=20" "$TMPDIR/calendar.log" \
      || fail "calendar did not start ($1): $(tail -3 "$TMPDIR/calendar.log")"
    CWID=$(xdotool search --class markhor-calendar | head -1)
    [ -n "$CWID" ] || CWID=$(xdotool search --name "^Calendar$" | head -1)
    [ -n "$CWID" ] || fail "calendar window not found ($1)"
    WX=$(xwininfo -id "$CWID" | awk '/Absolute upper-left X/ {print $4}')
    WY=$(xwininfo -id "$CWID" | awk '/Absolute upper-left Y/ {print $4}')
    # Click the Week segment: segments end at w-24,
    # Week is second, centre ~(804,28) at 980 wide.
    click_rel 804 28 1
    grep -q "CALENDAR_VIEW view=week" "$TMPDIR/calendar.log" \
      || fail "week view did not open ($1)"
    echo "WEEK_WINDOW x=$WX y=$WY timed_y=160 timed_h=416 track_x=961 max=538 col_x=$COL_X"
    sleep 1
}

run_mode() { # $1 mode, $2 shot
    start_calendar "$1"
    # Wheel outside the timed area (sidebar) scrolls
    # nothing.
    xdotool mousemove $(($WX + 100)) $(($WY + 300))
    xdotool click 4; sleep 0.5
    N=$(grep -c "^CALENDAR_WEEK_SCROLL " "$TMPDIR/calendar.log" || true)
    [ "$N" = "0" ] || fail "wheel outside timed area scrolled ($N, $1)"
    # Wheel over the timed area: one card pitch to
    # offset 48.
    xdotool mousemove $(($WX + 600)) $(($WY + 300))
    xdotool click 4; sleep 0.8
    WOFF=$(last_offset "$TMPDIR/calendar.log" "^CALENDAR_WEEK_SCROLL offset=")
    [ "$WOFF" = "48" ] || fail "wheel to offset 48 (offset=$WOFF, $1)"
    grep -q "^CALENDAR_WEEK_SCROLL offset=48 max=538 timed=20$" \
      "$TMPDIR/calendar.log" || fail "wheel max/timed ($1)"
    echo "GUI_WEEK_WHEEL_OK $1 offset=48 max=538"
    # Drag the thumb to the bottom: offset reaches
    # max 538, last event painted at column bottom.
    THUMB_Y=$(python3 -c "
max_off = 538
thumb_h = max(28, 416 * 416 // (max_off + 416))
print(160 + (416 - thumb_h) * 48 // max_off + 10)")
    xdotool mousemove $(($WX + 964)) $(($WY + $THUMB_Y)) mousedown 1; sleep 0.5
    grep -q "CALENDAR_WEEK_SB_DRAG_BEGIN offset=48 max=538 " \
      "$TMPDIR/calendar.log" || fail "drag begin at 48, no jump ($1)"
    xdotool mousemove $(($WX + 964)) $(($WY + 600)); sleep 0.4
    xdotool mouseup 1; sleep 0.8
    grep -q "^CALENDAR_WEEK_SB_DRAG_END offset=538 max=538" \
      "$TMPDIR/calendar.log" || fail "drag end at max 538 ($1)"
    sh scripts/ov-capture.sh "$OUT/$2" || fail "capture ($1)"
    echo "GUI_WEEK_SB_DRAG_OK $1 offset=max=538 last-event-at-column-bottom"
    # Track click above the thumb pages back a page
    # (538 -> 122).
    click_rel 964 175 1
    TOFF=$(last_offset "$TMPDIR/calendar.log" "^CALENDAR_WEEK_SB_TRACK offset=")
    [ "$TOFF" = "122" ] \
      || fail "track page back (538 -> $TOFF, $1)"
    # A view switch resets: Month -> Week, then one
    # wheel notch lands at 48, not 122 + 48.
    click_rel 864 28 0.8
    click_rel 804 28 0.8
    xdotool mousemove $(($WX + 600)) $(($WY + 300))
    xdotool click 4; sleep 0.8
    ROFF=$(last_offset "$TMPDIR/calendar.log" "^CALENDAR_WEEK_SCROLL offset=")
    [ "$ROFF" = "48" ] || fail "view switch reset (offset=$ROFF, $1)"
    # Wheel clamps at both ends: up past the top,
    # down past the bottom.
    xdotool click --repeat 3 --delay 60 5; sleep 0.8
    WTOP=$(last_offset "$TMPDIR/calendar.log" "^CALENDAR_WEEK_SCROLL offset=")
    [ "$WTOP" = "0" ] || fail "wheel clamps at top (offset=$WTOP, $1)"
    xdotool click --repeat 20 --delay 60 4; sleep 0.8
    WBOT=$(last_offset "$TMPDIR/calendar.log" "^CALENDAR_WEEK_SCROLL offset=")
    [ "$WBOT" = "538" ] || fail "wheel clamps at bottom (offset=$WBOT, $1)"
    echo "GUI_WEEK_TRACK_OK $1 page-back reset clamped-both-ends"
    # The last event is openable, not just painted:
    # click its card at max offset (card y 534..576
    # in today's column) and its editor opens.
    click_rel "$COL_X" 555 1
    grep -q "^CALENDAR_EVENT_OPEN id=evt-20 " "$TMPDIR/calendar.log" \
      || fail "last event did not open ($1)"
    xdotool key Escape; sleep 0.8
    echo "GUI_WEEK_OPEN_OK $1 last-event evt-20 editor opened"
    kill_pid "$CAL_PID"; CAL_PID=""; sleep 0.5
    stop_session
}

run_mode light "light-calendar-week.png"
run_mode dark "dark-calendar-week.png"

python3 - <<'PYEOF' || fail "screenshots missing/identical"
import glob, hashlib
files = sorted(glob.glob("docs/screenshots/v0.0.106/*.png"))
assert len(files) == 2, files
hashes = {hashlib.md5(open(f, "rb").read()).hexdigest() for f in files}
assert len(hashes) == 2, "duplicate screenshots"
print("V106_SHOTS_OK", len(files))
PYEOF
python3 scripts/audit-broken-spaces.py "$OUT" || fail "broken spaces audit"
echo "V106_PROOF_OK"
