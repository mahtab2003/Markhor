#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# v104-proof.sh — v0.0.104 proof: Calendar Day view
# scrolls to every event on a busy day.
#
# Audit: draw_day painted all-day chips then timed
# cards until y passed the pane bottom and broke,
# with no scrollbar or wheel handling in markhor-calendar
# at all, so events past the viewport were
# unreachable there. v0.0.104 scrolls the whole day
# (all-day header + chips, then timed cards) in pixel
# units inside the same pane, clipped to it: gutter
# thumb per scrollbar_visibility, shared appkit math,
# thumb drag (grab preserved), track click per
# scrollbar_click before the other hits, wheel over
# the pane only, clamped at both ends, reset on
# day/view change, retained-scene fingerprint carries
# the offset.
#
# Deterministic gate: GUI under Xvfb, seeded scratch
# HOME with today holding 1 all-day + 14 timed events
# (last "Zqxw last event"). At 980x620 the Day pane
# is x=260 w=696 y=96 h=480, content 972, max offset
# 492, gutter track x=961: wheel outside the pane
# scrolls nothing, wheel over it 1 notch reaches
# offset 66 (one card pitch), thumb drag reaches max
# 492 with the last event painted at the pane bottom
# (light + dark captures docs/screenshots/v0.0.104/),
# track click pages back a pane (492 -> 12), a
# view switch resets the offset, wheel clamps at
# both ends. PID-scoped cleanup.
set -e
cd "$(dirname "$0")/.."
export PATH="$HOME/.cargo/bin:$PWD/target/apt-tools/root/usr/bin:$PATH"
export LD_LIBRARY_PATH="$PWD/target/apt-tools/root/usr/lib/x86_64-linux-gnu${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}"
export CARGO_BUILD_JOBS=2 LIBRARY_PATH="$PWD/tools/lib"
export TMPDIR="$PWD/target/tmp-build"; mkdir -p "$TMPDIR"
cargo build 2>/dev/null
cargo build --examples 2>/dev/null
export PATH="$PWD/target/debug:$PATH"
OUT=docs/screenshots/v0.0.104
mkdir -p "$OUT"; rm -f "$OUT"/*.png "$OUT"/exclusions.json
. "$(dirname "$0")/proof-common.sh"
export HOME="$PWD/target/v104-home-$RUN_ID"
export TMPDIR="$PWD/target/v104-tmp-$RUN_ID"
rm -rf "$HOME" "$TMPDIR"
mkdir -p "$HOME/.config/markhor" "$HOME/Desktop" "$HOME/Documents" \
  "$HOME/Downloads" "$HOME/Pictures" "$HOME/Music" \
  "$HOME/.local/share/markhor" "$TMPDIR"
printf 'comp_mode = "on"\n' > "$HOME/.config/markhor/wm.toml"
python3 - "$HOME" <<'PYEOF'
import datetime, json, os, sys
home = sys.argv[1]
today = datetime.date.today().isoformat()
def ev(i, title, start, end, all_day=False):
    return {"id": "evt-%d" % i, "title": title, "date": today,
            "start": start, "end": end, "notes": "", "location": "",
            "calendar": "home", "recur": "none", "recur_until": None,
            "reminder_min": -1, "notified_for": "",
            "all_day": all_day, "end_date": today if all_day else None}
events = [ev(0, "All-day opener", "09:00", "10:00", True)]
for i in range(14):
    title = "Zqxw last event" if i == 13 else "Timed event %d of 14" % (i + 1)
    events.append(ev(i + 1, title, "%02d:00" % i, "%02d:45" % i))
store = {"calendars": [{"id": "home", "name": "Home",
                        "colour": "blue", "visible": True}],
         "events": events}
with open(os.path.join(home, ".local/share/markhor/calendar.json"), "w") as f:
    json.dump(store, f)
print("V104_SEED_OK events=15 all_day=1 timed=14 last=Zqxw-last-event date=" + today)
PYEOF
export XDG_RUNTIME_DIR="$TMPDIR/run"; mkdir -p "$XDG_RUNTIME_DIR"; chmod 700 "$XDG_RUNTIME_DIR"
export SDL_AUDIODRIVER=dummy
fail() {
    echo "V104_FAIL: $1"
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
    if [ -z "${V104_KEEP:-}" ]; then
        rm -rf "$LOCKDIR" "$HOME" "$TMPDIR" 2>/dev/null || true
    else
        echo "V104_KEEP tmp=$TMPDIR home=$HOME"
        rm -rf "$LOCKDIR" 2>/dev/null || true
    fi
}
trap cleanup EXIT

Xvfb $DISP -screen 0 1280x800x24 >/dev/null 2>&1 &
_XV=$!; sleep 1; export DISPLAY=$DISP
eval "$(dbus-daemon --session --fork --print-address=1 --print-pid=1 | awk 'NR==1{print "DBUS_SESSION_BUS_ADDRESS="$1} NR==2{print "DBUS_PID="$1}')"
export DBUS_SESSION_BUS_ADDRESS

# Day pane client coords at 980x620: pane x=260
# w=696 y=96 h=480, gutter track x=961..967,
# content 972, max offset 492; at max the last card
# (Zqxw) bottom sits exactly at the pane bottom.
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
    grep -q "CALENDAR_READY events=15" "$TMPDIR/calendar.log" \
      || fail "calendar did not start ($1): $(tail -3 "$TMPDIR/calendar.log")"
    CWID=$(xdotool search --class markhor-calendar | head -1)
    [ -n "$CWID" ] || CWID=$(xdotool search --name "^Calendar$" | head -1)
    [ -n "$CWID" ] || fail "calendar window not found ($1)"
    WX=$(xwininfo -id "$CWID" | awk '/Absolute upper-left X/ {print $4}')
    WY=$(xwininfo -id "$CWID" | awk '/Absolute upper-left Y/ {print $4}')
    # Click the Day segment (Ctrl+1 is the WM's
    # space-1 keybind): segments end at w-24, Day is
    # first, centre ~(744,28) at 980 wide.
    click_rel 744 28 1
    grep -q "CALENDAR_VIEW view=day" "$TMPDIR/calendar.log" \
      || fail "day view did not open ($1)"
    echo "DAY_WINDOW x=$WX y=$WY pane_y=96 pane_h=480 track_x=961 max=492"
    sleep 1
}

run_mode() { # $1 mode, $2 shot
    start_calendar "$1"
    # Wheel outside the pane (sidebar) scrolls nothing.
    xdotool mousemove $(($WX + 100)) $(($WY + 300))
    xdotool click 4; sleep 0.5
    N=$(grep -c "^CALENDAR_DAY_SCROLL " "$TMPDIR/calendar.log" || true)
    [ "$N" = "0" ] || fail "wheel outside pane scrolled ($N, $1)"
    # Wheel over the pane: one card pitch to offset 66.
    xdotool mousemove $(($WX + 600)) $(($WY + 300))
    xdotool click 4; sleep 0.8
    WOFF=$(last_offset "$TMPDIR/calendar.log" "^CALENDAR_DAY_SCROLL offset=")
    [ "$WOFF" = "66" ] || fail "wheel to offset 66 (offset=$WOFF, $1)"
    grep -q "^CALENDAR_DAY_SCROLL offset=66 max=492 events=15$" \
      "$TMPDIR/calendar.log" || fail "wheel max/events ($1)"
    echo "GUI_DAY_WHEEL_OK $1 offset=66 max=492"
    # Drag the thumb to the bottom: offset reaches max
    # 492, last event painted at the pane bottom.
    THUMB_Y=$(python3 -c "
max_off = 492
thumb_h = max(28, 480 * 480 // (max_off + 480))
print(96 + (480 - thumb_h) * 66 // max_off + 10)")
    xdotool mousemove $(($WX + 964)) $(($WY + $THUMB_Y)) mousedown 1; sleep 0.5
    grep -q "CALENDAR_DAY_SB_DRAG_BEGIN offset=66 max=492 " \
      "$TMPDIR/calendar.log" || fail "drag begin at 66, no jump ($1)"
    xdotool mousemove $(($WX + 964)) $(($WY + 600)); sleep 0.4
    xdotool mouseup 1; sleep 0.8
    grep -q "^CALENDAR_DAY_SB_DRAG_END offset=492 max=492" \
      "$TMPDIR/calendar.log" || fail "drag end at max 492 ($1)"
    sh scripts/ov-capture.sh "$OUT/$2" || fail "capture ($1)"
    echo "GUI_DAY_SB_DRAG_OK $1 offset=max=492 last-event-at-pane-bottom"
    # Track click above the thumb pages back a pane
    # (492 -> 12).
    click_rel 964 110 1
    TOFF=$(last_offset "$TMPDIR/calendar.log" "^CALENDAR_DAY_SB_TRACK offset=")
    [ "$TOFF" = "12" ] \
      || fail "track page back (492 -> $TOFF, $1)"
    # A view switch resets: Month -> Day, then one
    # wheel notch lands at 66, not 12 + 66.
    click_rel 864 28 0.8
    click_rel 744 28 0.8
    xdotool mousemove $(($WX + 600)) $(($WY + 300))
    xdotool click 4; sleep 0.8
    ROFF=$(last_offset "$TMPDIR/calendar.log" "^CALENDAR_DAY_SCROLL offset=")
    [ "$ROFF" = "66" ] || fail "view switch reset (offset=$ROFF, $1)"
    # Wheel clamps at both ends: up past the top,
    # down past the bottom.
    xdotool click --repeat 3 --delay 60 5; sleep 0.8
    WTOP=$(last_offset "$TMPDIR/calendar.log" "^CALENDAR_DAY_SCROLL offset=")
    [ "$WTOP" = "0" ] || fail "wheel clamps at top (offset=$WTOP, $1)"
    xdotool click --repeat 10 --delay 60 4; sleep 0.8
    WBOT=$(last_offset "$TMPDIR/calendar.log" "^CALENDAR_DAY_SCROLL offset=")
    [ "$WBOT" = "492" ] || fail "wheel clamps at bottom (offset=$WBOT, $1)"
    echo "GUI_DAY_TRACK_OK $1 page-back reset clamped-both-ends"
    kill_pid "$CAL_PID"; CAL_PID=""; sleep 0.5
    stop_session
}

run_mode light "light-calendar-day.png"
run_mode dark "dark-calendar-day.png"

python3 - <<'PYEOF' || fail "screenshots missing/identical"
import glob, hashlib
files = sorted(glob.glob("docs/screenshots/v0.0.104/*.png"))
assert len(files) == 2, files
hashes = {hashlib.md5(open(f, "rb").read()).hexdigest() for f in files}
assert len(hashes) == 2, "duplicate screenshots"
print("V104_SHOTS_OK", len(files))
PYEOF
python3 scripts/audit-broken-spaces.py "$OUT" || fail "broken spaces audit"
echo "V104_PROOF_OK"
