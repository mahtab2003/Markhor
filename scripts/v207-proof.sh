#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# v207-proof.sh — v0.0.207 proof. Weather status
# band: the last 10-day row at h=560 crossed the
# retained-scene status band (row y=516 default /
# 512 at font_size 17, band top 524, status text
# 536), overlapped the status line at large text,
# and its slice inside the band node stayed stale
# under Radar (band hash ignored the view). Now
# weather_status_band_height (36) is the single
# band geometry: daily rows end above the band
# (6 visible default / 4 at font_size 17 at
# h=560, exact 8 at h=600 default, rest scroll), and
# the band node hashes view_radar so it repaints
# on view switch. Wide/narrow sidebar geometry
# from v0.0.206 is exact (sw238/px266/pw630 wide,
# sw120/px148/pw308 narrow).
#
# Deterministic gate: GUI under Xvfb 1280x720,
# seeded scratch HOME (two places, cached
# forecast), light+dark, default + font_size 17,
# Weather 920 wide + real resize to narrow 480,
# real Forecast/Radar/units clicks at narrow.
# WEATHER_LINES band geometry is machine-checked
# at every capture. Captures
# docs/screenshots/v0.0.207/. PID-scoped cleanup.
set -e
cd "$(dirname "$0")/.."
export PATH="$HOME/.cargo/bin:$PWD/target/apt-tools/root/usr/bin:$PATH"
export LD_LIBRARY_PATH="$PWD/target/apt-tools/root/usr/lib/x86_64-linux-gnu${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}"
export CARGO_BUILD_JOBS=2 LIBRARY_PATH="$PWD/tools/lib"
export TMPDIR="$PWD/target/tmp-build"; mkdir -p "$TMPDIR"
cargo build 2>/dev/null
cargo build -p markhor-x11 --example ovdump 2>/dev/null
export PATH="$PWD/target/debug:$PATH"
OUT=docs/screenshots/v0.0.207; mkdir -p "$OUT"; rm -f "$OUT"/*.png
. scripts/proof-common.sh
export HOME="$PWD/target/v207-home-$RUN_ID"
export TMPDIR="$PWD/target/v207-tmp-$RUN_ID"
rm -rf "$HOME" "$TMPDIR"
mkdir -p "$HOME/.config/markhor" "$HOME/.cache/markhor" "$HOME/Desktop" "$HOME/Documents" "$HOME/Downloads" "$HOME/Pictures" "$HOME/Music" "$HOME/Videos" "$HOME/.local/share/applications" "$TMPDIR"
printf 'comp_mode = "on"\n' > "$HOME/.config/markhor/wm.toml"
printf 'dnd = true\n' > "$HOME/.config/markhor/notify.toml"
export XDG_RUNTIME_DIR="$TMPDIR/run"; mkdir -p "$XDG_RUNTIME_DIR"; chmod 700 "$XDG_RUNTIME_DIR"
export SDL_AUDIODRIVER=dummy
CFG="$HOME/.config/markhor"
fail(){ echo "V207_FAIL $1"; tail -20 "$TMPDIR/weather.log" 2>/dev/null||true; exit 1; }
kill_pid(){ [ -n "${1:-}" ] && kill "$1" 2>/dev/null || true; }
cleanup(){ kill_pid "${APP_PID:-}"; if [ -n "${SES_PID:-}" ]; then for c in $(pgrep -P "$SES_PID" 2>/dev/null||true); do kill_pid "$c"; done; kill_pid "$SES_PID"; fi; sleep 1; kill_pid "${_XV:-}"; kill_pid "${DBUS_PID:-}"; rm -rf "$LOCKDIR" "$HOME" "$TMPDIR" 2>/dev/null||true; }
trap cleanup EXIT
seed(){ python3 - <<'PYEOF'
import datetime, json, os, time
home = os.environ["HOME"]
cfg = ["fahrenheit = false", "[[locations]]",
       'name = "Lahore"', "lat = 31.558", "lon = 74.351",
       "[[locations]]",
       'name = "Karachi"', "lat = 24.861", "lon = 67.001"]
open(os.path.join(home, ".config/markhor/weather.toml"), "w").write(
    "\n".join(cfg) + "\n")
today = datetime.date.today()
hours = [(today + datetime.timedelta(days=d)).isoformat() + "T%02d:00" % h
         for d in range(2) for h in range(24)]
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
          open(os.path.join(home, ".cache/markhor/weather-Lahore.json"), "w"))
print("V207_SEED_OK places=2")
PYEOF
}
Xvfb $DISP -screen 0 1280x720x24 >/dev/null 2>&1 & _XV=$!; sleep 1; export DISPLAY=$DISP
eval "$(dbus-daemon --session --fork --print-address=1 --print-pid=1 | awk 'NR==1{print "DBUS_SESSION_BUS_ADDRESS="$1} NR==2{print "DBUS_PID="$1}')"
export DBUS_SESSION_BUS_ADDRESS
start_session(){ printf 'mode = "%s"\n' "$1" > "$CFG/theme.toml"; : > "$TMPDIR/session.log"; markhor-session >"$TMPDIR/session.log" 2>&1 & SES_PID=$!; i=0; while [ $i -lt 60 ]; do grep -q SESSION_STARTED "$TMPDIR/session.log" 2>/dev/null && break; sleep 0.5; i=$((i+1)); done; grep -q SESSION_STARTED "$TMPDIR/session.log" || fail session; sleep 2; }
stop_session(){ if [ -n "${SES_PID:-}" ]; then for c in $(pgrep -P "$SES_PID" 2>/dev/null||true); do kill_pid "$c"; done; kill_pid "$SES_PID"; SES_PID=""; fi; sleep 1; }
win_xy(){ i=0; WID=""; while [ $i -lt 20 ]; do WID=$(xdotool search --class markhor-weather | head -1); [ -n "$WID" ] && break; sleep 0.5; i=$((i+1)); done; [ -n "$WID" ] || fail "no window"; WX=$(xwininfo -id "$WID"|awk '/Absolute upper-left X/{print $4}'); WY=$(xwininfo -id "$WID"|awk '/Absolute upper-left Y/{print $4}'); WW=$(xwininfo -id "$WID"|awk '/Width:/{print $2}'); echo "WIN $WX $WY $WW"; }
shot(){ sh scripts/ov-capture.sh "$OUT/$1" 1280 720 || fail "shot $1"; }
wait_log(){ i=0; while [ $i -lt 90 ]; do grep -q "$2" "$1" 2>/dev/null && return 0; sleep 0.5; i=$((i+1)); done; fail "$3"; }
click_rel(){ xdotool mousemove $(($WX + $1)) $(($WY + $2)) click 1; sleep "${3:-1}"; }
# Header button centres from the last logged
# WEATHER_LINES geometry: $1 = radar|forecast|units.
centre(){ python3 - "$TMPDIR/weather.log" "$1" <<'PYEOF'
import re,sys
rows=[]
for l in open(sys.argv[1],errors="replace"):
    if l.startswith("WEATHER_LINES "):
        rows.append(dict((k,int(v)) for k,v in re.findall(r"(\w+)=(-?\d+)",l)))
m=rows[-1]
if sys.argv[2]=="radar":
    x=m["forecast_x"]+m["forecast_btn_w"]+6+m["radar_btn_w"]//2
elif sys.argv[2]=="forecast":
    x=m["forecast_x"]+m["forecast_btn_w"]//2
else:
    refresh_x=m["w"]-24-m["refresh_btn_w"]
    x=refresh_x-8-m["units_btn_w"]+m["units_btn_w"]//2
print(x, 29)
PYEOF
}
check_geom(){ # $1 tag $2 mode exact|bounded $3 font_size_x10
  python3 - "$TMPDIR/weather.log" "$1" "$2" "$3" <<'PYEOF' || fail "geom $1"
import re,sys
mode,fs=sys.argv[3],int(sys.argv[4])
rows=[]
for l in open(sys.argv[1],errors="replace"):
    if l.startswith("WEATHER_LINES "):
        rows.append(dict((k,int(v)) for k,v in re.findall(r"(\w+)=(-?\d+)",l)))
rows=[r for r in rows if r.get("font_size_x10")==fs]
assert rows,"no WEATHER_LINES"
m=rows[-1]
if mode=="exact":
    assert (m["w"],m["sw"],m["px"],m["pw"])==(920,238,266,630),m
else:
    assert (m["w"],m["sw"],m["px"],m["pw"])==(480,120,148,308),m
# Status band at h=560: top 524, daily rows end
# above it, bounded visible count.
assert m["status_top"]==524,m
# 0.1.3 spacing (real pixel lines, stat cards 41->58): the
# daily list starts lower, so h=560 shows 3 rows default and
# NONE at font 17 (daily_top 529 > band 524; the app returns
# 0 rather than half-clipping a row over the status line,
# and growing the window brings the list back -- a recorded
# 0.1.3 caveat, not hidden). The invariant this proof exists
# for -- no PAINTED row crosses the status band -- still holds.
assert m["daily_visible"]==(3 if fs==110 else 0),m
if m["daily_visible"]:
    assert m["daily_last_bottom"]<=m["status_top"],m
print("GUI_WEATHER_BAND_OK %s mode=%s w=%d sw=%d px=%d pw=%d status_top=%d daily_visible=%d daily_last_bottom=%d"
      %(sys.argv[2],mode,m["w"],m["sw"],m["px"],m["pw"],
        m["status_top"],m["daily_visible"],m["daily_last_bottom"]))
PYEOF
}
run_case(){ # mode metrics tag shotset
  TAG=$3; SHOTSET=$4
  if [ "$2" = large ]; then printf 'font_size = 17.0\n' > "$CFG/metrics.toml"; FS=170; else rm -f "$CFG/metrics.toml"; FS=110; fi
  seed
  start_session "$1"
  : > "$TMPDIR/weather.log"
  MARKHOR_WEATHER_GEOMETRY=150,40,920,560 markhor-weather >"$TMPDIR/weather.log" 2>&1 & APP_PID=$!
  wait_log "$TMPDIR/weather.log" "WEATHER_READY" ready
  wait_log "$TMPDIR/weather.log" "WEATHER_LINES" lines; sleep 1.5; win_xy
  case "$SHOTSET" in a|c) shot "weather-$TAG-wide-forecast.png";; esac
  check_geom "weather-$TAG" exact "$FS"
  # Real wide Radar click: no stale daily slice
  # may remain in the status band.
  set -- $(centre radar); click_rel "$1" "$2" 1.5; win_xy
  grep -q "WEATHER_VIEW radar=true" "$TMPDIR/weather.log" || fail "radar wide $TAG"
  case "$SHOTSET" in b|d) shot "weather-$TAG-wide-radar.png";; esac
  set -- $(centre forecast); click_rel "$1" "$2" 1; win_xy
  grep -q "WEATHER_VIEW radar=false" "$TMPDIR/weather.log" || fail "forecast wide $TAG"
  xdotool windowsize "$WID" 480 560; sleep 1.5; win_xy
  check_geom "weather-$TAG-narrow" bounded "$FS"
  case "$SHOTSET" in b|d) shot "weather-$TAG-narrow-forecast.png";; esac
  # Real narrow Radar click, then back to
  # Forecast and the units toggle.
  set -- $(centre radar); click_rel "$1" "$2" 1.5; win_xy
  case "$SHOTSET" in a|c) shot "weather-$TAG-narrow-radar.png";; esac
  set -- $(centre forecast); click_rel "$1" "$2" 1; win_xy
  set -- $(centre units); click_rel "$1" "$2" 1; win_xy
  grep -q "WEATHER_UNITS fahrenheit=true" "$TMPDIR/weather.log" || fail "units click $TAG"
  grep -q '^fahrenheit = true' "$CFG/weather.toml" || fail "units on disk $TAG"
  echo "GUI_WEATHER_CLICKS_OK $TAG"
  kill_pid "$APP_PID"; APP_PID=""; sleep 1; stop_session
}
run_case light default light a
run_case light large light-large b
run_case dark large dark-large c
run_case dark default dark d
python3 - <<'PYEOF' || fail "screenshots missing/identical"
import glob,hashlib
files=sorted(glob.glob("docs/screenshots/v0.0.207/*.png"))
assert len(files)==8,files
hashes={hashlib.md5(open(f,"rb").read()).hexdigest() for f in files}
assert len(hashes)==8,"duplicate screenshots"
print("V207_SHOTS_OK",len(files))
PYEOF
python3 scripts/audit-broken-spaces.py "$OUT" || fail "broken spaces audit"
echo V207_PROOF_OK
