#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# v189-proof.sh — v0.0.189 proof. The Weather
# No forecast available state used the fixed
# 600 px box centred at (px+w)/2, so it sat
# 12 px right of the pane centre at the default
# 900 width (box 283..883 against the 266..876
# pane) and at narrow 700 clipped over the
# sidebar and past the window edge (box
# 183..783 against the 266..676 pane); Retry
# shared the off-centre centre. Now the box is
# pane-bounded (weather_empty_max_width) and
# centred on the pane, Retry is measured and
# bounded, the header row shrinks inside the
# pane at degenerate widths, and neighbour
# widths clamp at 0.
#
# Deterministic gate: GUI under Xvfb 1280x720,
# seeded scratch HOME with no weather cache +
# MARKHOR_WEATHER_OFFLINE (the real offline empty
# state, no invented numbers), light+dark,
# default + font_size 17, Weather 900 wide +
# real resize to narrow 700, real clicks on
# Retry / units / Radar / the Add location
# field. WEATHER_EMPTY geometry is
# machine-checked at every capture. Captures
# docs/screenshots/v0.0.189/. PID-scoped
# cleanup.
set -e
cd "$(dirname "$0")/.."
export PATH="$HOME/.cargo/bin:$PWD/target/apt-tools/root/usr/bin:$PATH"
export LD_LIBRARY_PATH="$PWD/target/apt-tools/root/usr/lib/x86_64-linux-gnu${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}"
export CARGO_BUILD_JOBS=2 LIBRARY_PATH="$PWD/tools/lib"
export TMPDIR="$PWD/target/tmp-build"; mkdir -p "$TMPDIR"
cargo build 2>/dev/null
cargo build --examples 2>/dev/null
export PATH="$PWD/target/debug:$PATH"
OUT=docs/screenshots/v0.0.189
mkdir -p "$OUT"; rm -f "$OUT"/*.png "$OUT"/exclusions.json
. "$(dirname "$0")/proof-common.sh"
export HOME="$PWD/target/v189-home-$RUN_ID"
export TMPDIR="$PWD/target/v189-tmp-$RUN_ID"
rm -rf "$HOME" "$TMPDIR"
mkdir -p "$HOME/.config/markhor" "$HOME/.cache/markhor" "$HOME/Desktop" \
  "$HOME/Documents" "$HOME/Downloads" "$HOME/Pictures" "$HOME/Music" \
  "$HOME/.local/share/markhor" "$HOME/.local/share/applications" \
  "$TMPDIR"
printf 'comp_mode = "on"\n' > "$HOME/.config/markhor/wm.toml"
printf 'dnd = true\n' > "$HOME/.config/markhor/notify.toml"
export XDG_RUNTIME_DIR="$TMPDIR/run"; mkdir -p "$XDG_RUNTIME_DIR"; chmod 700 "$XDG_RUNTIME_DIR"
export SDL_AUDIODRIVER=dummy
CFG="$HOME/.config/markhor"

fail() {
    echo "V189_FAIL: $1"
    tail -30 "$TMPDIR/session.log" 2>/dev/null || true
    tail -30 "$TMPDIR/weather.log" 2>/dev/null || true
    exit 1
}
kill_pid() { [ -n "${1:-}" ] && kill "$1" 2>/dev/null || true; }
APP_PID=""
stop_app() { kill_pid "$APP_PID"; APP_PID=""; sleep 1; }
cleanup() {
    stop_app
    if [ -n "${SES_PID:-}" ]; then
        for c in $(pgrep -P "$SES_PID" 2>/dev/null || true); do kill_pid "$c"; done
        kill_pid "$SES_PID"
    fi
    sleep 1
    kill_pid "${_XV:-}"; kill_pid "${DBUS_PID:-}"
    if [ -z "${V189_KEEP:-}" ]; then
        rm -rf "$LOCKDIR" "$HOME" "$TMPDIR" 2>/dev/null || true
    else
        echo "V189_KEEP tmp=$TMPDIR home=$HOME"
        rm -rf "$LOCKDIR" 2>/dev/null || true
    fi
}
trap cleanup EXIT

Xvfb $DISP -screen 0 1280x720x24 >/dev/null 2>&1 &
_XV=$!; sleep 1; export DISPLAY=$DISP
eval "$(dbus-daemon --session --fork --print-address=1 --print-pid=1 | awk 'NR==1{print "DBUS_SESSION_BUS_ADDRESS="$1} NR==2{print "DBUS_PID="$1}')"
export DBUS_SESSION_BUS_ADDRESS

start_session() { # $1 mode
    printf 'mode = "%s"\n' "$1" > "$CFG/theme.toml"
    : > "$TMPDIR/session.log"
    markhor-session >"$TMPDIR/session.log" 2>&1 &
    SES_PID=$!
    i=0
    while [ $i -lt 60 ]; do
        grep -q "SESSION_STARTED" "$TMPDIR/session.log" 2>/dev/null && break
        sleep 0.5; i=$((i + 1))
    done
    grep -q "SESSION_STARTED" "$TMPDIR/session.log" || fail "session did not start ($1)"
    sleep 2
}
stop_session() {
    if [ -n "${SES_PID:-}" ]; then
        for c in $(pgrep -P "$SES_PID" 2>/dev/null || true); do kill_pid "$c"; done
        kill_pid "$SES_PID"; SES_PID=""
    fi
    sleep 1
}
win_xy() {
    WID=$(xdotool search --class markhor-weather | head -1)
    [ -n "$WID" ] || fail "weather window not found"
    WX=$(xwininfo -id "$WID" | awk '/Absolute upper-left X/ {print $4}')
    WY=$(xwininfo -id "$WID" | awk '/Absolute upper-left Y/ {print $4}')
    WW=$(xwininfo -id "$WID" | awk '/Width:/ {print $2}')
    WH=$(xwininfo -id "$WID" | awk '/Height:/ {print $2}')
}
shot() { sh scripts/ov-capture.sh "$OUT/$1" 1280 720 || fail "capture $1"; [ -s "$OUT/$1" ] || fail "capture $1 empty"; }
wait_log() {
    i=0
    while [ $i -lt 60 ]; do
        grep -q "$2" "$1" 2>/dev/null && return 0
        sleep 0.5; i=$((i + 1))
    done
    fail "$3"
}
click_rel() { xdotool mousemove $(($WX + $1)) $(($WY + $2)) click 1; sleep "${3:-1}"; }
start_weather() { # $1 geometry
    : > "$TMPDIR/weather.log"
    MARKHOR_WEATHER_OFFLINE=1 MARKHOR_WEATHER_GEOMETRY=$1 markhor-weather >"$TMPDIR/weather.log" 2>&1 &
    APP_PID=$!
    wait_log "$TMPDIR/weather.log" "WEATHER_READY" "weather did not start"
    wait_log "$TMPDIR/weather.log" "WEATHER_OFFLINE data=false" "offline empty state not reached"
    wait_log "$TMPDIR/weather.log" "WEATHER_EMPTY " "empty state did not paint"
    sleep 1
    win_xy
}
resize_weather() { # $1 width
    xdotool windowsize "$WID" "$1" 600
    sleep 1.5
    win_xy
}

# Machine-check the last WEATHER_EMPTY line:
# box capped at weather_empty_max_width (600),
# centred on the pane, inside it; Retry inside
# the pane; header row inside the pane.
# exact = default 900 (600 box, cx 571);
# bounded = narrow 700 (410 box, cx 471).
check_empty() { # $1 tag $2 mode
    python3 - "$TMPDIR/weather.log" "$1" "$2" <<'PYEOF' || fail "empty ($1)"
import re, sys
rows = []
for l in open(sys.argv[1], errors="replace"):
    if l.startswith("WEATHER_EMPTY "):
        rows.append(dict(re.findall(r"(\w+)=(-?\w+)", l)))
assert rows, "no WEATHER_EMPTY line"
m = rows[-1]
px, pw, cx, w = (int(m[k]) for k in ("px", "pw", "cx", "w"))
rx, rw, ry = int(m["retry_x"]), int(m["retry_w"]), int(m["retry_y"])
assert w == min(600, pw), m
assert cx == px + pw // 2, m
assert cx - w // 2 >= px and cx + w // 2 <= px + pw, m
assert rw >= 100 and rx >= px and rx + rw <= px + pw, m
assert rx + rw // 2 == cx, m
fx = int(m["forecast_x"])
total = sum(int(m[k]) for k in
            ("forecast_w", "radar_w", "units_w", "refresh_w")) + 20
assert fx >= px and fx + total == px + pw, m
mode = sys.argv[3]
if mode == "exact":
    assert (px, pw, cx, w, rx, rw) == (266, 610, 571, 600, 521, 100), m
    assert ry in (378, 392, 402, 416), m  # h 572/600: default/font_size 17
elif mode == "bounded":
    assert (px, pw, cx, w, rx, rw, ry) == (266, 410, 471, 410, 421, 100, 416), m
else:
    raise AssertionError(mode)
print("GUI_WEATHER_EMPTY_OK %s mode=%s px=%d pw=%d cx=%d w=%d retry=%d+%d forecast_x=%d"
      % (sys.argv[2], mode, px, pw, cx, w, rx, rw, fx))
PYEOF
}

# Weather, light, default text, 900 wide: exact
# 600 box centred on the pane.
rm -f "$CFG/metrics.toml"
start_session light
start_weather 190,60,900,600
shot weather-light.png
check_empty weather-light exact
stop_app

# Weather, light, font_size 17, 900 wide: exact
# box; real resize to narrow 700: pane-bounded.
printf 'font_size = 17.0\n' > "$CFG/metrics.toml"
start_weather 190,60,900,600
shot weather-light-large.png
check_empty weather-light-large exact
resize_weather 700
shot weather-light-large-narrow.png
check_empty weather-light-large-narrow bounded
# Real click on Retry (centre 471, y 416..442):
# the offline re-check runs and the bounded
# empty state returns; real click on the units
# button (x 475..543) toggles to °F.
OFF_BEFORE=$(grep -c "WEATHER_OFFLINE" "$TMPDIR/weather.log")
click_rel 471 429 1
wait_log "$TMPDIR/weather.log" "WEATHER_OFFLINE data=false" "retry did not re-check"
OFF_AFTER=$(grep -c "WEATHER_OFFLINE" "$TMPDIR/weather.log")
[ "$OFF_AFTER" -gt "$OFF_BEFORE" ] || fail "retry click did not re-run fetch"
click_rel 509 29 1
wait_log "$TMPDIR/weather.log" "WEATHER_UNITS fahrenheit=true" "units toggle did not fire"
shot weather-light-large-narrow-retry.png
check_empty weather-light-large-narrow-retry bounded
# Real click into the Add location field
# (y 514..542 at font_size 17), type a city:
# field usable inside the sidebar.
click_rel 119 528 1
xdotool type --delay 5 "Karachi"
sleep 1
shot weather-light-large-narrow-field.png
check_empty weather-light-large-narrow-field bounded
# Real click on Radar (x 386..469): the radar
# unavailable state + honest no-feed alerts
# line, bounded inside the narrow pane.
click_rel 427 29 2
wait_log "$TMPDIR/weather.log" "WEATHER_VIEW radar=true" "radar view did not open"
wait_log "$TMPDIR/weather.log" "WEATHER_ALERTS_LINE " "alerts line did not paint"
python3 - "$TMPDIR/weather.log" <<'PYEOF' || fail "radar bounds"
import re, sys
frame = alerts = None
for l in open(sys.argv[1], errors="replace"):
    if l.startswith("WEATHER_FRAME_LABEL "):
        frame = dict(re.findall(r"(\w+)=(-?\w+)", l))
    if l.startswith("WEATHER_ALERTS_LINE "):
        alerts = dict(re.findall(r"(\w+)=(-?\w+)", l))
assert frame and alerts, (frame, alerts)
# Narrow 700: label x=354, bound 230 (ends 584,
# 8 before the zoom-out button at 592).
assert (int(frame["x"]), int(frame["max_w"])) == (354, 230), frame
# Alerts line bound = pane width 410 at x=266.
assert (int(alerts["x"]), int(alerts["max_w"])) == (266, 410), alerts
print("GUI_WEATHER_RADAR_OK frame_max=%s alerts_max=%s"
      % (frame["max_w"], alerts["max_w"]))
PYEOF
shot weather-light-large-narrow-radar.png
echo "GUI_WEATHER_CLICKS_OK"
stop_app
rm -f "$CFG/metrics.toml" "$CFG/weather.toml"
stop_session

# Dark, font_size 17, 900 then narrow 700: bounded.
printf 'font_size = 17.0\n' > "$CFG/metrics.toml"
start_session dark
start_weather 190,60,900,600
resize_weather 700
shot weather-dark-large-narrow.png
check_empty weather-dark-large-narrow bounded
stop_app
rm -f "$CFG/metrics.toml" "$CFG/weather.toml"
stop_session

# Dark, default text, 900 wide: exact 600 box.
start_session dark
start_weather 190,60,900,600
shot weather-dark.png
check_empty weather-dark exact
stop_app
stop_session

python3 - <<'PYEOF' || fail "screenshots missing/identical"
import glob, hashlib
files = sorted(glob.glob("docs/screenshots/v0.0.189/*.png"))
assert len(files) == 8, files
hashes = {hashlib.md5(open(f, "rb").read()).hexdigest() for f in files}
assert len(hashes) == 8, "duplicate screenshots"
print("V189_SHOTS_OK", len(files))
PYEOF
python3 scripts/audit-broken-spaces.py "$OUT" || fail "broken spaces audit"
echo "V189_PROOF_OK"
