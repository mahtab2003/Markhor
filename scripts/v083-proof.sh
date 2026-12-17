#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# v083-proof.sh — v0.0.83 proof: Stopwatch lap list
# scrollbar.
#
# Audit: laps were painted newest-first from y=270 at a
# 24 px pitch and truncated at the fold — 11 rows
# reachable in the default 720x560 window, every older
# lap unreachable by any means (no offset, no wheel, no
# thumb). v0.0.83 scrolls the list in row units: painted
# thumb (scrollbar_visibility token), shared appkit
# scrollbar math, one lap_scrollbar geometry helper for
# paint + hit-test, press-on-thumb drag (grab offset
# preserved, no jump), track click pages/jumps per
# scrollbar_click checked before control hits, wheel
# over the list only, clamped at both ends. A new lap
# resets the offset to the top (newest first).
#
# Deterministic gate: GUI under Xvfb. Laps have no
# persistence, so they are seeded for real: Stopwatch
# tab, Start, 30 Lap clicks, Stop. 720x560 window, 11
# visible rows, max offset 19, page = 11 rows, track
# x=706..712 y=270 h=260, thumb h=95 (260*11/30),
# travel 165, thumb centre y=317 at offset 0, y=403 at
# offset 10, y=482 at 19. xdotool real
# press-move-release drags: drag thumb centre to ~half
# travel (offset 10, Lap 20..10 shown), plain thumb
# click (no jump), motion after release (no scroll),
# track click below pages to the end (19, Lap 11..1 —
# Lap 1 previously unreachable), track click above
# pages back one screen (8), drag back to the top (0),
# wheel over the tabs/controls scrolls nothing, wheel
# over the list scrolls 3 rows/notch clamped at both
# ends, drag to the end then Reset + 12 fresh laps
# proves the offset cannot strand past the new max.
# (Wheel direction: scroll_direction defaults to
# natural, so button 4 scrolls on and button 5 back —
# the same scroll_factor formula the Store uses.) Dark
# run reseeds 30 laps and repeats the half drag.
# Captures docs/screenshots/v0.0.83/ (light + dark).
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
OUT=docs/screenshots/v0.0.83
mkdir -p "$OUT"; rm -f "$OUT"/*.png "$OUT"/exclusions.json
. "$(dirname "$0")/proof-common.sh"
export HOME="$PWD/target/v083-home-$RUN_ID"
export TMPDIR="$PWD/target/v083-tmp-$RUN_ID"
rm -rf "$HOME" "$TMPDIR"
mkdir -p "$HOME/.config/markhor" "$HOME/Desktop" "$HOME/Documents" \
  "$HOME/Downloads" "$HOME/Pictures" "$HOME/Music" "$TMPDIR"
printf 'comp_mode = "on"\n' > "$HOME/.config/markhor/wm.toml"
export XDG_RUNTIME_DIR="$TMPDIR/run"; mkdir -p "$XDG_RUNTIME_DIR"; chmod 700 "$XDG_RUNTIME_DIR"
export SDL_AUDIODRIVER=dummy

fail() {
    echo "V083_FAIL: $1"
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
    if [ -z "${V083_KEEP:-}" ]; then
        rm -rf "$LOCKDIR" "$HOME" "$TMPDIR" 2>/dev/null || true
    else
        echo "V083_KEEP tmp=$TMPDIR home=$HOME"
        rm -rf "$LOCKDIR" 2>/dev/null || true
    fi
}
trap cleanup EXIT

Xvfb $DISP -screen 0 1280x800x24 >/dev/null 2>&1 &
_XV=$!; sleep 1; export DISPLAY=$DISP
eval "$(dbus-daemon --session --fork --print-address=1 --print-pid=1 | awk 'NR==1{print "DBUS_SESSION_BUS_ADDRESS="$1} NR==2{print "DBUS_PID="$1}')"
export DBUS_SESSION_BUS_ADDRESS

# Client coords (720x560): Stopwatch tab centre
# (331,30), Start/Stop (79,234), Lap (197,234), Reset
# (315,234); lap track x=706..712 (centre 709), track
# y=270 h=260, thumb h=95, centre y=317 (offset 0) /
# 403 (10) / 482 (19).
start_clock() {
    : > "$TMPDIR/clock.log"
    MARKHOR_CLOCK_GEOMETRY=160,90,720,560 markhor-clock >"$TMPDIR/clock.log" 2>&1 &
    CK_PID=$!
    i=0
    while [ $i -lt 30 ]; do
        grep -q "CLOCK_READY" "$TMPDIR/clock.log" && break
        sleep 1; i=$((i + 1))
    done
    grep -q "CLOCK_READY" "$TMPDIR/clock.log" \
      || fail "clock did not start"
    CWID=$(xdotool search --class markhor-clock | head -1)
    [ -n "$CWID" ] || CWID=$(xdotool search --name "Clock" | head -1)
    [ -n "$CWID" ] || fail "clock window not found"
    WX=$(xwininfo -id "$CWID" | awk '/Absolute upper-left X/ {print $4}')
    WY=$(xwininfo -id "$CWID" | awk '/Absolute upper-left Y/ {print $4}')
    echo "CLOCK_WINDOW x=$WX y=$WY laps=30 max=19 thumb_h=95"
    sleep 1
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
# Seed laps for real (no persistence): tab, Start, N Lap
# clicks, Stop.
seed_laps() { # $1 count
    click_rel 331 30 1
    click_rel 79 234 0.5
    grep -q "^CLOCK_SW_TOGGLE running=true" "$TMPDIR/clock.log" \
      || fail "stopwatch did not start"
    xdotool mousemove $(($WX + 197)) $(($WY + 234)) \
      click --repeat "$1" --delay 150 1
    sleep 0.5
    grep -q "^CLOCK_SW_LAP count=$1" "$TMPDIR/clock.log" \
      || fail "laps did not seed to $1"
    click_rel 79 234 0.5
    grep -q "^CLOCK_SW_TOGGLE running=false" "$TMPDIR/clock.log" \
      || fail "stopwatch did not stop"
}

start_session() { # $1 mode
    printf 'mode = "%s"\n' "$1" > "$HOME/.config/markhor/theme.toml"
    : > "$TMPDIR/session.log"
    markhor-session >"$TMPDIR/session.log" 2>&1 &
    SES_PID=$!
    sleep 5
    grep -q "SESSION_STARTED" "$TMPDIR/session.log" || fail "session did not start ($1)"
    start_clock
    seed_laps 30
}

run_light() {
    start_session light

    # --- Drag thumb to ~half travel (offset 10). ---
    drag_y 317 360 404
    sleep 0.4
    grep -q "CLOCK_LAP_SB_DRAG_BEGIN offset=0 max=19 " "$TMPDIR/clock.log" \
      || fail "drag begin at 0 (no jump on grab)"
    STEPS=$(grep -c "^CLOCK_LAP_SB_DRAG offset=" "$TMPDIR/clock.log")
    [ "$STEPS" -ge 2 ] || fail "drag steps ($STEPS)"
    MID=$(last_offset "$TMPDIR/clock.log" "^CLOCK_LAP_SB_DRAG offset=")
    [ "$MID" = "10" ] || fail "half offset ($MID of 19)"
    sh scripts/ov-capture.sh "$OUT/light-clock-stopwatch-dragging.png" || fail "capture dragging"
    release_y 404 1
    grep -q "^CLOCK_LAP_SB_DRAG_END offset=10 max=19" "$TMPDIR/clock.log" \
      || fail "drag end at 10"
    echo "GUI_CLOCK_LAP_SB_DRAG_OK steps=$STEPS offset=10 max=19"

    # --- Plain click on the thumb: no jump. Motion after
    # release: no scroll (drag really ended). Thumb at
    # offset 10 spans y=356..451, centre 403. ---
    click_rel 709 403 1
    ENDS=$(grep -c "^CLOCK_LAP_SB_DRAG_END offset=10 " "$TMPDIR/clock.log")
    [ "$ENDS" -eq 2 ] || fail "plain click no jump (ends=$ENDS)"
    BEFORE=$(grep -c "^CLOCK_LAP_SB_DRAG offset=" "$TMPDIR/clock.log")
    xdotool mousemove $(($WX + 709)) $(($WY + 300)); sleep 0.6
    xdotool mousemove $(($WX + 300)) $(($WY + 400)); sleep 0.6
    AFTER=$(grep -c "^CLOCK_LAP_SB_DRAG offset=" "$TMPDIR/clock.log")
    [ "$BEFORE" = "$AFTER" ] || fail "scroll after release ($BEFORE -> $AFTER)"
    echo "GUI_CLOCK_LAP_SB_CLICK_OK no-jump release-ends-drag"

    # --- Track click below the thumb: page on one screen
    # (11 rows, clamped to the end 19; Lap 1, previously
    # unreachable, is shown). Then above: page back. ---
    click_rel 709 522 1
    TARGET=$(last_offset "$TMPDIR/clock.log" "^CLOCK_LAP_SB_TRACK offset=")
    [ "$TARGET" = "19" ] || fail "track page to end (10 -> $TARGET)"
    sh scripts/ov-capture.sh "$OUT/light-clock-stopwatch-end.png" || fail "capture end"
    echo "GUI_CLOCK_LAP_SB_TRACK_OK page-to-end 10->19"
    click_rel 709 278 1
    TARGET2=$(last_offset "$TMPDIR/clock.log" "^CLOCK_LAP_SB_TRACK offset=")
    [ "$TARGET2" = "8" ] || fail "track page back (19 -> $TARGET2)"
    sh scripts/ov-capture.sh "$OUT/light-clock-stopwatch-paged-back.png" || fail "capture paged back"
    echo "GUI_CLOCK_LAP_SB_TRACK_OK page-back 19->8"

    # --- Drag back to the top: offset 0 (thumb at offset
    # 8 spans y=339..434, centre 386). ---
    drag_y 386 350 317
    sleep 0.4
    grep -q "CLOCK_LAP_SB_DRAG_BEGIN offset=8 max=19 " "$TMPDIR/clock.log" \
      || fail "drag begin at 8"
    TOPOFF=$(last_offset "$TMPDIR/clock.log" "^CLOCK_LAP_SB_DRAG offset=")
    [ "$TOPOFF" = "0" ] || fail "drag to top (offset=$TOPOFF)"
    release_y 317 1
    echo "GUI_CLOCK_LAP_SB_TOP_OK offset=0"

    # --- Wheel over the tabs/controls scrolls nothing;
    # wheel over the list scrolls 3 rows/notch clamped at
    # both ends. ---
    BEFORE=$(grep -c "^CLOCK_LAP_SCROLL " "$TMPDIR/clock.log" || true)
    xdotool mousemove $(($WX + 331)) $(($WY + 30))
    xdotool click --repeat 5 --delay 60 4; sleep 0.5
    xdotool mousemove $(($WX + 197)) $(($WY + 234))
    xdotool click --repeat 5 --delay 60 4; sleep 0.5
    AFTER=$(grep -c "^CLOCK_LAP_SCROLL " "$TMPDIR/clock.log" || true)
    [ "$BEFORE" = "$AFTER" ] || fail "wheel over tabs/controls scrolled laps ($BEFORE -> $AFTER)"
    xdotool mousemove $(($WX + 300)) $(($WY + 400))
    xdotool click --repeat 10 --delay 60 4; sleep 0.5
    WOFF=$(last_offset "$TMPDIR/clock.log" "^CLOCK_LAP_SCROLL offset=")
    [ "$WOFF" = "19" ] || fail "wheel over laps clamps at end (offset=$WOFF)"
    xdotool click --repeat 10 --delay 60 5; sleep 0.5
    WTOP=$(last_offset "$TMPDIR/clock.log" "^CLOCK_LAP_SCROLL offset=")
    [ "$WTOP" = "0" ] || fail "wheel clamps at top (offset=$WTOP)"
    echo "GUI_CLOCK_LAP_SB_WHEEL_OK list-only clamped"

    # --- Reset cannot strand the offset: drag to the end
    # (19), Reset, 12 fresh laps (max 1); a plain thumb
    # click then begins at offset 0, not 19. ---
    drag_y 317 404 482
    sleep 0.4
    ENDOFF=$(last_offset "$TMPDIR/clock.log" "^CLOCK_LAP_SB_DRAG offset=")
    [ "$ENDOFF" = "19" ] || fail "drag to end before reset (offset=$ENDOFF)"
    release_y 482 1
    click_rel 315 234 0.5
    grep -q "^CLOCK_SW_RESET" "$TMPDIR/clock.log" || fail "reset did not fire"
    click_rel 79 234 0.5
    xdotool mousemove $(($WX + 197)) $(($WY + 234)) \
      click --repeat 12 --delay 150 1
    sleep 0.5
    grep -q "^CLOCK_SW_LAP count=12" "$TMPDIR/clock.log" \
      || fail "fresh laps did not seed to 12"
    click_rel 79 234 0.5
    click_rel 709 389 1
    grep -q "CLOCK_LAP_SB_DRAG_BEGIN offset=0 max=1 " "$TMPDIR/clock.log" \
      || fail "offset stranded after reset"
    echo "GUI_CLOCK_LAP_SB_RESET_OK offset=0 max=1 no-strand"

    kill_pid "$CK_PID"; CK_PID=""; sleep 0.5
    stop_session
}
run_light

run_dark() {
    start_session dark
    drag_y 317 360 404
    sleep 0.4
    grep -q "CLOCK_LAP_SB_DRAG_BEGIN offset=0 max=19 " "$TMPDIR/clock.log" \
      || fail "drag begin (dark)"
    MID=$(last_offset "$TMPDIR/clock.log" "^CLOCK_LAP_SB_DRAG offset=")
    [ "$MID" = "10" ] || fail "half offset dark ($MID of 19)"
    sh scripts/ov-capture.sh "$OUT/dark-clock-stopwatch-dragging.png" || fail "capture dragging (dark)"
    release_y 404 1
    grep -q "^CLOCK_LAP_SB_DRAG_END offset=10 max=19" "$TMPDIR/clock.log" \
      || fail "drag end (dark)"
    echo "GUI_CLOCK_LAP_SB_DRAG_OK dark offset=10 max=19"
    kill_pid "$CK_PID"; CK_PID=""; sleep 0.5
    stop_session
}
run_dark

python3 - <<'PYEOF' || fail "screenshots missing/identical"
import glob, hashlib
files = sorted(glob.glob("docs/screenshots/v0.0.83/*.png"))
assert len(files) == 4, files
hashes = {hashlib.md5(open(f, "rb").read()).hexdigest() for f in files}
assert len(hashes) == 4, "duplicate screenshots"
print("V083_SHOTS_OK", len(files))
PYEOF
python3 scripts/audit-broken-spaces.py "$OUT" || fail "broken spaces audit"
echo "V083_PROOF_OK"
