#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# v091-proof.sh — v0.0.91 proof: Clock Add-city zone
# suggestions scrollbar.
#
# Audit: suggestions were .take(4) from the tz database,
# so a broad query silently hid every match past the 4th
# ("europe/b" matches 8 zones, "asia" 88) with no way to
# reach it. v0.0.91 scrolls the same 4-row viewport in
# row units: painted thumb (scrollbar_visibility token)
# in the gutter right of the suggestion buttons (track
# x=308, clear of the buttons ending at 304 and of the
# Add button below), shared appkit scrollbar math, one
# suggest_scrollbar geometry helper for paint + hit-test,
# press-on-thumb drag (grab offset preserved, no jump),
# track click pages/jumps per scrollbar_click checked
# before the city-row hits underneath, wheel over the
# suggestions scrolls suggestions instead of the city
# list (wheel elsewhere unchanged), clamped at both
# ends. The pick action carries the absolute zone, a
# query change resets the offset, resize/shorter lists
# clamp it, and short lists paint no thumb.
#
# Deterministic gate: GUI under Xvfb with 20 seeded
# cities in the proof HOME's clock.toml and the system
# tz database (asserted: "europe/b" = 8 zones, last
# Europe/Busingen). 720x560 window, 4 visible rows, max
# offset 4, page = 4 rows, track x=308..314 y=360 h=116,
# thumb h=58 (116*4/8), travel 58, thumb centre y=389 at
# offset 0, y=418 at offset 2, y=447 at 4.
# xdotool real press-move-release drags: drag thumb
# centre +29 px (offset 2), plain thumb click (no
# jump), motion after release (no scroll), track click
# below pages to the end (4; Europe/Busingen, previously
# hidden by the .take(4) cap, is the top row), track
# click above pages back (0), wheel over tabs/form
# scrolls no suggestions, wheel over the city rows
# scrolls cities not suggestions, wheel over the
# suggestions scrolls 3 rows/notch clamped at both
# ends, typing one more character resets the offset,
# resize taller from the end keeps the offset with the
# field/Add button unobscured, and clicking the last
# suggestion adds Europe/Busingen (the correct zone).
# (Wheel direction: scroll_direction defaults to
# natural, so button 4 scrolls on and button 5 back —
# the same scroll_factor formula the city list uses.)
# Dark run reseeds and repeats the drag.
# Captures docs/screenshots/v0.0.91/ (light + dark).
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
OUT=docs/screenshots/v0.0.91
mkdir -p "$OUT"; rm -f "$OUT"/*.png "$OUT"/exclusions.json
. "$(dirname "$0")/proof-common.sh"
export HOME="$PWD/target/v091-home-$RUN_ID"
export TMPDIR="$PWD/target/v091-tmp-$RUN_ID"
rm -rf "$HOME" "$TMPDIR"
mkdir -p "$HOME/.config/markhor" "$HOME/Desktop" "$HOME/Documents" \
  "$HOME/Downloads" "$HOME/Pictures" "$HOME/Music" "$TMPDIR"
printf 'comp_mode = "on"\n' > "$HOME/.config/markhor/wm.toml"
python3 - <<'PYEOF' || { echo "V091_FAIL: tz database europe/b count changed"; exit 1; }
import os
zones = []
for cont in ["Africa", "America", "Asia", "Atlantic", "Australia",
             "Europe", "Indian", "Pacific"]:
    d = "/usr/share/zoneinfo/" + cont
    for e in os.listdir(d):
        if os.path.isfile(os.path.join(d, e)):
            zones.append(cont + "/" + e)
hits = sorted(z for z in zones if "europe/b" in z.lower())
assert len(hits) == 8 and hits[-1] == "Europe/Busingen", hits
print("V091_SEED_OK europe/b=8 last=Europe/Busingen")
PYEOF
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
    echo "V091_FAIL: $1"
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
    if [ -z "${V091_KEEP:-}" ]; then
        rm -rf "$LOCKDIR" "$HOME" "$TMPDIR" 2>/dev/null || true
    else
        echo "V091_KEEP tmp=$TMPDIR home=$HOME"
        rm -rf "$LOCKDIR" 2>/dev/null || true
    fi
}
trap cleanup EXIT

Xvfb $DISP -screen 0 1280x800x24 >/dev/null 2>&1 &
_XV=$!; sleep 1; export DISPLAY=$DISP
eval "$(dbus-daemon --session --fork --print-address=1 --print-pid=1 | awk 'NR==1{print "DBUS_SESSION_BUS_ADDRESS="$1} NR==2{print "DBUS_PID="$1}')"
export DBUS_SESSION_BUS_ADDRESS

# Client coords (720x560): suggestion track x=308..314
# (centre 311), track y=360 h=116, thumb h=58,
# centre y=389 (offset 0) / 418 (2) / 447 (4); Add-city
# field centre (164,519).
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
    echo "CLOCK_WINDOW x=$WX y=$WY suggestions=8 max=4 thumb_h=58"
    sleep 1
    # World Clock is the default tab; type the query.
    click_rel 164 519 1
    xdotool type --delay 60 "europe/b"
    sleep 1
}
click_rel() { xdotool mousemove $(($WX + $1)) $(($WY + $2)) click 1; sleep "${3:-1}"; }
drag_y() {
    xdotool mousemove $(($WX + 311)) $(($WY + $1)) mousedown 1; sleep 0.5
    shift
    for _y in "$@"; do
        xdotool mousemove $(($WX + 311)) $(($WY + _y)); sleep 0.4
    done
}
release_y() { xdotool mousemove $(($WX + 311)) $(($WY + $1)) mouseup 1; sleep "${2:-1}"; }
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
    sh scripts/ov-capture.sh "$OUT/light-clock-suggest-default.png" \
      || fail "capture default"

    # --- Drag thumb centre +29 px (offset 2). ---
    drag_y 389 404 418
    sleep 0.4
    grep -q "CLOCK_SUGGEST_SB_DRAG_BEGIN offset=0 max=4 " "$TMPDIR/clock.log" \
      || fail "drag begin at 0 (no jump on grab)"
    STEPS=$(grep -c "^CLOCK_SUGGEST_SB_DRAG offset=" "$TMPDIR/clock.log")
    [ "$STEPS" -ge 1 ] || fail "drag steps ($STEPS)"
    MID=$(last_offset "$TMPDIR/clock.log" "^CLOCK_SUGGEST_SB_DRAG offset=")
    [ "$MID" = "2" ] || fail "drag offset ($MID of 4)"
    sh scripts/ov-capture.sh "$OUT/light-clock-suggest-dragging.png" \
      || fail "capture dragging"
    release_y 418 1
    grep -q "^CLOCK_SUGGEST_SB_DRAG_END offset=2 max=4" "$TMPDIR/clock.log" \
      || fail "drag end at 2"
    echo "GUI_CLOCK_SUGGEST_SB_DRAG_OK steps=$STEPS offset=2 max=4"

    # --- Plain click on the thumb: no jump. Motion after
    # release: no scroll (drag really ended). Thumb at
    # offset 2 spans y=389..447, centre 418. ---
    click_rel 311 418 1
    ENDS=$(grep -c "^CLOCK_SUGGEST_SB_DRAG_END offset=2 " "$TMPDIR/clock.log")
    [ "$ENDS" -eq 2 ] || fail "plain click no jump (ends=$ENDS)"
    BEFORE=$(grep -c "^CLOCK_SUGGEST_SB_DRAG offset=" "$TMPDIR/clock.log")
    xdotool mousemove $(($WX + 311)) $(($WY + 370)); sleep 0.6
    xdotool mousemove $(($WX + 500)) $(($WY + 300)); sleep 0.6
    AFTER=$(grep -c "^CLOCK_SUGGEST_SB_DRAG offset=" "$TMPDIR/clock.log")
    [ "$BEFORE" = "$AFTER" ] || fail "scroll after release ($BEFORE -> $AFTER)"
    echo "GUI_CLOCK_SUGGEST_SB_CLICK_OK no-jump release-ends-drag"

    # --- Track click below the thumb: page on one screen
    # (4 rows: 2->4 clamped; Europe/Busingen, previously
    # hidden by the .take(4) cap, is the top row). ---
    click_rel 311 465 1
    TARGET=$(last_offset "$TMPDIR/clock.log" "^CLOCK_SUGGEST_SB_TRACK offset=")
    [ "$TARGET" = "4" ] || fail "track page to end (2 -> $TARGET)"
    sh scripts/ov-capture.sh "$OUT/light-clock-suggest-end.png" \
      || fail "capture end"
    echo "GUI_CLOCK_SUGGEST_SB_TRACK_OK page-to-end 2->4"

    # --- Track click above the thumb: page back. Thumb at
    # offset 4 spans y=418..476. ---
    click_rel 311 365 1
    TARGET2=$(last_offset "$TMPDIR/clock.log" "^CLOCK_SUGGEST_SB_TRACK offset=")
    [ "$TARGET2" = "0" ] || fail "track page back (4 -> $TARGET2)"
    echo "GUI_CLOCK_SUGGEST_SB_TRACK_OK page-back 4->0"

    # --- Wheel over the tabs/form scrolls no suggestions;
    # wheel over the city rows scrolls cities not
    # suggestions; wheel over the suggestions scrolls
    # 3 rows/notch clamped at both ends. ---
    BEFORE=$(grep -c "^CLOCK_SUGGEST_SCROLL " "$TMPDIR/clock.log" || true)
    xdotool mousemove $(($WX + 207)) $(($WY + 30))
    xdotool click --repeat 3 --delay 60 4; sleep 0.5
    xdotool mousemove $(($WX + 164)) $(($WY + 519))
    xdotool click --repeat 3 --delay 60 4; sleep 0.5
    xdotool mousemove $(($WX + 500)) $(($WY + 350))
    xdotool click 4; sleep 0.5
    COFF=$(last_offset "$TMPDIR/clock.log" "^CLOCK_CITY_SCROLL offset=")
    [ "$COFF" = "3" ] || fail "wheel over city rows scrolls cities (offset=$COFF)"
    xdotool click 5; sleep 0.5
    COFF2=$(last_offset "$TMPDIR/clock.log" "^CLOCK_CITY_SCROLL offset=")
    [ "$COFF2" = "0" ] || fail "city rows wheel back (offset=$COFF2)"
    AFTER=$(grep -c "^CLOCK_SUGGEST_SCROLL " "$TMPDIR/clock.log" || true)
    [ "$BEFORE" = "$AFTER" ] || fail "wheel outside suggestions scrolled them ($BEFORE -> $AFTER)"
    xdotool mousemove $(($WX + 164)) $(($WY + 420))
    xdotool click --repeat 2 --delay 60 4; sleep 0.5
    WOFF=$(last_offset "$TMPDIR/clock.log" "^CLOCK_SUGGEST_SCROLL offset=")
    [ "$WOFF" = "4" ] || fail "wheel over suggestions clamps at end (offset=$WOFF)"
    xdotool click --repeat 2 --delay 60 5; sleep 0.5
    WTOP=$(last_offset "$TMPDIR/clock.log" "^CLOCK_SUGGEST_SCROLL offset=")
    [ "$WTOP" = "0" ] || fail "wheel clamps at top (offset=$WTOP)"
    echo "GUI_CLOCK_SUGGEST_SB_WHEEL_OK suggestions-only clamped"

    # --- Query change resets the offset: wheel to the
    # end, type "u" (3 matches, all fit, no thumb),
    # backspace back to 8 matches at offset 0. ---
    xdotool click --repeat 2 --delay 60 4; sleep 0.5
    WOFF2=$(last_offset "$TMPDIR/clock.log" "^CLOCK_SUGGEST_SCROLL offset=")
    [ "$WOFF2" = "4" ] || fail "wheel to end before query change (offset=$WOFF2)"
    xdotool type --delay 60 "u"; sleep 0.5
    grep -q "^CLOCK_SUGGEST_RESET offset=4" "$TMPDIR/clock.log" \
      || fail "query change did not reset offset"
    xdotool key BackSpace; sleep 0.5
    echo "GUI_CLOCK_SUGGEST_RESET_OK query-change offset=0"

    # --- Resize taller from the end offset: wheel back to
    # the end, then 720x640 keeps offset 4 with the last
    # suggestion on top and the field/Add button clear;
    # clicking it adds Europe/Busingen (absolute zone). ---
    xdotool mousemove $(($WX + 164)) $(($WY + 420))
    xdotool click --repeat 2 --delay 60 4; sleep 0.5
    WOFF3=$(last_offset "$TMPDIR/clock.log" "^CLOCK_SUGGEST_SCROLL offset=")
    [ "$WOFF3" = "4" ] || fail "wheel to end before resize (offset=$WOFF3)"
    xdotool windowsize "$CWID" 720 640; sleep 1
    xdotool windowmove "$CWID" 160 20; sleep 1
    WX=$(xwininfo -id "$CWID" | awk '/Absolute upper-left X/ {print $4}')
    WY=$(xwininfo -id "$CWID" | awk '/Absolute upper-left Y/ {print $4}')
    sh scripts/ov-capture.sh "$OUT/light-clock-suggest-tall.png" \
      || fail "capture tall"
    # Top slot at 640: fy=564, sy=440, centre 453.
    click_rel 164 453 1
    grep -q "^CLOCK_CITY_ADD tz=Europe/Busingen" "$TMPDIR/clock.log" \
      || fail "last suggestion did not add Europe/Busingen"
    python3 - "$HOME" <<'PYEOF' || fail "clock.toml missing Europe/Busingen"
import os, sys
text = open(os.path.join(sys.argv[1], ".config/markhor/clock.toml")).read()
assert text.count("[[cities]]") == 21, text.count("[[cities]]")
assert 'tz = "Europe/Busingen"' in text
print("GUI_CLOCK_SUGGEST_PICK_OK tz=Europe/Busingen cities=21")
PYEOF
    echo "GUI_CLOCK_SUGGEST_SB_TALL_OK offset-kept field-clear last-picked"

    kill_pid "$CK_PID"; CK_PID=""; sleep 0.5
    stop_session
}
run_light

# Dark run: reseed 20 cities, repeat the drag.
run_dark() {
    seed_cities
    start_session dark
    drag_y 389 404 418
    sleep 0.4
    grep -q "CLOCK_SUGGEST_SB_DRAG_BEGIN offset=0 max=4 " "$TMPDIR/clock.log" \
      || fail "drag begin (dark)"
    MID=$(last_offset "$TMPDIR/clock.log" "^CLOCK_SUGGEST_SB_DRAG offset=")
    [ "$MID" = "2" ] || fail "drag offset dark ($MID of 4)"
    sh scripts/ov-capture.sh "$OUT/dark-clock-suggest-dragging.png" \
      || fail "capture dragging (dark)"
    release_y 418 1
    grep -q "^CLOCK_SUGGEST_SB_DRAG_END offset=2 max=4" "$TMPDIR/clock.log" \
      || fail "drag end (dark)"
    echo "GUI_CLOCK_SUGGEST_SB_DRAG_OK dark offset=2 max=4"
    kill_pid "$CK_PID"; CK_PID=""; sleep 0.5
    stop_session
}
run_dark

python3 - <<'PYEOF' || fail "screenshots missing/identical"
import glob, hashlib
files = sorted(glob.glob("docs/screenshots/v0.0.91/*.png"))
assert len(files) == 5, files
hashes = {hashlib.md5(open(f, "rb").read()).hexdigest() for f in files}
assert len(hashes) == 5, "duplicate screenshots"
print("V091_SHOTS_OK", len(files))
PYEOF
python3 scripts/audit-broken-spaces.py "$OUT" || fail "broken spaces audit"
echo "V091_PROOF_OK"
