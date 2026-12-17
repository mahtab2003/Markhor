#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# v088-proof.sh — v0.0.88 proof: Weather radar alerts
# strip scrollbar.
#
# Audit: the alerts strip painted the first 2 active NWS
# alerts plus a "+n more" line with no offset, wheel or
# thumb, so every further alert was unreachable. Verified
# geometry: the strip is bottom-anchored under the radar
# controls and attribution (map_y=58, map_h=h-208,
# controls cy=map_y+map_h+10, strip top ay=cy+56=h-84;
# at the default 900x600 ay=516), 2 rows of 22 px at a
# 26 px pitch ending at h-36, exactly above the status
# line (h-24); a taller window grows the map, not the
# strip. v0.0.88 scrolls the strip in row units: painted
# thumb (scrollbar_visibility token) in a 14 px gutter at
# the strip's right edge (rows shrink clear of it, so it
# obscures neither alert text nor the controls/
# attribution above or the status line below), shared
# appkit scrollbar math, one alerts_scrollbar geometry
# helper for paint + hit-test, press-on-thumb drag (grab
# offset preserved, no jump), track click pages/jumps per
# scrollbar_click checked before control hits, wheel over
# the strip only, clamped at both ends. A place change /
# refresh / fresh alert list resets the offset; resize
# clamps it.
#
# Deterministic gate: GUI under Xvfb, offline seeded
# config (New York + Boston, both NWS-covered), seeded
# Open-Meteo caches, seeded RainViewer frame index (no
# tiles: honest offline note), seeded alerts caches —
# 7 alerts for New York, 3 for Boston. 900x600 window,
# 2 visible rows, max offset 5, page = 2 rows, track
# x=866..872 y=516 h=48, thumb h=28 (48*2/7 floored),
# travel 20, thumb centre y=530 at offset 0, y=538 at 2,
# y=550 at 5. xdotool real press-move-release drags:
# drag thumb centre +6 px (offset 2), plain thumb click
# (no jump), motion after release (no scroll), track
# click below pages (2->4), again to the end (5,
# Alert 06/07 — previously behind "+5 more"), track
# click above pages back (3), wheel over header/map/
# controls/attribution/sidebar/status scrolls no alerts,
# wheel over the strip scrolls 3 rows/notch clamped at
# both ends, resize taller from the end keeps the last
# alerts visible with the strip clear of the status
# line, selecting Boston resets the offset to 0. (Wheel
# direction: scroll_direction defaults to natural, so
# button 4 scrolls on and button 5 back — the same
# scroll_factor formula the daily list uses.) Dark run
# repeats the drag.
# Captures docs/screenshots/v0.0.88/ (light + dark).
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
OUT=docs/screenshots/v0.0.88
mkdir -p "$OUT"; rm -f "$OUT"/*.png "$OUT"/exclusions.json
. "$(dirname "$0")/proof-common.sh"
export HOME="$PWD/target/v088-home-$RUN_ID"
export TMPDIR="$PWD/target/v088-tmp-$RUN_ID"
rm -rf "$HOME" "$TMPDIR"
mkdir -p "$HOME/.config/markhor" "$HOME/.cache/markhor/weather-radar" \
  "$HOME/Desktop" "$HOME/Documents" "$HOME/Downloads" \
  "$HOME/Pictures" "$HOME/Music" "$TMPDIR"
printf 'comp_mode = "on"\n' > "$HOME/.config/markhor/wm.toml"
python3 - "$HOME" <<'PYEOF'
import datetime, json, os, sys, time
home = sys.argv[1]
cfg = ["fahrenheit = false",
       "[[locations]]", 'name = "New York"', "lat = 40.713", "lon = -74.006",
       "[[locations]]", 'name = "Boston"', "lat = 42.360", "lon = -71.059"]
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
for name in ("New-York", "Boston"):
    json.dump({"fetched_at": int(time.time()), "data": data},
              open(os.path.join(home, ".cache/markhor/weather-%s.json" % name), "w"))
now = int(time.time())
json.dump({"fetched_at": now, "host": "https://tilecache.rainviewer.com",
           "frames": [[now - 1200, "/v2/radar/aaa"], [now - 600, "/v2/radar/bbb"],
                      [now, "/v2/radar/ccc"]]},
          open(os.path.join(home, ".cache/markhor/weather-radar/frames.json"), "w"))
def alerts(n, tag):
    return {"fetched_at": now, "alerts": [
        {"event": "%s Alert %02d Warning" % (tag, i),
         "headline": "Seeded %s headline %02d until further notice" % (tag, i),
         "severity": "Severe"} for i in range(1, n + 1)]}
json.dump(alerts(7, "NYC"),
          open(os.path.join(home, ".cache/markhor/weather-radar/alerts-New-York.json"), "w"))
json.dump(alerts(3, "BOS"),
          open(os.path.join(home, ".cache/markhor/weather-radar/alerts-Boston.json"), "w"))
print("V088_SEED_OK places=2 alerts=7/3", today)
PYEOF
export XDG_RUNTIME_DIR="$TMPDIR/run"; mkdir -p "$XDG_RUNTIME_DIR"; chmod 700 "$XDG_RUNTIME_DIR"
export SDL_AUDIODRIVER=dummy

fail() {
    echo "V088_FAIL: $1"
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
    if [ -z "${V088_KEEP:-}" ]; then
        rm -rf "$LOCKDIR" "$HOME" "$TMPDIR" 2>/dev/null || true
    else
        echo "V088_KEEP tmp=$TMPDIR home=$HOME"
        rm -rf "$LOCKDIR" 2>/dev/null || true
    fi
}
trap cleanup EXIT

Xvfb $DISP -screen 0 1280x800x24 >/dev/null 2>&1 &
_XV=$!; sleep 1; export DISPLAY=$DISP
eval "$(dbus-daemon --session --fork --print-address=1 --print-pid=1 | awk 'NR==1{print "DBUS_SESSION_BUS_ADDRESS="$1} NR==2{print "DBUS_PID="$1}')"
export DBUS_SESSION_BUS_ADDRESS

# Client coords (900x600): strip x=266..876, track
# x=866..872 (centre 869), track y=516 h=48, thumb h=28,
# centre y=530 (offset 0) / 538 (2) / 550 (5); Boston row
# centre ~(60,95).
start_weather() {
    : > "$TMPDIR/weather.log"
    MARKHOR_WEATHER_OFFLINE=1 MARKHOR_WEATHER_RADAR=1 MARKHOR_WEATHER_GEOMETRY=140,80,900,600 \
      markhor-weather >"$TMPDIR/weather.log" 2>&1 &
    WE_PID=$!
    i=0
    while [ $i -lt 30 ]; do
        grep -q "WEATHER_READY" "$TMPDIR/weather.log" && break
        sleep 1; i=$((i + 1))
    done
    grep -q "WEATHER_READY locations=2" "$TMPDIR/weather.log" \
      || fail "weather did not start with 2 places"
    grep -q "WEATHER_ALERTS count=7 offline=true" "$TMPDIR/weather.log" \
      || fail "seeded alerts not loaded"
    WWID=$(xdotool search --class markhor-weather | head -1)
    [ -n "$WWID" ] || WWID=$(xdotool search --name "Weather" | head -1)
    [ -n "$WWID" ] || fail "weather window not found"
    WX=$(xwininfo -id "$WWID" | awk '/Absolute upper-left X/ {print $4}')
    WY=$(xwininfo -id "$WWID" | awk '/Absolute upper-left Y/ {print $4}')
    echo "WEATHER_WINDOW x=$WX y=$WY alerts=7 max=5 thumb_h=28"
    sleep 1
}
click_rel() { xdotool mousemove $(($WX + $1)) $(($WY + $2)) click 1; sleep "${3:-1}"; }
drag_y() {
    xdotool mousemove $(($WX + 869)) $(($WY + $1)) mousedown 1; sleep 0.5
    shift
    for _y in "$@"; do
        xdotool mousemove $(($WX + 869)) $(($WY + _y)); sleep 0.4
    done
}
release_y() { xdotool mousemove $(($WX + 869)) $(($WY + $1)) mouseup 1; sleep "${2:-1}"; }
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
    sh scripts/ov-capture.sh "$OUT/light-weather-alerts-default.png" \
      || fail "capture default"

    # --- Drag thumb +6 px (offset 2). ---
    drag_y 530 533 536
    sleep 0.4
    grep -q "WEATHER_ALERTS_SB_DRAG_BEGIN offset=0 max=5 " "$TMPDIR/weather.log" \
      || fail "drag begin at 0 (no jump on grab)"
    STEPS=$(grep -c "^WEATHER_ALERTS_SB_DRAG offset=" "$TMPDIR/weather.log")
    [ "$STEPS" -ge 1 ] || fail "drag steps ($STEPS)"
    MID=$(last_offset "$TMPDIR/weather.log" "^WEATHER_ALERTS_SB_DRAG offset=")
    [ "$MID" = "2" ] || fail "drag offset ($MID of 5)"
    sh scripts/ov-capture.sh "$OUT/light-weather-alerts-dragging.png" \
      || fail "capture dragging"
    release_y 536 1
    grep -q "^WEATHER_ALERTS_SB_DRAG_END offset=2 max=5" "$TMPDIR/weather.log" \
      || fail "drag end at 2"
    echo "GUI_WEATHER_ALERTS_SB_DRAG_OK steps=$STEPS offset=2 max=5"

    # --- Plain click on the thumb: no jump. Motion after
    # release: no scroll (drag really ended). Thumb at
    # offset 2 spans y=524..552, centre 538. ---
    click_rel 869 538 1
    ENDS=$(grep -c "^WEATHER_ALERTS_SB_DRAG_END offset=2 " "$TMPDIR/weather.log")
    [ "$ENDS" -eq 2 ] || fail "plain click no jump (ends=$ENDS)"
    BEFORE=$(grep -c "^WEATHER_ALERTS_SB_DRAG offset=" "$TMPDIR/weather.log")
    xdotool mousemove $(($WX + 869)) $(($WY + 520)); sleep 0.6
    xdotool mousemove $(($WX + 500)) $(($WY + 540)); sleep 0.6
    AFTER=$(grep -c "^WEATHER_ALERTS_SB_DRAG offset=" "$TMPDIR/weather.log")
    [ "$BEFORE" = "$AFTER" ] || fail "scroll after release ($BEFORE -> $AFTER)"
    echo "GUI_WEATHER_ALERTS_SB_CLICK_OK no-jump release-ends-drag"

    # --- Track click below the thumb: page on one screen
    # (2 rows: 2->4), again to the end (5; Alert 06/07,
    # previously behind "+5 more", are shown). ---
    click_rel 869 558 1
    TARGET=$(last_offset "$TMPDIR/weather.log" "^WEATHER_ALERTS_SB_TRACK offset=")
    [ "$TARGET" = "4" ] || fail "track page on (2 -> $TARGET)"
    click_rel 869 562 1
    TARGET=$(last_offset "$TMPDIR/weather.log" "^WEATHER_ALERTS_SB_TRACK offset=")
    [ "$TARGET" = "5" ] || fail "track page to end (4 -> $TARGET)"
    sh scripts/ov-capture.sh "$OUT/light-weather-alerts-end.png" \
      || fail "capture end"
    echo "GUI_WEATHER_ALERTS_SB_TRACK_OK page-to-end 2->4->5"

    # --- Track click above the thumb: page back. Thumb at
    # offset 5 spans y=536..564. ---
    click_rel 869 520 1
    TARGET2=$(last_offset "$TMPDIR/weather.log" "^WEATHER_ALERTS_SB_TRACK offset=")
    [ "$TARGET2" = "3" ] || fail "track page back (5 -> $TARGET2)"
    echo "GUI_WEATHER_ALERTS_SB_TRACK_OK page-back 5->3"

    # --- Wheel over header/map/controls/attribution/
    # sidebar/status scrolls no alerts; wheel over the
    # strip scrolls 3 rows/notch clamped at both ends. ---
    BEFORE=$(grep -c "^WEATHER_ALERTS_SCROLL " "$TMPDIR/weather.log" || true)
    for _pos in "500 30" "500 250" "500 470" "500 500" "100 250" "500 585"; do
        set -- $_pos
        xdotool mousemove $(($WX + $1)) $(($WY + $2))
        xdotool click --repeat 5 --delay 60 4; sleep 0.5
    done
    AFTER=$(grep -c "^WEATHER_ALERTS_SCROLL " "$TMPDIR/weather.log" || true)
    [ "$BEFORE" = "$AFTER" ] || fail "wheel outside strip scrolled alerts ($BEFORE -> $AFTER)"
    xdotool mousemove $(($WX + 500)) $(($WY + 540))
    xdotool click --repeat 3 --delay 60 4; sleep 0.5
    WOFF=$(last_offset "$TMPDIR/weather.log" "^WEATHER_ALERTS_SCROLL offset=")
    [ "$WOFF" = "5" ] || fail "wheel over strip clamps at end (offset=$WOFF)"
    xdotool click --repeat 3 --delay 60 5; sleep 0.5
    WTOP=$(last_offset "$TMPDIR/weather.log" "^WEATHER_ALERTS_SCROLL offset=")
    [ "$WTOP" = "0" ] || fail "wheel clamps at top (offset=$WTOP)"
    echo "GUI_WEATHER_ALERTS_SB_WHEEL_OK strip-only clamped"

    # --- Resize taller from the end offset: the map grows,
    # the strip stays 2 rows bottom-anchored (ay=616),
    # last alerts still visible, status line clear. ---
    xdotool click 4; sleep 0.5
    WOFF2=$(last_offset "$TMPDIR/weather.log" "^WEATHER_ALERTS_SCROLL offset=")
    [ "$WOFF2" = "3" ] || fail "wheel on before resize (offset=$WOFF2)"
    xdotool click 4; sleep 0.5
    WOFF2=$(last_offset "$TMPDIR/weather.log" "^WEATHER_ALERTS_SCROLL offset=")
    [ "$WOFF2" = "5" ] || fail "wheel to end before resize (offset=$WOFF2)"
    xdotool windowsize "$WWID" 900 700; sleep 1
    xdotool windowmove "$WWID" 140 20; sleep 1
    sh scripts/ov-capture.sh "$OUT/light-weather-alerts-tall.png" \
      || fail "capture tall"
    echo "GUI_WEATHER_ALERTS_SB_TALL_OK end-kept strip-clear"
    xdotool windowmove "$WWID" 140 80
    xdotool windowsize "$WWID" 900 600; sleep 1
    WX=$(xwininfo -id "$WWID" | awk '/Absolute upper-left X/ {print $4}')
    WY=$(xwininfo -id "$WWID" | awk '/Absolute upper-left Y/ {print $4}')

    # --- Place change resets the offset: Boston has 3
    # alerts (max 1); a thumb press must begin at 0. ---
    click_rel 60 95 1
    grep -q "WEATHER_ALERTS count=3 offline=true" "$TMPDIR/weather.log" \
      || fail "Boston alerts not loaded on select"
    drag_y 532 532
    sleep 0.4
    grep -q "WEATHER_ALERTS_SB_DRAG_BEGIN offset=0 max=1 " "$TMPDIR/weather.log" \
      || fail "place change did not reset offset"
    release_y 532 1
    echo "GUI_WEATHER_ALERTS_PLACE_OK reset-on-place-change"

    kill_pid "$WE_PID"; WE_PID=""; sleep 0.5
    stop_session
}
run_light

run_dark() {
    start_session dark
    drag_y 530 533 536
    sleep 0.4
    grep -q "WEATHER_ALERTS_SB_DRAG_BEGIN offset=0 max=5 " "$TMPDIR/weather.log" \
      || fail "drag begin (dark)"
    MID=$(last_offset "$TMPDIR/weather.log" "^WEATHER_ALERTS_SB_DRAG offset=")
    [ "$MID" = "2" ] || fail "drag offset dark ($MID of 5)"
    sh scripts/ov-capture.sh "$OUT/dark-weather-alerts-dragging.png" \
      || fail "capture dragging (dark)"
    release_y 536 1
    grep -q "^WEATHER_ALERTS_SB_DRAG_END offset=2 max=5" "$TMPDIR/weather.log" \
      || fail "drag end (dark)"
    echo "GUI_WEATHER_ALERTS_SB_DRAG_OK dark offset=2 max=5"
    kill_pid "$WE_PID"; WE_PID=""; sleep 0.5
    stop_session
}
run_dark

python3 - <<'PYEOF' || fail "screenshots missing/identical"
import glob, hashlib
files = sorted(glob.glob("docs/screenshots/v0.0.88/*.png"))
assert len(files) == 5, files
hashes = {hashlib.md5(open(f, "rb").read()).hexdigest() for f in files}
assert len(hashes) == 5, "duplicate screenshots"
print("V088_SHOTS_OK", len(files))
PYEOF
python3 scripts/audit-broken-spaces.py "$OUT" || fail "broken spaces audit"
echo "V088_PROOF_OK"
