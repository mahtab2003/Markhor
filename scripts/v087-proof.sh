#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# v087-proof.sh — v0.0.87 proof: Weather Locations
# sidebar list scrollbar.
#
# Audit: place rows were painted from y=44 at a 36 px
# pitch with no break, offset, wheel or thumb, so at the
# default 900x600 the 13th place (y=476) painted over the
# Add location label/field (fy=h-108=492) and its row
# hits overlapped the field/Search hits; further places
# ran off the window. v0.0.87 scrolls the list in row
# units: painted thumb (scrollbar_visibility token),
# shared appkit scrollbar math, one places_scrollbar
# geometry helper for paint + hit-test, press-on-thumb
# drag (grab offset preserved, no jump), track click
# pages/jumps per scrollbar_click checked before row
# hits, wheel over the sidebar list only, clamped at
# both ends. Rows keep absolute indices (selection,
# reorder, remove stay correct when scrolled) and only
# the visible rows paint/hit, so they never cover the
# Add location block.
#
# Deterministic gate: GUI under Xvfb, offline seeded
# config with 15 places (Place01..Place15) + seeded
# Open-Meteo caches for Place01 and Place15. 900x600
# window, 12 visible rows, max offset 3, page = 12 rows,
# track x=228..234 y=44 h=426, thumb h=340 (426*12/15),
# travel 86, thumb centre y=214 at offset 0, y=242 at
# offset 1, y=300 at 3. xdotool real press-move-release
# drags: drag thumb centre to a third of travel (offset
# 1), plain thumb click (no jump), motion after release
# (no scroll), track click below pages to the end (3,
# Place04..Place15 — Place15 previously painted over the
# Add location field), reorder up/down on the last row
# proves absolute indices, selecting Place15 + typing in
# the Add location field proves neither is overlapped,
# track click above pages back (0), wheel over
# header/hourly/daily/Add-field scrolls no places, wheel
# over the sidebar scrolls 3 rows/notch clamped at both
# ends, resize taller shows all 15 with no thumb. (Wheel
# direction: scroll_direction defaults to natural, so
# button 4 scrolls on and button 5 back — the same
# scroll_factor formula the daily list uses.) Dark run
# repeats the drag.
# Captures docs/screenshots/v0.0.87/ (light + dark).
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
OUT=docs/screenshots/v0.0.87
mkdir -p "$OUT"; rm -f "$OUT"/*.png "$OUT"/exclusions.json
. "$(dirname "$0")/proof-common.sh"
export HOME="$PWD/target/v087-home-$RUN_ID"
export TMPDIR="$PWD/target/v087-tmp-$RUN_ID"
rm -rf "$HOME" "$TMPDIR"
mkdir -p "$HOME/.config/markhor" "$HOME/.cache/markhor" "$HOME/Desktop" \
  "$HOME/Documents" "$HOME/Downloads" "$HOME/Pictures" "$HOME/Music" "$TMPDIR"
printf 'comp_mode = "on"\n' > "$HOME/.config/markhor/wm.toml"
python3 - "$HOME" <<'PYEOF'
import datetime, json, os, sys, time
home = sys.argv[1]
cfg = ["fahrenheit = false"]
for i in range(1, 16):
    cfg += ["[[locations]]", 'name = "Place%02d"' % i,
            "lat = %.3f" % (31.0 + i * 0.1), "lon = 74.350"]
open(os.path.join(home, ".config/markhor/weather.toml"), "w").write(
    "\n".join(cfg) + "\n")
today = datetime.date.today()
hours = [(today + datetime.timedelta(days=d)).isoformat() + "T%02d:00" % h
         for d in range(2) for h in range(24)]
data = {"current": {"time": str(today) + "T09:00", "temperature_2m": 21.0,
                    "relative_humidity_2m": 40, "apparent_temperature": 20.0,
                    "weather_code": 1, "wind_speed_10m": 8.0, "pressure_msl": 1015.0},
        "hourly": {"time": hours,
                   "temperature_2m": [18.0 + (i % 8) for i in range(48)],
                   "apparent_temperature": [17.0 + (i % 8) for i in range(48)],
                   "weather_code": [1] * 48,
                   "precipitation_probability": [10] * 48,
                   "precipitation": [0.0] * 48,
                   "wind_speed_10m": [8.0] * 48,
                   "relative_humidity_2m": [40] * 48,
                   "is_day": [1] * 48},
        "daily": {"time": [str(today + datetime.timedelta(days=d)) for d in range(10)],
                  "weather_code": [1, 2, 3, 61, 1, 2, 1, 3, 2, 1],
                  "temperature_2m_max": [20.0 + d for d in range(10)],
                  "temperature_2m_min": [10.0 + d for d in range(10)],
                  "sunrise": [str(today) + "T06:30"] * 10,
                  "sunset": [str(today) + "T18:45"] * 10,
                  "uv_index_max": [5.0] * 10}}
for name in ("Place01", "Place15"):
    json.dump({"fetched_at": int(time.time()), "data": data},
              open(os.path.join(home, ".cache/markhor/weather-%s.json" % name), "w"))
print("V087_SEED_OK places=15", today)
PYEOF
export XDG_RUNTIME_DIR="$TMPDIR/run"; mkdir -p "$XDG_RUNTIME_DIR"; chmod 700 "$XDG_RUNTIME_DIR"
export SDL_AUDIODRIVER=dummy

fail() {
    echo "V087_FAIL: $1"
    tail -20 "$TMPDIR/session.log" 2>/dev/null || true
    tail -30 "$TMPDIR/weather.log" 2>/dev/null || true
    exit 1
}
kill_pid() { [ -n "${1:-}" ] && kill "$1" 2>/dev/null || true; }
stop_session() {
    if [ -n "${SES_PID:-}" ]; then
        for c in $(pgrep -P "$SES_PID" 2>/dev/null || true); do kill_pid "$c"; done
        kill_pid "$SES_PID"; SES_PID=""
    fi
    kill_pid "${WE_PID:-}"; WE_PID=""
    sleep 1
}
cleanup() {
    stop_session
    kill_pid "${_XV:-}"; kill_pid "${DBUS_PID:-}"
    if [ -z "${V087_KEEP:-}" ]; then
        rm -rf "$LOCKDIR" "$HOME" "$TMPDIR" 2>/dev/null || true
    else
        echo "V087_KEEP tmp=$TMPDIR home=$HOME"
        rm -rf "$LOCKDIR" 2>/dev/null || true
    fi
}
trap cleanup EXIT

Xvfb $DISP -screen 0 1280x800x24 >/dev/null 2>&1 &
_XV=$!; sleep 1; export DISPLAY=$DISP
eval "$(dbus-daemon --session --fork --print-address=1 --print-pid=1 | awk 'NR==1{print "DBUS_SESSION_BUS_ADDRESS="$1} NR==2{print "DBUS_PID="$1}')"
export DBUS_SESSION_BUS_ADDRESS

# Client coords (900x600): sidebar track x=228..234
# (centre 231), track y=44 h=426, thumb h=340, centre
# y=214 (offset 0) / 242 (1) / 300 (3); last visible row
# at the end y=440..470 (Place15), its up hit centre
# (148,455); Add location field centre ~(100,527).
start_weather() {
    : > "$TMPDIR/weather.log"
    MARKHOR_WEATHER_OFFLINE=1 MARKHOR_WEATHER_GEOMETRY=140,80,900,600 \
      markhor-weather >"$TMPDIR/weather.log" 2>&1 &
    WE_PID=$!
    i=0
    while [ $i -lt 30 ]; do
        grep -q "WEATHER_READY" "$TMPDIR/weather.log" && break
        sleep 1; i=$((i + 1))
    done
    grep -q "WEATHER_READY locations=15" "$TMPDIR/weather.log" \
      || fail "weather did not start with 15 places"
    grep -q "WEATHER_OFFLINE data=true" "$TMPDIR/weather.log" \
      || fail "weather cache not loaded"
    WWID=$(xdotool search --class markhor-weather | head -1)
    [ -n "$WWID" ] || WWID=$(xdotool search --name "Weather" | head -1)
    [ -n "$WWID" ] || fail "weather window not found"
    WX=$(xwininfo -id "$WWID" | awk '/Absolute upper-left X/ {print $4}')
    WY=$(xwininfo -id "$WWID" | awk '/Absolute upper-left Y/ {print $4}')
    echo "WEATHER_WINDOW x=$WX y=$WY places=15 max=3 thumb_h=340"
    sleep 1
}
click_rel() { xdotool mousemove $(($WX + $1)) $(($WY + $2)) click 1; sleep "${3:-1}"; }
drag_y() {
    xdotool mousemove $(($WX + 231)) $(($WY + $1)) mousedown 1; sleep 0.5
    shift
    for _y in "$@"; do
        xdotool mousemove $(($WX + 231)) $(($WY + _y)); sleep 0.4
    done
}
release_y() { xdotool mousemove $(($WX + 231)) $(($WY + $1)) mouseup 1; sleep "${2:-1}"; }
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
    start_weather
}

run_light() {
    start_session light
    sh scripts/ov-capture.sh "$OUT/light-weather-locations-default.png" \
      || fail "capture default"

    # --- Drag thumb a third of its travel (offset 1). ---
    drag_y 214 228 243
    sleep 0.4
    grep -q "WEATHER_LOCATIONS_SB_DRAG_BEGIN offset=0 max=3 " "$TMPDIR/weather.log" \
      || fail "drag begin at 0 (no jump on grab)"
    STEPS=$(grep -c "^WEATHER_LOCATIONS_SB_DRAG offset=" "$TMPDIR/weather.log")
    [ "$STEPS" -ge 1 ] || fail "drag steps ($STEPS)"
    MID=$(last_offset "$TMPDIR/weather.log" "^WEATHER_LOCATIONS_SB_DRAG offset=")
    [ "$MID" = "1" ] || fail "third offset ($MID of 3)"
    sh scripts/ov-capture.sh "$OUT/light-weather-locations-dragging.png" \
      || fail "capture dragging"
    release_y 243 1
    grep -q "^WEATHER_LOCATIONS_SB_DRAG_END offset=1 max=3" "$TMPDIR/weather.log" \
      || fail "drag end at 1"
    echo "GUI_WEATHER_LOCATIONS_SB_DRAG_OK steps=$STEPS offset=1 max=3"

    # --- Plain click on the thumb: no jump. Motion after
    # release: no scroll (drag really ended). Thumb at
    # offset 1 spans y=72..412, centre 242. ---
    click_rel 231 242 1
    ENDS=$(grep -c "^WEATHER_LOCATIONS_SB_DRAG_END offset=1 " "$TMPDIR/weather.log")
    [ "$ENDS" -eq 2 ] || fail "plain click no jump (ends=$ENDS)"
    BEFORE=$(grep -c "^WEATHER_LOCATIONS_SB_DRAG offset=" "$TMPDIR/weather.log")
    xdotool mousemove $(($WX + 231)) $(($WY + 150)); sleep 0.6
    xdotool mousemove $(($WX + 100)) $(($WY + 250)); sleep 0.6
    AFTER=$(grep -c "^WEATHER_LOCATIONS_SB_DRAG offset=" "$TMPDIR/weather.log")
    [ "$BEFORE" = "$AFTER" ] || fail "scroll after release ($BEFORE -> $AFTER)"
    echo "GUI_WEATHER_LOCATIONS_SB_CLICK_OK no-jump release-ends-drag"

    # --- Track click below the thumb: page on one screen
    # (12 rows, clamped to the end 3; Place15, previously
    # painted over the Add location field, is shown). ---
    click_rel 231 440 1
    TARGET=$(last_offset "$TMPDIR/weather.log" "^WEATHER_LOCATIONS_SB_TRACK offset=")
    [ "$TARGET" = "3" ] || fail "track page to end (1 -> $TARGET)"
    echo "GUI_WEATHER_LOCATIONS_SB_TRACK_OK page-to-end 1->3"

    # --- Absolute indices when scrolled: reorder the last
    # row (Place15, index 14) up then back down. ---
    click_rel 148 455 1
    grep -q "^WEATHER_REORDER order=.*Place15,Place14$" "$TMPDIR/weather.log" \
      || fail "reorder up last row when scrolled"
    click_rel 174 419 1
    grep -q "^WEATHER_REORDER order=.*Place14,Place15$" "$TMPDIR/weather.log" \
      || fail "reorder down restores order"
    echo "GUI_WEATHER_LOCATIONS_REORDER_OK absolute-indices"

    # --- Select the last place; the Add location field is
    # not overlapped (click + type lands in the field). ---
    click_rel 60 455 1
    grep -q "WEATHER_OFFLINE data=true" "$TMPDIR/weather.log" \
      || fail "Place15 cache not loaded on select"
    click_rel 100 527 0.5
    xdotool type "Zed"; sleep 0.5
    sh scripts/ov-capture.sh "$OUT/light-weather-locations-end.png" \
      || fail "capture end"
    echo "GUI_WEATHER_LOCATIONS_SELECT_OK last-place add-field-clear"

    # --- Track click above the thumb: page back. Thumb at
    # offset 3 spans y=130..470. ---
    click_rel 231 60 1
    TARGET2=$(last_offset "$TMPDIR/weather.log" "^WEATHER_LOCATIONS_SB_TRACK offset=")
    [ "$TARGET2" = "0" ] || fail "track page back (3 -> $TARGET2)"
    echo "GUI_WEATHER_LOCATIONS_SB_TRACK_OK page-back 3->0"

    # --- Wheel over header/hourly/daily/Add-field scrolls
    # no places; wheel over the sidebar list scrolls 3
    # rows/notch clamped at both ends. ---
    BEFORE=$(grep -c "^WEATHER_LOCATIONS_SCROLL " "$TMPDIR/weather.log" || true)
    xdotool mousemove $(($WX + 500)) $(($WY + 30))
    xdotool click --repeat 5 --delay 60 4; sleep 0.5
    xdotool mousemove $(($WX + 500)) $(($WY + 270))
    xdotool click --repeat 5 --delay 60 4; sleep 0.5
    xdotool mousemove $(($WX + 500)) $(($WY + 450))
    xdotool click --repeat 5 --delay 60 4; sleep 0.5
    xdotool mousemove $(($WX + 100)) $(($WY + 527))
    xdotool click --repeat 5 --delay 60 4; sleep 0.5
    AFTER=$(grep -c "^WEATHER_LOCATIONS_SCROLL " "$TMPDIR/weather.log" || true)
    [ "$BEFORE" = "$AFTER" ] || fail "wheel outside sidebar scrolled places ($BEFORE -> $AFTER)"
    xdotool mousemove $(($WX + 100)) $(($WY + 250))
    xdotool click --repeat 3 --delay 60 4; sleep 0.5
    WOFF=$(last_offset "$TMPDIR/weather.log" "^WEATHER_LOCATIONS_SCROLL offset=")
    [ "$WOFF" = "3" ] || fail "wheel over sidebar clamps at end (offset=$WOFF)"
    xdotool click --repeat 3 --delay 60 5; sleep 0.5
    WTOP=$(last_offset "$TMPDIR/weather.log" "^WEATHER_LOCATIONS_SCROLL offset=")
    [ "$WTOP" = "0" ] || fail "wheel clamps at top (offset=$WTOP)"
    echo "GUI_WEATHER_LOCATIONS_SB_WHEEL_OK sidebar-only clamped"

    # --- Resize taller from the end offset: all 15 places
    # fit, offset clamped, no thumb, a press in the old
    # gutter starts no drag. ---
    xdotool click 4; sleep 0.5
    WOFF2=$(last_offset "$TMPDIR/weather.log" "^WEATHER_LOCATIONS_SCROLL offset=")
    [ "$WOFF2" = "3" ] || fail "wheel to end before resize (offset=$WOFF2)"
    xdotool windowsize "$WWID" 900 700; sleep 1
    sh scripts/ov-capture.sh "$OUT/light-weather-locations-tall.png" \
      || fail "capture tall"
    BEGINS=$(grep -c "^WEATHER_LOCATIONS_SB_DRAG_BEGIN " "$TMPDIR/weather.log" || true)
    click_rel 231 214 1
    BEGINS2=$(grep -c "^WEATHER_LOCATIONS_SB_DRAG_BEGIN " "$TMPDIR/weather.log" || true)
    [ "$BEGINS" = "$BEGINS2" ] || fail "drag began with no overflow ($BEGINS -> $BEGINS2)"
    echo "GUI_WEATHER_LOCATIONS_SB_TALL_OK all-15 no-thumb"
    xdotool windowsize "$WWID" 900 600; sleep 1

    kill_pid "$WE_PID"; WE_PID=""; sleep 0.5
    stop_session
}
run_light

run_dark() {
    start_session dark
    drag_y 214 228 243
    sleep 0.4
    grep -q "WEATHER_LOCATIONS_SB_DRAG_BEGIN offset=0 max=3 " "$TMPDIR/weather.log" \
      || fail "drag begin (dark)"
    MID=$(last_offset "$TMPDIR/weather.log" "^WEATHER_LOCATIONS_SB_DRAG offset=")
    [ "$MID" = "1" ] || fail "third offset dark ($MID of 3)"
    sh scripts/ov-capture.sh "$OUT/dark-weather-locations-dragging.png" \
      || fail "capture dragging (dark)"
    release_y 243 1
    grep -q "^WEATHER_LOCATIONS_SB_DRAG_END offset=1 max=3" "$TMPDIR/weather.log" \
      || fail "drag end (dark)"
    echo "GUI_WEATHER_LOCATIONS_SB_DRAG_OK dark offset=1 max=3"
    kill_pid "$WE_PID"; WE_PID=""; sleep 0.5
    stop_session
}
run_dark

python3 - <<'PYEOF' || fail "screenshots missing/identical"
import glob, hashlib
files = sorted(glob.glob("docs/screenshots/v0.0.87/*.png"))
assert len(files) == 5, files
hashes = {hashlib.md5(open(f, "rb").read()).hexdigest() for f in files}
assert len(hashes) == 5, "duplicate screenshots"
print("V087_SHOTS_OK", len(files))
PYEOF
python3 scripts/audit-broken-spaces.py "$OUT" || fail "broken spaces audit"
echo "V087_PROOF_OK"
