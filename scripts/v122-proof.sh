#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# v122-proof.sh — v0.0.122 proof: Weather
# status line never runs past the window
# edge.
#
# Audit: draw_body painted the status line
# unbounded via draw_text at (px, h - 24);
# the offline cached-forecast line carries
# the selected place name, so a long name
# ran past the edge. v0.0.122 measures the
# line and ellipsises it via draw_text_box
# into the width left after the spacing_lg
# right margin (max_w=618 at the default
# 900-wide window, x=px=266, ending 16
# before the edge); a short status paints
# unchanged, ink at the same origin.
#
# Deterministic gate: GUI under Xvfb, seeded
# scratch HOME, MARKHOR_WEATHER_OFFLINE with a
# seeded cached forecast (no network): a
# long place name ellipsises, a short one
# (Lahore) is unchanged, light + dark
# captures docs/screenshots/v0.0.122/;
# geometry checked arithmetically from the
# WEATHER_STATUS log. PID-scoped cleanup.
set -e
cd "$(dirname "$0")/.."
export PATH="$HOME/.cargo/bin:$PWD/target/apt-tools/root/usr/bin:$PATH"
export LD_LIBRARY_PATH="$PWD/target/apt-tools/root/usr/lib/x86_64-linux-gnu${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}"
export CARGO_BUILD_JOBS=2 LIBRARY_PATH="$PWD/tools/lib"
export TMPDIR="$PWD/target/tmp-build"; mkdir -p "$TMPDIR"
cargo build 2>/dev/null
cargo build --examples 2>/dev/null
export PATH="$PWD/target/debug:$PATH"
OUT=docs/screenshots/v0.0.122
mkdir -p "$OUT"; rm -f "$OUT"/*.png "$OUT"/exclusions.json
. "$(dirname "$0")/proof-common.sh"
export HOME="$PWD/target/v122-home-$RUN_ID"
export TMPDIR="$PWD/target/v122-tmp-$RUN_ID"
rm -rf "$HOME" "$TMPDIR"
mkdir -p "$HOME/.config/markhor" "$HOME/.cache/markhor" "$HOME/Desktop" \
  "$HOME/Documents" "$HOME/Downloads" "$HOME/Pictures" "$HOME/Music" \
  "$HOME/.local/share/markhor" "$TMPDIR"
printf 'comp_mode = "on"\n' > "$HOME/.config/markhor/wm.toml"
export XDG_RUNTIME_DIR="$TMPDIR/run"; mkdir -p "$XDG_RUNTIME_DIR"; chmod 700 "$XDG_RUNTIME_DIR"
export SDL_AUDIODRIVER=dummy

fail() {
    echo "V122_FAIL: $1"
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
    if [ -z "${V122_KEEP:-}" ]; then
        rm -rf "$LOCKDIR" "$HOME" "$TMPDIR" 2>/dev/null || true
    else
        echo "V122_KEEP tmp=$TMPDIR home=$HOME"
        rm -rf "$LOCKDIR" 2>/dev/null || true
    fi
}
trap cleanup EXIT

Xvfb $DISP -screen 0 1280x800x24 >/dev/null 2>&1 &
_XV=$!; sleep 1; export DISPLAY=$DISP
eval "$(dbus-daemon --session --fork --print-address=1 --print-pid=1 | awk 'NR==1{print "DBUS_SESSION_BUS_ADDRESS="$1} NR==2{print "DBUS_PID="$1}')"
export DBUS_SESSION_BUS_ADDRESS

seed_place() { # $1 kind (long|short)
    python3 - "$1" <<'PYEOF' || fail "seed place ($1)"
import datetime, json, os, sys, time
home = os.environ["HOME"]
if sys.argv[1] == "long":
    name = ("Fixture Long Place Name For The Weather "
            "Status Line Overflow Proof In The "
            "Offline Cached Forecast State")
else:
    name = "Lahore"
cfg = ["fahrenheit = false", "[[locations]]",
       'name = "%s"' % name,
       "lat = 31.558", "lon = 74.351"]
open(os.path.join(home, ".config/markhor/weather.toml"), "w").write(
    "\n".join(cfg) + "\n")
cache = os.path.join(home, ".cache/markhor")
for f in os.listdir(cache):
    p = os.path.join(cache, f)
    if os.path.isfile(p):
        os.remove(p)
today = datetime.date.today()
hours = [(today + datetime.timedelta(days=d)).isoformat() + "T%02d:00" % h
         for d in range(2) for h in range(24)]
data = {"current": {"time": str(today) + "T09:00", "temperature_2m": 21.0,
                    "relative_humidity_2m": 40, "apparent_temperature": 20.0,
                    "weather_code": 1, "wind_speed_10m": 8.0,
                    "pressure_msl": 1015.0},
        "hourly": {"time": hours,
                   "temperature_2m": [18.0 + (i % 8) for i in range(48)],
                   "apparent_temperature": [17.0 + (i % 8) for i in range(48)],
                   "weather_code": [1] * 48,
                   "precipitation_probability": [10] * 48,
                   "precipitation": [0.0] * 48,
                   "wind_speed_10m": [8.0] * 48,
                   "relative_humidity_2m": [40] * 48,
                   "is_day": [1] * 48},
        "daily": {"time": [str(today + datetime.timedelta(days=d))
                           for d in range(10)],
                  "weather_code": [1, 2, 3, 61, 1, 2, 1, 3, 2, 1],
                  "temperature_2m_max": [20.0 + d for d in range(10)],
                  "temperature_2m_min": [10.0 + d for d in range(10)],
                  "sunrise": [str(today) + "T06:30"] * 10,
                  "sunset": [str(today) + "T18:45"] * 10,
                  "uv_index_max": [5.0] * 10}}
slug = "".join(c if c.isalnum() else "-" for c in name)
json.dump({"fetched_at": int(time.time()), "data": data},
          open(os.path.join(cache, "weather-%s.json" % slug), "w"))
status = "Offline \u2014 cached forecast for " + name
print("V122_SEED_OK kind=%s name_chars=%d status_chars=%d"
      % (sys.argv[1], len(name), len(status)))
PYEOF
}

check_status() { # $1 mode-tag, $2 kind (long|short)
    python3 - "$TMPDIR/weather.log" "$2" <<'PYEOF' || fail "status geometry ($1 $2)"
import re, sys
rows = []
for l in open(sys.argv[1]):
    if l.startswith("WEATHER_STATUS "):
        rows.append(dict((k, int(v)) for k, v in
                         re.findall(r"(\w+)=(-?\d+)", l)))
assert rows, "no WEATHER_STATUS line"
m = rows[-1]
assert m["x"] == 266 and m["w"] == 900, m
assert m["max_w"] == 618, m
# Box ends a spacing_lg (16) margin before edge.
assert m["x"] + m["max_w"] == m["w"] - 16, m
if sys.argv[2] == "long":
    # Long place name ellipsised into the box.
    assert m["chars"] == 133, m
    assert m["line_w"] > m["max_w"], m
else:
    # Short Lahore status fits, unchanged.
    assert m["chars"] == 36, m
    assert m["line_w"] <= m["max_w"], m
print("GUI_WEATHER_STATUS_OK kind=%s line_w=%d max_w=%d x=266 w=900 chars=%d"
      % (sys.argv[2], m["line_w"], m["max_w"], m["chars"]))
PYEOF
}

run_mode() { # $1 mode, $2 shot (or -), $3 kind (long|short)
    printf 'mode = "%s"\n' "$1" > "$HOME/.config/markhor/theme.toml"
    seed_place "$3"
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
      || fail "weather cache not loaded ($1 $3)"
    WWID=$(xdotool search --class markhor-weather | head -1)
    [ -n "$WWID" ] || WWID=$(xdotool search --name "Weather" | head -1)
    [ -n "$WWID" ] || fail "weather window not found ($1)"
    WX=$(xwininfo -id "$WWID" | awk '/Absolute upper-left X/ {print $4}')
    WY=$(xwininfo -id "$WWID" | awk '/Absolute upper-left Y/ {print $4}')
    echo "WEATHER_WINDOW x=$WX y=$WY kind=$3 w=900"
    i=0
    while [ $i -lt 30 ]; do
        grep -q "WEATHER_STATUS " "$TMPDIR/weather.log" && break
        sleep 1; i=$((i + 1))
    done
    sleep 1
    check_status "$1" "$3"
    if [ "$2" != "-" ]; then
        sh scripts/ov-capture.sh "$OUT/$2" || fail "capture ($1)"
    fi
    kill_pid "$WE_PID"; WE_PID=""; sleep 0.5
    stop_session
}

run_mode light "light-weather-status.png" long
run_mode light "-" short
run_mode dark "dark-weather-status.png" long
run_mode dark "-" short

python3 - <<'PYEOF' || fail "screenshots missing/identical"
import glob, hashlib
files = sorted(glob.glob("docs/screenshots/v0.0.122/*.png"))
assert len(files) == 2, files
hashes = {hashlib.md5(open(f, "rb").read()).hexdigest() for f in files}
assert len(hashes) == 2, "duplicate screenshots"
print("V122_SHOTS_OK", len(files))
PYEOF
python3 scripts/audit-broken-spaces.py "$OUT" || fail "broken spaces audit"
echo "V122_PROOF_OK"
