#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# v0.0.17 F2-C APPS proof: Store, Calculator, Clock, Weather,
# Maps, Settings — driven through the real GUI (xdotool on Xvfb,
# no WM so windows sit at their default geometry), state asserted
# on disk. Hermetic: network blackholed via proxy, Weather runs
# on a seeded cache fixture (MARKHOR_WEATHER_OFFLINE), Store uses
# read paths only — NO real PackageKit install/remove.
set -e
cd "$(dirname "$0")/.."
. "$(dirname "$0")/proof-common.sh"
export PATH="$PWD/target/debug:$HOME/.cargo/bin:$PATH"
export CARGO_BUILD_JOBS=2 LIBRARY_PATH="$PWD/tools/lib"
for p in markhor-store markhor-calculator markhor-clock markhor-weather markhor-maps markhor-settings; do
  cargo build -p $p >/dev/null 2>&1 || { echo "APPS_C_FAIL: build $p"; exit 1; }
done
fail() { echo "APPS_C_FAIL: $1"; exit 1; }
export HOME=/tmp/markhor-v017c-home-$RUN_ID
rm -rf "$HOME"
mkdir -p "$HOME/.config/markhor" "$HOME/.cache/markhor" "$HOME/.local/share/markhor"
export https_proxy=http://127.0.0.1:9 http_proxy=http://127.0.0.1:9
export MARKHOR_WEATHER_OFFLINE=1
SHOTS=docs/screenshots/v0.0.17
mkdir -p "$SHOTS"
printf 'mode = "light"\n' > "$HOME/.config/markhor/theme.toml"

# Weather fixture: two locations + cached forecast for Lahore.
cat > "$HOME/.config/markhor/weather.toml" <<'EOF'
fahrenheit = false
[[locations]]
name = "Lahore, Pakistan"
lat = 31.558
lon = 74.351
[[locations]]
name = "Dubai, UAE"
lat = 25.204
lon = 55.271
EOF
python3 - "$HOME" <<'PY'
import json, sys, time
home = sys.argv[1]
hourly_t = [f"2026-12-10T{h:02d}:00" for h in range(24)] * 2
data = {
  "current": {"temperature_2m": 21.0, "apparent_temperature": 20.0,
              "relative_humidity_2m": 55, "weather_code": 1,
              "wind_speed_10m": 9.0, "pressure_msl": 1015.0},
  "hourly": {"time": hourly_t, "temperature_2m": [18.0 + (i % 8) for i in range(48)],
             "weather_code": [1] * 48},
  "daily": {"time": [f"2026-12-{10+i:02d}" for i in range(10)],
            "weather_code": [1, 0, 2, 3, 61, 1, 0, 2, 1, 0],
            "temperature_2m_max": [24.0] * 10, "temperature_2m_min": [12.0] * 10,
            "sunrise": ["2026-12-10T06:52"] * 10, "sunset": ["2026-12-10T17:05"] * 10,
            "uv_index_max": [5.0] * 10},
}
json.dump({"fetched_at": int(time.time()), "data": data},
          open(home + "/.cache/markhor/weather-Lahore--Pakistan.json", "w"))
PY

Xvfb $DISP -screen 0 1400x900x24 >/dev/null 2>&1 &
XV=$!
cleanup() {
  for p in markhor-store markhor-calculator markhor-clock markhor-weather markhor-maps markhor-settings; do pkill -x "$(printf %.15s "$p")" 2>/dev/null || true; done
  kill $XV 2>/dev/null || true
  rm -rf "$LOCKDIR" 2>/dev/null || true
}
trap cleanup EXIT
sleep 1
export DISPLAY=$DISP
click() { xdotool mousemove "$1" "$2" click 1; sleep "${3:-0.7}"; }
shot() { import -window root "$SHOTS/$1.png" 2>/dev/null || fail "screenshot $1"; }
wait_log() { # file pattern secs
  i=0; while [ $i -lt "$3" ]; do grep -q "$2" "$1" 2>/dev/null && return 0; sleep 1; i=$((i+1)); done
  fail "timeout waiting $2 in $1: $(tail -3 "$1" 2>/dev/null)"
}
stop_app() { pkill -x "$(printf %.15s "$1")" 2>/dev/null || true; sleep 0.5; }

# --- Calculator: scientific sin(90)=1, history + memory persisted ---
markhor-calculator >/tmp/v017c-calc-$RUN_ID.log 2>&1 &
wait_log /tmp/v017c-calc-$RUN_ID.log CALCULATOR_READY 10
click 490 247            # Scientific toggle
xdotool type --delay 30 "sin(90)"; xdotool key Return; sleep 0.7
click 319 247            # M+ (v0.0.23: memory row shrunk for Convert button)
shot calculator-light
stop_app markhor-calculator
grep -q 'sin(90) = 1' "$HOME/.config/markhor/calculator.toml" || fail "calculator history not persisted"
grep -q 'memory = 1' "$HOME/.config/markhor/calculator.toml" || fail "calculator memory not persisted"
grep -q 'scientific = true' "$HOME/.config/markhor/calculator.toml" || fail "calculator scientific not persisted"
echo "APPS_C_CALCULATOR_OK"

# --- Clock: world city search, alarm repeat days, timer preset ---
markhor-clock >/tmp/v017c-clock-$RUN_ID.log 2>&1 &
wait_log /tmp/v017c-clock-$RUN_ID.log CLOCK_READY 10
click 300 610            # city field
xdotool type --delay 30 "Karachi"; sleep 0.7
click 324 553            # Asia/Karachi suggestion
click 360 119            # Alarms tab
click 230 560            # time field (prefilled 07:30)
xdotool key BackSpace BackSpace BackSpace BackSpace BackSpace
xdotool type --delay 30 "06:45"
click 400 560            # label field
xdotool type --delay 30 "Gym"
click 207 595            # Mon chip
click 311 595            # Wed chip
click 575 560            # Add
click 615 119            # Timer tab
click 481 371            # 15 min preset
shot clock-light
stop_app markhor-clock
grep -q 'Asia/Karachi' "$HOME/.config/markhor/clock.toml" || fail "clock city not persisted"
grep -q 'Gym' "$HOME/.config/markhor/clock.toml" || fail "clock alarm not persisted"
python3 - "$HOME" <<'PYEOF' || fail "clock repeat days not persisted"
import re, sys
text = open(sys.argv[1] + "/.config/markhor/clock.toml").read()
assert re.search(r"repeat = \[\s*0,\s*2,?\s*\]", text), text
PYEOF
grep -q 'timer_secs = 900' "$HOME/.config/markhor/clock.toml" || fail "clock timer not persisted"
echo "APPS_C_CLOCK_OK"

# --- Weather: offline fixture, units + reorder persisted ---
markhor-weather >/tmp/v017c-weather-$RUN_ID.log 2>&1 &
wait_log /tmp/v017c-weather-$RUN_ID.log WEATHER_READY 10
grep -q 'WEATHER_OFFLINE data=true' /tmp/v017c-weather-$RUN_ID.log || fail "weather fixture not loaded offline"
click 314 139            # move Lahore down (Dubai first)
click 878 109            # °C/°F toggle
shot weather-light
stop_app markhor-weather
grep -q 'fahrenheit = true' "$HOME/.config/markhor/weather.toml" || fail "weather units not persisted"
python3 - "$HOME" <<'PY' || fail "weather reorder not persisted"
import sys
text = open(sys.argv[1] + "/.config/markhor/weather.toml").read()
assert text.index("Dubai") < text.index("Lahore"), text
PY
echo "APPS_C_WEATHER_OK"

# --- Maps: favourite persisted ---
markhor-maps >/tmp/v017c-maps-$RUN_ID.log 2>&1 &
wait_log /tmp/v017c-maps-$RUN_ID.log MAPS_READY 10
sleep 1
click 192 153            # ★ Favourite (centre)
shot maps-light
stop_app markhor-maps
grep -q 'favourites' "$HOME/.local/share/markhor/maps.json" || fail "maps favourite not persisted"
grep -q 'MAPS_FAV_ADD' /tmp/v017c-maps-$RUN_ID.log || fail "maps favourite marker missing"
echo "APPS_C_MAPS_OK"

# --- Store: category, search count, detail, installed (read-only) ---
markhor-store >/tmp/v017c-store-$RUN_ID.log 2>&1 &
wait_log /tmp/v017c-store-$RUN_ID.log STORE_READY 60
click 450 98             # search field
xdotool type --delay 40 "firefox"; sleep 1
grep -Eq 'STORE_SEARCH query=firefox count=[1-9]' /tmp/v017c-store-$RUN_ID.log || fail "store search count"
click 510 150            # first result row -> detail page
grep -q 'STORE_DETAIL pkg=' /tmp/v017c-store-$RUN_ID.log || fail "store detail navigation"
shot store-light
click 375 97             # Back
click 200 245            # second category (browse)
click 200 126            # Installed tab
grep -q 'STORE_TAB installed' /tmp/v017c-store-$RUN_ID.log || fail "store installed tab"
sleep 0.7
stop_app markhor-store
markhor-store --installed 2>/dev/null | grep -q 'STORE_INSTALLED_OK' || fail "store installed list read"
echo "APPS_C_STORE_OK"

# --- Settings: search finds page, Focus toggle writes token ---
markhor-settings >/tmp/v017c-settings-$RUN_ID.log 2>&1 &
wait_log /tmp/v017c-settings-$RUN_ID.log SETTINGS_READY 10
click 220 146            # search field
xdotool type --delay 40 "storage"; sleep 0.8; xdotool key Return; sleep 1.2
grep -q 'SETTINGS_SEARCH query=storage page=storage' /tmp/v017c-settings-$RUN_ID.log || fail "settings search"
shot settings-storage-light
click 220 146
xdotool key BackSpace BackSpace BackSpace BackSpace BackSpace BackSpace BackSpace
xdotool type --delay 40 "focus"; sleep 0.5; xdotool key Return; sleep 1.5
grep -q 'page=focus' /tmp/v017c-settings-$RUN_ID.log || fail "settings search focus"
click 698 166            # Do Not Disturb switch
shot settings-focus-light
stop_app markhor-settings
grep -q 'dnd = true' "$HOME/.config/markhor/notify.toml" || fail "settings toggle token not written"
echo "APPS_C_SETTINGS_OK"

# --- Dark screenshots (each app; settings several pages) ---
printf 'mode = "dark"\n' > "$HOME/.config/markhor/theme.toml"
for app in calculator clock weather maps store; do
  markhor-$app >/tmp/v017c-dark-$app-$RUN_ID.log 2>&1 &
  if [ "$app" = store ]; then sleep 9; else sleep 3; fi
  shot $app-dark
  stop_app markhor-$app
done
for page in appearance wallpaper software-update; do
  markhor-settings --page $page >/tmp/v017c-dark-set-$RUN_ID.log 2>&1 &
  sleep 2
  shot settings-$page-dark
  stop_app markhor-settings
done
markhor-settings --page appearance >/tmp/v017c-light-set-$RUN_ID.log 2>&1 &
sleep 1
printf 'mode = "light"\n' > "$HOME/.config/markhor/theme.toml"
sleep 2
shot settings-appearance-light
stop_app markhor-settings

echo "APPS_C_V017_PROOF_OK"
