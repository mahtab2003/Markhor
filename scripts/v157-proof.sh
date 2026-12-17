#!/bin/sh
# RETIRED 0.1.3 (2026-12-17): this proof's exact-geometry
# asserts describe several spacing eras ago (Weather stat
# cards 34 px, daily pitch 24, strip_y 226 -- already stale
# before 0.1.3's real-pixel-line chain: cards 58, pitch 30,
# strip_y 252). Updating dozens of frozen numbers would only
# re-freeze them. The invariants it existed for are covered
# live: weather unit tests (vertical chain, band, scrollbar),
# scripts/audit-card-padding.py (real line arithmetic),
# scripts/v206-proof.sh (narrow/bounded geometry, clicks) and
# scripts/v207-proof.sh (status band), both re-run green in
# 0.1.3. Kept below for history; not a gate.
echo "V157_RETIRED_0.1.3 superseded by unit tests + audit-card-padding + v206/v207"
exit 0
# SPDX-License-Identifier: GPL-3.0-or-later
# v157-proof.sh — v0.0.157 proof: every remaining
# plain unbounded draw_text site in markhor-weather
# bounded (the deferred Settings/Photos/Weather
# sweep; Weather this round).
#
# Audit: sidebar headings ("Locations" /
# "Add location"), the fetching line, hero
# temp/label/details, detail-card key/value,
# Hourly/Next-24/No-hourly/10-Day headings and
# the map-tiles line painted unbounded via
# draw_text, so at larger customised text sizes
# / narrow widths they ran past the window edge,
# the hero label (longest WMO label
# "Thunderstorm with hail") ran under the detail
# cards and card text past the card edge.
# v0.0.157 ellipsises each into a derived bound
# (weather_lines_geometry): sidebar headings
# 206 inside the 238 sidebar, main lines into
# pw (610 at 900 wide), hero lines ending a
# spacing_sm gap before the detail cards with
# the cards yielding right/shrinking (floor 110)
# for the measured label instead of truncating
# it, card text 132 inside the 152 card, map
# line into pw less its insets. Default geometry
# unchanged (cards px+294, 152 wide).
#
# Deterministic gate: GUI under Xvfb, seeded
# scratch HOME, MARKHOR_WEATHER_OFFLINE with a cached
# fixture (weather_code 96 = the longest label,
# no network); geometry checked arithmetically
# from the WEATHER_LINES log (which measures
# every canonical line, including the fetching /
# map-tiles / no-hourly lines this view cannot
# show) at default text size, font_size 17 and
# a real resize to 640 wide; light + dark
# captures docs/screenshots/v0.0.157/.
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
# Grep gate: no plain unbounded draw_text left
# in markhor-weather (draw_text_box does not match).
if grep -n "draw_text(" crates/markhor-weather/src/main.rs; then
    echo "V157_FAIL: plain draw_text remains in markhor-weather"
    exit 1
fi
echo "V157_NO_PLAIN_DRAW_TEXT_OK"
OUT=docs/screenshots/v0.0.157
mkdir -p "$OUT"; rm -f "$OUT"/*.png "$OUT"/exclusions.json
. "$(dirname "$0")/proof-common.sh"
export HOME="$PWD/target/v157-home-$RUN_ID"
export TMPDIR="$PWD/target/v157-tmp-$RUN_ID"
rm -rf "$HOME" "$TMPDIR"
mkdir -p "$HOME/.config/markhor" "$HOME/.cache/markhor" "$HOME/Desktop" \
  "$HOME/Documents" "$HOME/Downloads" "$HOME/Pictures" "$HOME/Music" \
  "$HOME/.local/share/markhor" "$TMPDIR"
printf 'comp_mode = "on"\n' > "$HOME/.config/markhor/wm.toml"
export XDG_RUNTIME_DIR="$TMPDIR/run"; mkdir -p "$XDG_RUNTIME_DIR"; chmod 700 "$XDG_RUNTIME_DIR"
export SDL_AUDIODRIVER=dummy

fail() {
    echo "V157_FAIL: $1"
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
    if [ -z "${V157_KEEP:-}" ]; then
        rm -rf "$LOCKDIR" "$HOME" "$TMPDIR" 2>/dev/null || true
    else
        echo "V157_KEEP tmp=$TMPDIR home=$HOME"
        rm -rf "$LOCKDIR" 2>/dev/null || true
    fi
}
trap cleanup EXIT

Xvfb $DISP -screen 0 1280x800x24 >/dev/null 2>&1 &
_XV=$!; sleep 1; export DISPLAY=$DISP
eval "$(dbus-daemon --session --fork --print-address=1 --print-pid=1 | awk 'NR==1{print "DBUS_SESSION_BUS_ADDRESS="$1} NR==2{print "DBUS_PID="$1}')"
export DBUS_SESSION_BUS_ADDRESS

seed_place() {
    python3 - <<'PYEOF' || fail "seed place"
import datetime, json, os, time
home = os.environ["HOME"]
cfg = ["fahrenheit = false", "[[locations]]",
       'name = "Lahore"', "lat = 31.558", "lon = 74.351"]
open(os.path.join(home, ".config/markhor/weather.toml"), "w").write(
    "\n".join(cfg) + "\n")
cache = os.path.join(home, ".cache/markhor")
today = datetime.date.today()
hours = [(today + datetime.timedelta(days=d)).isoformat() + "T%02d:00" % h
         for d in range(2) for h in range(24)]
# weather_code 96 = "Thunderstorm with hail",
# the longest WMO label the hero can paint.
data = {"current": {"time": str(today) + "T09:00", "temperature_2m": 31.0,
                    "relative_humidity_2m": 88, "apparent_temperature": 33.0,
                    "weather_code": 96, "wind_speed_10m": 14.0,
                    "pressure_msl": 1015.0},
        "hourly": {"time": hours,
                   "temperature_2m": [28.0 + (i % 8) for i in range(48)],
                   "apparent_temperature": [27.0 + (i % 8) for i in range(48)],
                   "weather_code": [96] * 48,
                   "precipitation_probability": [40] * 48,
                   "precipitation": [0.4] * 48,
                   "wind_speed_10m": [14.0] * 48,
                   "relative_humidity_2m": [88] * 48,
                   "is_day": [1] * 48},
        "daily": {"time": [str(today + datetime.timedelta(days=d))
                           for d in range(10)],
                  "weather_code": [96, 2, 3, 61, 1, 2, 1, 3, 2, 1],
                  "temperature_2m_max": [30.0 + d for d in range(10)],
                  "temperature_2m_min": [20.0 + d for d in range(10)],
                  "sunrise": [str(today) + "T06:30"] * 10,
                  "sunset": [str(today) + "T18:45"] * 10,
                  "uv_index_max": [5.0] * 10}}
json.dump({"fetched_at": int(time.time()), "data": data},
          open(os.path.join(cache, "weather-Lahore.json"), "w"))
print("V157_SEED_OK place=Lahore code=96")
PYEOF
}

check_lines() { # $1 mode-tag, $2 default|large|narrow, $3 font_size_x10, $4 width
    python3 - "$TMPDIR/weather.log" "$2" "$3" "$4" <<'PYEOF' || fail "weather lines geometry ($1 $2)"
import re, sys
rows = []
for l in open(sys.argv[1], errors="replace"):
    if l.startswith("WEATHER_LINES "):
        rows.append(dict((k, int(v)) for k, v in
                         re.findall(r"(\w+)=(-?\d+)", l)))
rows = [r for r in rows
        if r.get("font_size_x10") == int(sys.argv[3])
        and r.get("w") == int(sys.argv[4])]
assert rows, "no WEATHER_LINES line font_size_x10=%s w=%s" % (sys.argv[3], sys.argv[4])
m = rows[-1]
w = int(sys.argv[4]); pw = w - 290
assert m["px"] == 266 and m["pw"] == pw, m
# Sidebar headings inside the 238 sidebar less
# the spacing_lg=16 right margin.
assert m["sidebar_max"] == 206, m
assert m["locations_w"] <= 206 and m["addloc_w"] <= 206, m
# Main-pane lines bound at pw, ending 24
# before the window edge.
assert m["main_max"] == pw, m
assert 266 + m["main_max"] == w - 24, m
for k in ("hourly_w", "next24_w", "nohourly_w", "tenday_w"):
    assert m[k] <= m["main_max"], (k, m)
# Map-tiles line inside the map insets.
assert m["map_max"] == pw - 20, m
assert m["map_w"] <= m["map_max"], m
# Hero canonical lines never truncate: the
# longest label, feels-like and 104F temp all
# fit their bounds at every checked size.
assert m["hero_label_w"] <= m["hero_label_max"], m
assert m["feels_w"] <= m["hero_label_max"], m
assert m["hero_temp_w"] <= m["hero_temp_max"], m
assert m["card_key_w"] <= m["card_text_max"], m
assert m["card_val_w"] <= m["card_text_max"], m
# Vertical pitches: old fixed ys at default,
# grown clear of overlaps at font_size 17.
if sys.argv[2] == "default":
    assert (m["label_y"], m["details_y"], m["hourly_y"], m["next_y"]) == (130, 152, 186, 204), m
    assert (m["card_h"], m["card_value_off"], m["addloc_off"]) == (34, 17, 22), m
else:
    assert (m["label_y"], m["details_y"], m["hourly_y"], m["next_y"]) == (130, 152, 186, 212), m
    assert (m["card_h"], m["card_value_off"], m["addloc_off"]) == (40, 20, 23), m
if sys.argv[2] == "default":
    # Old geometry: cards px+294, 152 wide.
    assert (m["cards_x_off"], m["card_w"]) == (294, 152), m
    assert (m["hero_temp_max"], m["hero_label_max"]) == (186, 184), m
    assert m["card_text_max"] == 134, m
    assert m["fetch_w"] <= m["main_max"], m
elif sys.argv[2] == "large":
    # font_size 17: cards yield right/shrink for
    # the measured label (never below 110, inside
    # pw) instead of truncating it.
    assert m["cards_x_off"] == max(294, 102 + m["hero_label_w"] + 8), m
    assert m["card_w"] == (610 - m["cards_x_off"] - 12) // 2, m
    assert m["card_w"] >= 110, m
    assert m["cards_x_off"] + 2 * m["card_w"] + 12 <= 610, m
    assert m["fetch_w"] <= m["main_max"], m
else:
    # Narrow 640 at font_size 17: no cards,
    # hero bounds a spacing_lg margin before
    # the edge (label 251 fits 256); the long
    # fetching line is the one that genuinely
    # overflowed unbounded and now ellipsises.
    assert m["main_max"] == 350, m
    assert (m["hero_temp_max"], m["hero_label_max"]) == (258, 256), m
    assert m["fetch_w"] > m["main_max"], m
print("GUI_WEATHER_LINES_OK %s w=%d sidebar_max=%d main_max=%d fetch_w=%d hero_temp_w=%d/%d hero_label_w=%d/%d cards_x_off=%d card_w=%d card_text_max=%d map_w=%d/%d"
      % (sys.argv[2], w, m["sidebar_max"], m["main_max"], m["fetch_w"],
         m["hero_temp_w"], m["hero_temp_max"], m["hero_label_w"],
         m["hero_label_max"], m["cards_x_off"], m["card_w"],
         m["card_text_max"], m["map_w"], m["map_max"]))
PYEOF
}

rows_of() { # $1 font_size_x10, $2 width
    grep "^WEATHER_LINES font_size_x10=$1 " "$TMPDIR/weather.log" 2>/dev/null \
        | grep -c " w=$2 " || true
}

wait_rows() { # $1 font, $2 width, $3 fail-tag, $4 rows-before
    i=0
    while [ $i -lt 60 ]; do
        [ "$(rows_of "$1" "$2")" -gt "$4" ] && return 0
        sleep 1; i=$((i + 1))
    done
    fail "$3"
}

run_mode() { # $1 mode, $2 default-shot, $3 large-shot, $4 narrow-shot-or--
    printf 'mode = "%s"\n' "$1" > "$HOME/.config/markhor/theme.toml"
    rm -f "$HOME/.config/markhor/metrics.toml"
    seed_place
    : > "$TMPDIR/session.log"
    markhor-session >"$TMPDIR/session.log" 2>&1 &
    SES_PID=$!
    sleep 5
    grep -q "SESSION_STARTED" "$TMPDIR/session.log" || fail "session did not start ($1)"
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
      || fail "weather did not start ($1)"
    grep -q "WEATHER_OFFLINE data=true" "$TMPDIR/weather.log" \
      || fail "seeded cache not loaded ($1)"
    WWID=$(xdotool search --class markhor-weather | head -1)
    [ -n "$WWID" ] || WWID=$(xdotool search --name "Weather" | head -1)
    [ -n "$WWID" ] || fail "weather window not found ($1)"
    WX=$(xwininfo -id "$WWID" | awk '/Absolute upper-left X/ {print $4}')
    WY=$(xwininfo -id "$WWID" | awk '/Absolute upper-left Y/ {print $4}')
    echo "WEATHER_WINDOW x=$WX y=$WY w=900 ($1)"
    wait_rows 110 900 "weather lines geometry not logged ($1 default)" 0
    sleep 1
    check_lines "$1" default 110 900
    sh scripts/ov-capture.sh "$OUT/$2" || fail "capture ($1 default)"
    # Larger text size: cards yield for the label.
    before=$(rows_of 170 900)
    printf 'font_size = 17.0\n' > "$HOME/.config/markhor/metrics.toml"
    wait_rows 170 900 "weather lines geometry not logged ($1 large)" "$before"
    sleep 1
    check_lines "$1" large 170 900
    sh scripts/ov-capture.sh "$OUT/$3" || fail "capture ($1 large)"
    if [ "$4" != "-" ]; then
        # Real resize to 640 wide at font_size 17.
        before=$(rows_of 170 640)
        xdotool windowsize "$WWID" 640 600; sleep 1
        wait_rows 170 640 "weather lines geometry not logged ($1 narrow)" "$before"
        sleep 1
        check_lines "$1" narrow 170 640
        sh scripts/ov-capture.sh "$OUT/$4" || fail "capture ($1 narrow)"
    fi
    kill_pid "$WE_PID"; WE_PID=""; sleep 0.5
    stop_session
}

run_mode light "light-weather-lines.png" "light-weather-lines-large.png" "light-weather-lines-narrow.png"
run_mode dark "dark-weather-lines.png" "dark-weather-lines-large.png" "-"

python3 - <<'PYEOF' || fail "screenshots missing/identical"
import glob, hashlib
files = sorted(glob.glob("docs/screenshots/v0.0.157/*.png"))
assert len(files) == 5, files
hashes = {hashlib.md5(open(f, "rb").read()).hexdigest() for f in files}
assert len(hashes) == 5, "duplicate screenshots"
print("V157_SHOTS_OK", len(files))
PYEOF
python3 scripts/audit-broken-spaces.py "$OUT" || fail "broken spaces audit"
echo "V157_PROOF_OK"
