#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# v081-proof.sh — v0.0.81 proof: Clock Alarms list
# scrollbar.
#
# Audit: alarms were painted from y=116 at a 46 px
# pitch and truncated at the fold — 6 rows reachable
# in the default 720x560 window, every later alarm's
# toggle/remove/edit unreachable by any means (no
# offset, no wheel, no thumb). v0.0.81 scrolls the
# list in row units: painted thumb
# (scrollbar_visibility token), shared appkit
# scrollbar math, one alarm_scrollbar geometry helper
# for paint + hit-test, press-on-thumb drag (grab
# offset preserved, no jump), track click pages/jumps
# per scrollbar_click checked before row/toggle/remove
# hits, wheel over the list only, clamped at both
# ends.
#
# Deterministic gate: GUI under Xvfb with 20 seeded
# (disabled) alarms in the proof HOME's clock.toml.
# 720x560 window, 6 visible rows, max offset 14,
# page = 6 rows, track x=706..712 y=116 h=272,
# thumb h=81 (272*6/20), travel 191, thumb centre
# y=156 at offset 0, y=251 at offset 7, y=347 at 14.
# xdotool real press-move-release drags: drag thumb
# centre to half travel, plain thumb click (no jump),
# motion after release (no scroll), track clicks page
# back and on by 6, drag to the end (offset = max
# exactly), toggle the last alarm (previously
# unreachable), drag back to the top (0), wheel over
# the tabs scrolls nothing, wheel over the list
# scrolls 3 rows/notch clamped at both ends. (Wheel
# direction: scroll_direction defaults to natural, so
# button 4 scrolls on and button 5 back — the same
# scroll_factor formula the Store uses.) Dark run
# repeats the half drag. Captures
# docs/screenshots/v0.0.81/ (light + dark).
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
OUT=docs/screenshots/v0.0.81
mkdir -p "$OUT"; rm -f "$OUT"/*.png "$OUT"/exclusions.json
. "$(dirname "$0")/proof-common.sh"
export HOME="$PWD/target/v081-home-$RUN_ID"
export TMPDIR="$PWD/target/v081-tmp-$RUN_ID"
rm -rf "$HOME" "$TMPDIR"
mkdir -p "$HOME/.config/markhor" "$HOME/Desktop" "$HOME/Documents" \
  "$HOME/Downloads" "$HOME/Pictures" "$HOME/Music" "$TMPDIR"
printf 'comp_mode = "on"\n' > "$HOME/.config/markhor/wm.toml"
python3 - <<'PYEOF'
import os
lines = ["timer_secs = 600", ""]
for i in range(20):
    lines += ["[[alarms]]",
              'id = "al-%02d"' % (i + 1),
              'time = "%02d:%02d"' % (i % 24, (i * 3) % 60),
              'label = "Alarm %02d"' % (i + 1),
              "enabled = false",
              'fired_date = ""',
              "repeat = []",
              'sound = "Default"',
              "snooze_until = 0", ""]
path = os.path.join(os.environ["HOME"], ".config/markhor/clock.toml")
open(path, "w").write("\n".join(lines))
PYEOF
export XDG_RUNTIME_DIR="$TMPDIR/run"; mkdir -p "$XDG_RUNTIME_DIR"; chmod 700 "$XDG_RUNTIME_DIR"
export SDL_AUDIODRIVER=dummy

fail() {
    echo "V081_FAIL: $1"
    tail -20 "$TMPDIR/session.log" 2>/dev/null || true
    tail -30 "$TMPDIR/clock.log" 2>/dev/null || true
    exit 1
}
kill_pid() { [ -n "${1:-}" ] && kill "$1" 2>/dev/null || true; }
stop_session() {
    if [ -n "${SES_PID:-}" ]; then
        for c in $(pgrep -P "$SES_PID" 2>/dev/null || true); do kill_pid "$c"; done
        kill_pid "$SES_PID"; SES_PID=""
    fi
    kill_pid "${CK_PID:-}"; CK_PID=""
    sleep 1
}
cleanup() {
    stop_session
    kill_pid "${_XV:-}"; kill_pid "${DBUS_PID:-}"
    if [ -z "${V081_KEEP:-}" ]; then
        rm -rf "$LOCKDIR" "$HOME" "$TMPDIR" 2>/dev/null || true
    else
        echo "V081_KEEP tmp=$TMPDIR home=$HOME"
        rm -rf "$LOCKDIR" 2>/dev/null || true
    fi
}
trap cleanup EXIT

Xvfb $DISP -screen 0 1280x800x24 >/dev/null 2>&1 &
_XV=$!; sleep 1; export DISPLAY=$DISP
eval "$(dbus-daemon --session --fork --print-address=1 --print-pid=1 | awk 'NR==1{print "DBUS_SESSION_BUS_ADDRESS="$1} NR==2{print "DBUS_PID="$1}')"
export DBUS_SESSION_BUS_ADDRESS

# Client coords (720x560): alarm track x=706..712
# (centre 709), track y=116 h=272, thumb h=81,
# centre y=156 (offset 0) / 251 (7) / 347 (14).
start_clock() {
    : > "$TMPDIR/clock.log"
    MARKHOR_CLOCK_GEOMETRY=160,90,720,560 markhor-clock >"$TMPDIR/clock.log" 2>&1 &
    CK_PID=$!
    i=0
    while [ $i -lt 30 ]; do
        grep -q "CLOCK_READY" "$TMPDIR/clock.log" && break
        sleep 1; i=$((i + 1))
    done
    grep -q "CLOCK_READY cities=4 alarms=20" "$TMPDIR/clock.log" \
      || fail "clock did not load 20 seeded alarms"
    CWID=$(xdotool search --class markhor-clock | head -1)
    [ -n "$CWID" ] || CWID=$(xdotool search --name "Clock" | head -1)
    [ -n "$CWID" ] || fail "clock window not found"
    WX=$(xwininfo -id "$CWID" | awk '/Absolute upper-left X/ {print $4}')
    WY=$(xwininfo -id "$CWID" | awk '/Absolute upper-left Y/ {print $4}')
    echo "CLOCK_WINDOW x=$WX y=$WY alarms=20 max=14 thumb_h=81"
    sleep 1
    # Alarms tab (second segmented button).
    click_rel 207 30 1
}
click_rel() { xdotool mousemove $(($WX + $1)) $(($WY + $2)) click 1; sleep "${3:-1}"; }
drag_y() {
    xdotool mousemove $(($WX + 709)) $(($WY + $1)) mousedown 1; sleep 0.5
    shift
    for _y in "$@"; do
        xdotool mousemove $(($WX + 709)) $(($WY + _y)); sleep 0.4
    done
}
release_y() { xdotool mousemove $(($WX + 709)) $(($WY + $1)) mouseup 1; sleep "${2:-1}"; }
last_offset() {
    grep "$2" "$1" | tail -1 | sed -n 's/.*offset=\([0-9]*\).*/\1/p'
}

start_session() { # $1 mode
    printf 'mode = "%s"\n' "$1" > "$HOME/.config/markhor/theme.toml"
    : > "$TMPDIR/session.log"
    markhor-session >"$TMPDIR/session.log" 2>&1 &
    SES_PID=$!
    sleep 5
    grep -q "SESSION_STARTED" "$TMPDIR/session.log" || fail "session did not start ($1)"
    start_clock
}

run_light() {
    start_session light

    # --- Drag thumb to ~half travel (offset 7). ---
    drag_y 156 203 251
    sleep 0.4
    grep -q "CLOCK_ALARM_SB_DRAG_BEGIN offset=0 max=14 " "$TMPDIR/clock.log" \
      || fail "drag begin at 0 (no jump on grab)"
    STEPS=$(grep -c "^CLOCK_ALARM_SB_DRAG offset=" "$TMPDIR/clock.log")
    [ "$STEPS" -ge 2 ] || fail "drag steps ($STEPS)"
    MID=$(last_offset "$TMPDIR/clock.log" "^CLOCK_ALARM_SB_DRAG offset=")
    [ "$MID" = "7" ] || fail "half offset ($MID of 14)"
    sh scripts/ov-capture.sh "$OUT/light-clock-alarms-dragging.png" || fail "capture dragging"
    release_y 251 1
    grep -q "^CLOCK_ALARM_SB_DRAG_END offset=7 max=14" "$TMPDIR/clock.log" \
      || fail "drag end at 7"
    echo "GUI_CLOCK_ALARM_SB_DRAG_OK steps=$STEPS offset=7 max=14"

    # --- Plain click on the thumb: no jump. Motion after
    # release: no scroll (drag really ended). ---
    click_rel 709 251 1
    ENDS=$(grep -c "^CLOCK_ALARM_SB_DRAG_END offset=7 " "$TMPDIR/clock.log")
    [ "$ENDS" -eq 2 ] || fail "plain click no jump (ends=$ENDS)"
    BEFORE=$(grep -c "^CLOCK_ALARM_SB_DRAG offset=" "$TMPDIR/clock.log")
    xdotool mousemove $(($WX + 709)) $(($WY + 150)); sleep 0.6
    xdotool mousemove $(($WX + 300)) $(($WY + 250)); sleep 0.6
    AFTER=$(grep -c "^CLOCK_ALARM_SB_DRAG offset=" "$TMPDIR/clock.log")
    [ "$BEFORE" = "$AFTER" ] || fail "scroll after release ($BEFORE -> $AFTER)"
    echo "GUI_CLOCK_ALARM_SB_CLICK_OK no-jump release-ends-drag"

    # --- Track click above the thumb: page back one
    # screen (6 rows). Then below: page on again. ---
    click_rel 709 124 1
    TARGET=$(last_offset "$TMPDIR/clock.log" "^CLOCK_ALARM_SB_TRACK offset=")
    [ "$TARGET" = "1" ] || fail "track page back (7 -> $TARGET)"
    sh scripts/ov-capture.sh "$OUT/light-clock-alarms-paged-back.png" || fail "capture paged back"
    echo "GUI_CLOCK_ALARM_SB_TRACK_OK page-back 7->1"
    click_rel 709 380 1
    TARGET2=$(last_offset "$TMPDIR/clock.log" "^CLOCK_ALARM_SB_TRACK offset=")
    [ "$TARGET2" = "7" ] || fail "track page on (1 -> $TARGET2)"
    echo "GUI_CLOCK_ALARM_SB_TRACK_OK page-on 1->7"

    # --- Drag to the very end: offset = max exactly, and
    # the last alarm (previously unreachable) toggles. ---
    drag_y 251 299 347
    sleep 0.4
    ENDOFF=$(last_offset "$TMPDIR/clock.log" "^CLOCK_ALARM_SB_DRAG offset=")
    [ "$ENDOFF" = "14" ] || fail "drag to end (offset=$ENDOFF max=14)"
    release_y 347 1
    click_rel 613 360 1
    grep -q "^CLOCK_ALARM_TOGGLE idx=19 enabled=true" "$TMPDIR/clock.log" \
      || fail "last alarm did not toggle"
    sh scripts/ov-capture.sh "$OUT/light-clock-alarms-end.png" || fail "capture end"
    echo "GUI_CLOCK_ALARM_SB_END_OK offset=14 last-alarm-toggled"

    # --- Drag back to the top: offset 0. ---
    drag_y 347 251 156
    sleep 0.4
    TOPOFF=$(last_offset "$TMPDIR/clock.log" "^CLOCK_ALARM_SB_DRAG offset=")
    [ "$TOPOFF" = "0" ] || fail "drag to top (offset=$TOPOFF)"
    release_y 156 1
    echo "GUI_CLOCK_ALARM_SB_TOP_OK offset=0"

    # --- Wheel over the tabs scrolls nothing; wheel over
    # the list scrolls 3 rows/notch clamped at both ends. ---
    BEFORE=$(grep -c "^CLOCK_ALARM_SCROLL " "$TMPDIR/clock.log" || true)
    xdotool mousemove $(($WX + 207)) $(($WY + 30))
    xdotool click --repeat 5 --delay 60 4; sleep 0.5
    AFTER=$(grep -c "^CLOCK_ALARM_SCROLL " "$TMPDIR/clock.log" || true)
    [ "$BEFORE" = "$AFTER" ] || fail "wheel over tabs scrolled alarms ($BEFORE -> $AFTER)"
    xdotool mousemove $(($WX + 300)) $(($WY + 250))
    xdotool click --repeat 5 --delay 60 4; sleep 0.5
    WOFF=$(last_offset "$TMPDIR/clock.log" "^CLOCK_ALARM_SCROLL offset=")
    [ "$WOFF" = "14" ] || fail "wheel over alarms clamps at end (offset=$WOFF)"
    xdotool click --repeat 10 --delay 60 5; sleep 0.5
    WTOP=$(last_offset "$TMPDIR/clock.log" "^CLOCK_ALARM_SCROLL offset=")
    [ "$WTOP" = "0" ] || fail "wheel clamps at top (offset=$WTOP)"
    echo "GUI_CLOCK_ALARM_SB_WHEEL_OK list-only clamped"

    kill_pid "$CK_PID"; CK_PID=""; sleep 0.5
    stop_session
}
run_light

run_dark() {
    start_session dark
    drag_y 156 203 251
    sleep 0.4
    grep -q "CLOCK_ALARM_SB_DRAG_BEGIN offset=0 max=14 " "$TMPDIR/clock.log" \
      || fail "drag begin (dark)"
    MID=$(last_offset "$TMPDIR/clock.log" "^CLOCK_ALARM_SB_DRAG offset=")
    [ "$MID" = "7" ] || fail "half offset dark ($MID of 14)"
    sh scripts/ov-capture.sh "$OUT/dark-clock-alarms-dragging.png" || fail "capture dragging (dark)"
    release_y 251 1
    grep -q "^CLOCK_ALARM_SB_DRAG_END offset=7 max=14" "$TMPDIR/clock.log" \
      || fail "drag end (dark)"
    echo "GUI_CLOCK_ALARM_SB_DRAG_OK dark offset=7 max=14"
    kill_pid "$CK_PID"; CK_PID=""; sleep 0.5
    stop_session
}
run_dark

python3 - <<'PYEOF' || fail "screenshots missing/identical"
import glob, hashlib
files = sorted(glob.glob("docs/screenshots/v0.0.81/*.png"))
assert len(files) == 4, files
hashes = {hashlib.md5(open(f, "rb").read()).hexdigest() for f in files}
assert len(hashes) == 4, "duplicate screenshots"
print("V081_SHOTS_OK", len(files))
PYEOF
python3 scripts/audit-broken-spaces.py "$OUT" || fail "broken spaces audit"
echo "V081_PROOF_OK"
