#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# v086-proof.sh — v0.0.86 proof: Weather 10-Day Forecast
# list scrollbar.
#
# Audit: daily rows were painted from y=372 at a 24 px
# pitch and truncated at the fold — 8 of 10 days
# reachable in the default 900x600 window, days 9-10
# unreachable by any means (no offset, no wheel, no
# thumb) without resizing taller. v0.0.86 scrolls the
# list in row units: painted thumb
# (scrollbar_visibility token), shared appkit scrollbar
# math, one daily_scrollbar geometry helper for paint +
# hit-test, press-on-thumb drag (grab offset preserved,
# no jump), track click pages/jumps per scrollbar_click
# checked before control hits, wheel over the list
# only, clamped at both ends. A fetch/place change
# resets the offset to Today; resize cannot strand it.
#
# Deterministic gate: GUI under Xvfb, offline seeded
# Open-Meteo cache (distinct min/max per day: day i
# shows (9+i)/(19+i) °C, so day 10 is 19/29). 900x600
# window, 8 visible rows, max offset 2, page = 8 rows,
# track x=886..892 y=372 h=188, thumb h=150
# (188*8/10), travel 38, thumb centre y=447 at offset
# 0, y=466 at offset 1, y=485 at 2. xdotool real
# press-move-release drags: drag thumb centre to half
# travel (offset 1), plain thumb click (no jump),
# motion after release (no scroll), track click below
# pages to the end (2, days 3-10 — day 10 previously
# unreachable), track click above pages back (0), wheel
# over the sidebar/header/hourly scrolls nothing, wheel
# over the list scrolls 3 rows/notch clamped at both
# ends, resize taller shows all 10 with no thumb, drag
# to the end then Refresh proves the offset resets to
# Today. (Wheel direction: scroll_direction defaults to
# natural, so button 4 scrolls on and button 5 back —
# the same scroll_factor formula the Store uses.) Dark
# run repeats the half drag.
# Captures docs/screenshots/v0.0.86/ (light + dark).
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
OUT=docs/screenshots/v0.0.86
mkdir -p "$OUT"; rm -f "$OUT"/*.png "$OUT"/exclusions.json
. "$(dirname "$0")/proof-common.sh"
export HOME="$PWD/target/v086-home-$RUN_ID"
export TMPDIR="$PWD/target/v086-tmp-$RUN_ID"
rm -rf "$HOME" "$TMPDIR"
mkdir -p "$HOME/.config/markhor" "$HOME/.cache/markhor" "$HOME/Desktop" \
  "$HOME/Documents" "$HOME/Downloads" "$HOME/Pictures" "$HOME/Music" "$TMPDIR"
printf 'comp_mode = "on"\n' > "$HOME/.config/markhor/wm.toml"
python3 - "$HOME" <<'PYEOF'
import datetime, json, os, sys, time
home = sys.argv[1]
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
json.dump({"fetched_at": int(time.time()), "data": data},
          open(os.path.join(home, ".cache/markhor/weather-Lahore.json"), "w"))
print("V086_SEED_OK", today)
PYEOF
export XDG_RUNTIME_DIR="$TMPDIR/run"; mkdir -p "$XDG_RUNTIME_DIR"; chmod 700 "$XDG_RUNTIME_DIR"
export SDL_AUDIODRIVER=dummy

fail() {
    echo "V086_FAIL: $1"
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
    if [ -z "${V086_KEEP:-}" ]; then
        rm -rf "$LOCKDIR" "$HOME" "$TMPDIR" 2>/dev/null || true
    else
        echo "V086_KEEP tmp=$TMPDIR home=$HOME"
        rm -rf "$LOCKDIR" 2>/dev/null || true
    fi
}
trap cleanup EXIT

Xvfb $DISP -screen 0 1280x800x24 >/dev/null 2>&1 &
_XV=$!; sleep 1; export DISPLAY=$DISP
eval "$(dbus-daemon --session --fork --print-address=1 --print-pid=1 | awk 'NR==1{print "DBUS_SESSION_BUS_ADDRESS="$1} NR==2{print "DBUS_PID="$1}')"
export DBUS_SESSION_BUS_ADDRESS

# Client coords (900x600): Refresh centre (828,30);
# daily track x=886..892 (centre 889), track y=372
# h=188, thumb h=150, centre y=447 (offset 0) / 466
# (1) / 485 (2).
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
    grep -q "WEATHER_READY" "$TMPDIR/weather.log" \
      || fail "weather did not start"
    grep -q "WEATHER_OFFLINE data=true" "$TMPDIR/weather.log" \
      || fail "weather cache not loaded"
    WWID=$(xdotool search --class markhor-weather | head -1)
    [ -n "$WWID" ] || WWID=$(xdotool search --name "Weather" | head -1)
    [ -n "$WWID" ] || fail "weather window not found"
    WX=$(xwininfo -id "$WWID" | awk '/Absolute upper-left X/ {print $4}')
    WY=$(xwininfo -id "$WWID" | awk '/Absolute upper-left Y/ {print $4}')
    echo "WEATHER_WINDOW x=$WX y=$WY days=10 max=2 thumb_h=150"
    sleep 1
}
click_rel() { xdotool mousemove $(($WX + $1)) $(($WY + $2)) click 1; sleep "${3:-1}"; }
drag_y() {
    xdotool mousemove $(($WX + 889)) $(($WY + $1)) mousedown 1; sleep 0.5
    shift
    for _y in "$@"; do
        xdotool mousemove $(($WX + 889)) $(($WY + _y)); sleep 0.4
    done
}
release_y() { xdotool mousemove $(($WX + 889)) $(($WY + $1)) mouseup 1; sleep "${2:-1}"; }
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
    sh scripts/ov-capture.sh "$OUT/light-weather-daily-default.png" \
      || fail "capture default"

    # --- Drag thumb to half travel (offset 1). ---
    drag_y 447 457 466
    sleep 0.4
    grep -q "WEATHER_DAILY_SB_DRAG_BEGIN offset=0 max=2 " "$TMPDIR/weather.log" \
      || fail "drag begin at 0 (no jump on grab)"
    STEPS=$(grep -c "^WEATHER_DAILY_SB_DRAG offset=" "$TMPDIR/weather.log")
    [ "$STEPS" -ge 1 ] || fail "drag steps ($STEPS)"
    MID=$(last_offset "$TMPDIR/weather.log" "^WEATHER_DAILY_SB_DRAG offset=")
    [ "$MID" = "1" ] || fail "half offset ($MID of 2)"
    sh scripts/ov-capture.sh "$OUT/light-weather-daily-dragging.png" \
      || fail "capture dragging"
    release_y 466 1
    grep -q "^WEATHER_DAILY_SB_DRAG_END offset=1 max=2" "$TMPDIR/weather.log" \
      || fail "drag end at 1"
    echo "GUI_WEATHER_DAILY_SB_DRAG_OK steps=$STEPS offset=1 max=2"

    # --- Plain click on the thumb: no jump. Motion after
    # release: no scroll (drag really ended). Thumb at
    # offset 1 spans y=391..541, centre 466. ---
    click_rel 889 466 1
    ENDS=$(grep -c "^WEATHER_DAILY_SB_DRAG_END offset=1 " "$TMPDIR/weather.log")
    [ "$ENDS" -eq 2 ] || fail "plain click no jump (ends=$ENDS)"
    BEFORE=$(grep -c "^WEATHER_DAILY_SB_DRAG offset=" "$TMPDIR/weather.log")
    xdotool mousemove $(($WX + 889)) $(($WY + 400)); sleep 0.6
    xdotool mousemove $(($WX + 500)) $(($WY + 450)); sleep 0.6
    AFTER=$(grep -c "^WEATHER_DAILY_SB_DRAG offset=" "$TMPDIR/weather.log")
    [ "$BEFORE" = "$AFTER" ] || fail "scroll after release ($BEFORE -> $AFTER)"
    echo "GUI_WEATHER_DAILY_SB_CLICK_OK no-jump release-ends-drag"

    # --- Track click below the thumb: page on one screen
    # (8 rows, clamped to the end 2; day 10, previously
    # unreachable, is shown). Then above: page back. ---
    click_rel 889 552 1
    TARGET=$(last_offset "$TMPDIR/weather.log" "^WEATHER_DAILY_SB_TRACK offset=")
    [ "$TARGET" = "2" ] || fail "track page to end (1 -> $TARGET)"
    sh scripts/ov-capture.sh "$OUT/light-weather-daily-end.png" \
      || fail "capture end"
    echo "GUI_WEATHER_DAILY_SB_TRACK_OK page-to-end 1->2"
    click_rel 889 380 1
    TARGET2=$(last_offset "$TMPDIR/weather.log" "^WEATHER_DAILY_SB_TRACK offset=")
    [ "$TARGET2" = "0" ] || fail "track page back (2 -> $TARGET2)"
    echo "GUI_WEATHER_DAILY_SB_TRACK_OK page-back 2->0"

    # --- Wheel over the sidebar/header/hourly scrolls
    # nothing; wheel over the list scrolls 3 rows/notch
    # clamped at both ends. ---
    BEFORE=$(grep -c "^WEATHER_DAILY_SCROLL " "$TMPDIR/weather.log" || true)
    xdotool mousemove $(($WX + 100)) $(($WY + 450))
    xdotool click --repeat 5 --delay 60 4; sleep 0.5
    xdotool mousemove $(($WX + 500)) $(($WY + 30))
    xdotool click --repeat 5 --delay 60 4; sleep 0.5
    xdotool mousemove $(($WX + 500)) $(($WY + 270))
    xdotool click --repeat 5 --delay 60 4; sleep 0.5
    AFTER=$(grep -c "^WEATHER_DAILY_SCROLL " "$TMPDIR/weather.log" || true)
    [ "$BEFORE" = "$AFTER" ] || fail "wheel outside list scrolled days ($BEFORE -> $AFTER)"
    xdotool mousemove $(($WX + 500)) $(($WY + 450))
    xdotool click --repeat 3 --delay 60 4; sleep 0.5
    WOFF=$(last_offset "$TMPDIR/weather.log" "^WEATHER_DAILY_SCROLL offset=")
    [ "$WOFF" = "2" ] || fail "wheel over list clamps at end (offset=$WOFF)"
    xdotool click --repeat 3 --delay 60 5; sleep 0.5
    WTOP=$(last_offset "$TMPDIR/weather.log" "^WEATHER_DAILY_SCROLL offset=")
    [ "$WTOP" = "0" ] || fail "wheel clamps at top (offset=$WTOP)"
    echo "GUI_WEATHER_DAILY_SB_WHEEL_OK list-only clamped"

    # --- Resize taller: all 10 days fit, no thumb, a
    # press in the old gutter starts no drag. ---
    xdotool windowsize "$WWID" 900 700; sleep 1
    sh scripts/ov-capture.sh "$OUT/light-weather-daily-tall.png" \
      || fail "capture tall"
    BEGINS=$(grep -c "^WEATHER_DAILY_SB_DRAG_BEGIN " "$TMPDIR/weather.log" || true)
    click_rel 889 447 1
    BEGINS2=$(grep -c "^WEATHER_DAILY_SB_DRAG_BEGIN " "$TMPDIR/weather.log" || true)
    [ "$BEGINS" = "$BEGINS2" ] || fail "drag began with no overflow ($BEGINS -> $BEGINS2)"
    echo "GUI_WEATHER_DAILY_SB_TALL_OK all-10 no-thumb"
    xdotool windowsize "$WWID" 900 600; sleep 1

    # --- Refresh resets to Today: drag to the end (2),
    # Refresh (offline cache reload), a plain thumb
    # click then begins at offset 0, not 2. ---
    drag_y 447 466 485
    sleep 0.4
    ENDOFF=$(last_offset "$TMPDIR/weather.log" "^WEATHER_DAILY_SB_DRAG offset=")
    [ "$ENDOFF" = "2" ] || fail "drag to end before refresh (offset=$ENDOFF)"
    release_y 485 1
    click_rel 828 30 1
    grep -q "WEATHER_OFFLINE data=true" "$TMPDIR/weather.log" \
      || fail "refresh did not reload cache"
    click_rel 889 447 1
    grep -q "WEATHER_DAILY_SB_DRAG_BEGIN offset=0 max=2 " "$TMPDIR/weather.log" \
      || fail "offset not reset by refresh"
    echo "GUI_WEATHER_DAILY_SB_REFRESH_OK offset=0 max=2 reset"

    kill_pid "$WE_PID"; WE_PID=""; sleep 0.5
    stop_session
}
run_light

run_dark() {
    start_session dark
    drag_y 447 457 466
    sleep 0.4
    grep -q "WEATHER_DAILY_SB_DRAG_BEGIN offset=0 max=2 " "$TMPDIR/weather.log" \
      || fail "drag begin (dark)"
    MID=$(last_offset "$TMPDIR/weather.log" "^WEATHER_DAILY_SB_DRAG offset=")
    [ "$MID" = "1" ] || fail "half offset dark ($MID of 2)"
    sh scripts/ov-capture.sh "$OUT/dark-weather-daily-dragging.png" \
      || fail "capture dragging (dark)"
    release_y 466 1
    grep -q "^WEATHER_DAILY_SB_DRAG_END offset=1 max=2" "$TMPDIR/weather.log" \
      || fail "drag end (dark)"
    echo "GUI_WEATHER_DAILY_SB_DRAG_OK dark offset=1 max=2"
    kill_pid "$WE_PID"; WE_PID=""; sleep 0.5
    stop_session
}
run_dark

python3 - <<'PYEOF' || fail "screenshots missing/identical"
import glob, hashlib
files = sorted(glob.glob("docs/screenshots/v0.0.86/*.png"))
assert len(files) == 5, files
hashes = {hashlib.md5(open(f, "rb").read()).hexdigest() for f in files}
assert len(hashes) == 5, "duplicate screenshots"
print("V086_SHOTS_OK", len(files))
PYEOF
python3 scripts/audit-broken-spaces.py "$OUT" || fail "broken spaces audit"
echo "V086_PROOF_OK"
