#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# v082-proof.sh — v0.0.82 proof: World Clock city list
# scrollbar.
#
# Audit: cities were painted from y=248 at a 48 px
# pitch and truncated at the fold — 5 rows reachable
# in the default 720x560 window, every later city's
# remove/context-menu unreachable by any means (no
# offset, no wheel, no thumb). v0.0.82 scrolls the
# list in row units: painted thumb
# (scrollbar_visibility token), shared appkit
# scrollbar math, one city_scrollbar geometry helper
# for paint + hit-test, press-on-thumb drag (grab
# offset preserved, no jump), track click pages/jumps
# per scrollbar_click checked before row/remove hits,
# wheel over the list only, clamped at both ends.
#
# Deterministic gate: GUI under Xvfb with 20 seeded
# cities in the proof HOME's clock.toml. 720x560
# window, 5 visible rows, max offset 15, page = 5
# rows, track x=706..712 y=248 h=236, thumb h=59
# (236*5/20), travel 177, thumb centre y=277 at
# offset 0, y=359 at offset 7, y=454 at 15.
# xdotool real press-move-release drags: drag thumb
# centre to ~half travel, plain thumb click (no
# jump), motion after release (no scroll), track
# clicks page back and on by 5, drag to the end
# (offset = max exactly), remove the last city
# (previously unreachable; offset then clamps to the
# new max 14), drag back to the top (0), wheel over
# the tabs/form scrolls nothing, wheel over the list
# scrolls 3 rows/notch clamped at both ends. (Wheel
# direction: scroll_direction defaults to natural, so
# button 4 scrolls on and button 5 back — the same
# scroll_factor formula the Store uses.) Dark run
# reseeds 20 cities and repeats the half drag.
# Captures docs/screenshots/v0.0.82/ (light + dark).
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
OUT=docs/screenshots/v0.0.82
mkdir -p "$OUT"; rm -f "$OUT"/*.png "$OUT"/exclusions.json
. "$(dirname "$0")/proof-common.sh"
export HOME="$PWD/target/v082-home-$RUN_ID"
export TMPDIR="$PWD/target/v082-tmp-$RUN_ID"
rm -rf "$HOME" "$TMPDIR"
mkdir -p "$HOME/.config/markhor" "$HOME/Desktop" "$HOME/Documents" \
  "$HOME/Downloads" "$HOME/Pictures" "$HOME/Music" "$TMPDIR"
printf 'comp_mode = "on"\n' > "$HOME/.config/markhor/wm.toml"
seed_cities() {
python3 - <<'PYEOF'
import os
zones = ["Europe/London", "America/New_York", "Asia/Dubai",
         "Asia/Tokyo", "Europe/Paris"]
lines = ["timer_secs = 600", ""]
for i in range(20):
    lines += ["[[cities]]",
              'name = "City %02d"' % (i + 1),
              'tz = "%s"' % zones[i % len(zones)], ""]
path = os.path.join(os.environ["HOME"], ".config/markhor/clock.toml")
open(path, "w").write("\n".join(lines))
PYEOF
}
seed_cities
export XDG_RUNTIME_DIR="$TMPDIR/run"; mkdir -p "$XDG_RUNTIME_DIR"; chmod 700 "$XDG_RUNTIME_DIR"
export SDL_AUDIODRIVER=dummy

fail() {
    echo "V082_FAIL: $1"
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
    if [ -z "${V082_KEEP:-}" ]; then
        rm -rf "$LOCKDIR" "$HOME" "$TMPDIR" 2>/dev/null || true
    else
        echo "V082_KEEP tmp=$TMPDIR home=$HOME"
        rm -rf "$LOCKDIR" 2>/dev/null || true
    fi
}
trap cleanup EXIT

Xvfb $DISP -screen 0 1280x800x24 >/dev/null 2>&1 &
_XV=$!; sleep 1; export DISPLAY=$DISP
eval "$(dbus-daemon --session --fork --print-address=1 --print-pid=1 | awk 'NR==1{print "DBUS_SESSION_BUS_ADDRESS="$1} NR==2{print "DBUS_PID="$1}')"
export DBUS_SESSION_BUS_ADDRESS

# Client coords (720x560): city track x=706..712
# (centre 709), track y=248 h=236, thumb h=59,
# centre y=277 (offset 0) / 359 (7) / 454 (15).
start_clock() {
    : > "$TMPDIR/clock.log"
    MARKHOR_CLOCK_GEOMETRY=160,90,720,560 markhor-clock >"$TMPDIR/clock.log" 2>&1 &
    CK_PID=$!
    i=0
    while [ $i -lt 30 ]; do
        grep -q "CLOCK_READY" "$TMPDIR/clock.log" && break
        sleep 1; i=$((i + 1))
    done
    grep -q "CLOCK_READY cities=20 alarms=0" "$TMPDIR/clock.log" \
      || fail "clock did not load 20 seeded cities"
    CWID=$(xdotool search --class markhor-clock | head -1)
    [ -n "$CWID" ] || CWID=$(xdotool search --name "Clock" | head -1)
    [ -n "$CWID" ] || fail "clock window not found"
    WX=$(xwininfo -id "$CWID" | awk '/Absolute upper-left X/ {print $4}')
    WY=$(xwininfo -id "$CWID" | awk '/Absolute upper-left Y/ {print $4}')
    echo "CLOCK_WINDOW x=$WX y=$WY cities=20 max=15 thumb_h=59"
    sleep 1
    # World Clock is the default tab; no tab click needed.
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
    drag_y 277 321 365
    sleep 0.4
    grep -q "CLOCK_CITY_SB_DRAG_BEGIN offset=0 max=15 " "$TMPDIR/clock.log" \
      || fail "drag begin at 0 (no jump on grab)"
    STEPS=$(grep -c "^CLOCK_CITY_SB_DRAG offset=" "$TMPDIR/clock.log")
    [ "$STEPS" -ge 2 ] || fail "drag steps ($STEPS)"
    MID=$(last_offset "$TMPDIR/clock.log" "^CLOCK_CITY_SB_DRAG offset=")
    [ "$MID" = "7" ] || fail "half offset ($MID of 15)"
    sh scripts/ov-capture.sh "$OUT/light-clock-world-dragging.png" || fail "capture dragging"
    release_y 365 1
    grep -q "^CLOCK_CITY_SB_DRAG_END offset=7 max=15" "$TMPDIR/clock.log" \
      || fail "drag end at 7"
    echo "GUI_CLOCK_CITY_SB_DRAG_OK steps=$STEPS offset=7 max=15"

    # --- Plain click on the thumb: no jump. Motion after
    # release: no scroll (drag really ended). Thumb at
    # offset 7 spans y=330..389, centre 359. ---
    click_rel 709 359 1
    ENDS=$(grep -c "^CLOCK_CITY_SB_DRAG_END offset=7 " "$TMPDIR/clock.log")
    [ "$ENDS" -eq 2 ] || fail "plain click no jump (ends=$ENDS)"
    BEFORE=$(grep -c "^CLOCK_CITY_SB_DRAG offset=" "$TMPDIR/clock.log")
    xdotool mousemove $(($WX + 709)) $(($WY + 280)); sleep 0.6
    xdotool mousemove $(($WX + 300)) $(($WY + 350)); sleep 0.6
    AFTER=$(grep -c "^CLOCK_CITY_SB_DRAG offset=" "$TMPDIR/clock.log")
    [ "$BEFORE" = "$AFTER" ] || fail "scroll after release ($BEFORE -> $AFTER)"
    echo "GUI_CLOCK_CITY_SB_CLICK_OK no-jump release-ends-drag"

    # --- Track click above the thumb: page back one
    # screen (5 rows). Then below: page on again. ---
    click_rel 709 256 1
    TARGET=$(last_offset "$TMPDIR/clock.log" "^CLOCK_CITY_SB_TRACK offset=")
    [ "$TARGET" = "2" ] || fail "track page back (7 -> $TARGET)"
    sh scripts/ov-capture.sh "$OUT/light-clock-world-paged-back.png" || fail "capture paged back"
    echo "GUI_CLOCK_CITY_SB_TRACK_OK page-back 7->2"
    click_rel 709 470 1
    TARGET2=$(last_offset "$TMPDIR/clock.log" "^CLOCK_CITY_SB_TRACK offset=")
    [ "$TARGET2" = "7" ] || fail "track page on (2 -> $TARGET2)"
    echo "GUI_CLOCK_CITY_SB_TRACK_OK page-on 2->7"

    # --- Drag to the very end: offset = max exactly, and
    # the last city (previously unreachable) is removed.
    # Removal strands offset 15 past the new max 14; draw
    # clamps it (drag back below starts from the clamped
    # thumb, centre y=453). ---
    drag_y 359 406 454
    sleep 0.4
    ENDOFF=$(last_offset "$TMPDIR/clock.log" "^CLOCK_CITY_SB_DRAG offset=")
    [ "$ENDOFF" = "15" ] || fail "drag to end (offset=$ENDOFF max=15)"
    release_y 454 1
    sh scripts/ov-capture.sh "$OUT/light-clock-world-end.png" || fail "capture end"
    click_rel 681 457 1
    grep -q "^CLOCK_CITY_REMOVE idx=19" "$TMPDIR/clock.log" \
      || fail "last city did not remove"
    echo "GUI_CLOCK_CITY_SB_END_OK offset=15 last-city-removed"

    # --- Drag back to the top: offset 0 (19 cities now,
    # max 14, thumb h=62 centre y=453 at the clamped
    # offset 14). ---
    drag_y 453 365 277
    sleep 0.4
    grep -q "CLOCK_CITY_SB_DRAG_BEGIN offset=14 max=14 " "$TMPDIR/clock.log" \
      || fail "offset clamped to 14 after removal"
    TOPOFF=$(last_offset "$TMPDIR/clock.log" "^CLOCK_CITY_SB_DRAG offset=")
    [ "$TOPOFF" = "0" ] || fail "drag to top (offset=$TOPOFF)"
    release_y 277 1
    echo "GUI_CLOCK_CITY_SB_TOP_OK offset=0 clamp-after-removal"

    # --- Wheel over the tabs/form scrolls nothing; wheel
    # over the list scrolls 3 rows/notch clamped at both
    # ends (max is 14 after the removal). ---
    BEFORE=$(grep -c "^CLOCK_CITY_SCROLL " "$TMPDIR/clock.log" || true)
    xdotool mousemove $(($WX + 207)) $(($WY + 30))
    xdotool click --repeat 5 --delay 60 4; sleep 0.5
    xdotool mousemove $(($WX + 300)) $(($WY + 520))
    xdotool click --repeat 5 --delay 60 4; sleep 0.5
    AFTER=$(grep -c "^CLOCK_CITY_SCROLL " "$TMPDIR/clock.log" || true)
    [ "$BEFORE" = "$AFTER" ] || fail "wheel over tabs/form scrolled cities ($BEFORE -> $AFTER)"
    xdotool mousemove $(($WX + 300)) $(($WY + 350))
    xdotool click --repeat 5 --delay 60 4; sleep 0.5
    WOFF=$(last_offset "$TMPDIR/clock.log" "^CLOCK_CITY_SCROLL offset=")
    [ "$WOFF" = "14" ] || fail "wheel over cities clamps at end (offset=$WOFF)"
    xdotool click --repeat 10 --delay 60 5; sleep 0.5
    WTOP=$(last_offset "$TMPDIR/clock.log" "^CLOCK_CITY_SCROLL offset=")
    [ "$WTOP" = "0" ] || fail "wheel clamps at top (offset=$WTOP)"
    echo "GUI_CLOCK_CITY_SB_WHEEL_OK list-only clamped"

    kill_pid "$CK_PID"; CK_PID=""; sleep 0.5
    stop_session
}
run_light

run_dark() {
    seed_cities
    start_session dark
    drag_y 277 321 365
    sleep 0.4
    grep -q "CLOCK_CITY_SB_DRAG_BEGIN offset=0 max=15 " "$TMPDIR/clock.log" \
      || fail "drag begin (dark)"
    MID=$(last_offset "$TMPDIR/clock.log" "^CLOCK_CITY_SB_DRAG offset=")
    [ "$MID" = "7" ] || fail "half offset dark ($MID of 15)"
    sh scripts/ov-capture.sh "$OUT/dark-clock-world-dragging.png" || fail "capture dragging (dark)"
    release_y 365 1
    grep -q "^CLOCK_CITY_SB_DRAG_END offset=7 max=15" "$TMPDIR/clock.log" \
      || fail "drag end (dark)"
    echo "GUI_CLOCK_CITY_SB_DRAG_OK dark offset=7 max=15"
    kill_pid "$CK_PID"; CK_PID=""; sleep 0.5
    stop_session
}
run_dark

python3 - <<'PYEOF' || fail "screenshots missing/identical"
import glob, hashlib
files = sorted(glob.glob("docs/screenshots/v0.0.82/*.png"))
assert len(files) == 4, files
hashes = {hashlib.md5(open(f, "rb").read()).hexdigest() for f in files}
assert len(hashes) == 4, "duplicate screenshots"
print("V082_SHOTS_OK", len(files))
PYEOF
python3 scripts/audit-broken-spaces.py "$OUT" || fail "broken spaces audit"
echo "V082_PROOF_OK"
