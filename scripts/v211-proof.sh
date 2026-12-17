#!/bin/sh
# v211-proof.sh — owner defects 2026-12-16: Weather card
# padding, maximised vs Dock auto-hide toggle re-layout,
# auto-hide band-clear visibility, black Dock corners,
# magnification comp-off. Dark comp-off (owner RDP config)
# + light Weather. PID-scoped cleanup.
set -e
cd "$(dirname "$0")/.."
export PATH="$HOME/.cargo/bin:$PWD/target/apt-tools/root/usr/bin:$PATH"
export LD_LIBRARY_PATH="$PWD/target/apt-tools/root/usr/lib/x86_64-linux-gnu${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}"
export CARGO_BUILD_JOBS=2 LIBRARY_PATH="$PWD/tools/lib"
export TMPDIR="$PWD/target/tmp-build"; mkdir -p "$TMPDIR"
cargo build 2>/dev/null
cargo build --examples 2>/dev/null
export PATH="$PWD/target/debug:$PATH"
OUT=docs/screenshots/v0.0.211; mkdir -p "$OUT"; rm -f "$OUT"/*.png
. scripts/proof-common.sh
export HOME="$PWD/target/v211-home-$RUN_ID"
export TMPDIR="$PWD/target/v211-tmp-$RUN_ID"
rm -rf "$HOME" "$TMPDIR"
mkdir -p "$HOME/.config/markhor" "$HOME/.cache/markhor" "$HOME/.local/share/applications" "$TMPDIR/run" "$HOME/Desktop" "$HOME/Documents" "$HOME/Downloads" "$HOME/Pictures" "$HOME/Music"
cp assets/applications/*.desktop "$HOME/.local/share/applications/" 2>/dev/null || true
printf 'dnd = true\n' > "$HOME/.config/markhor/notify.toml"
printf 'comp_mode = "off"\n' > "$HOME/.config/markhor/wm.toml"
export XDG_RUNTIME_DIR="$TMPDIR/run"; chmod 700 "$XDG_RUNTIME_DIR"
export SDL_AUDIODRIVER=dummy
CFG="$HOME/.config/markhor"
python3 - "$HOME" <<'PYEOF'
import datetime, json, os, sys, time
home=sys.argv[1]; today=datetime.date.today()
hours=[(today+datetime.timedelta(days=d)).isoformat()+"T%02d:00"%h for d in range(2) for h in range(24)]
data={"current":{"time":str(today)+"T09:00","temperature_2m":21.0,"relative_humidity_2m":40,"apparent_temperature":20.0,"weather_code":1,"wind_speed_10m":8.0,"pressure_msl":1015.0},
"hourly":{"time":hours,"temperature_2m":[18.0+(i%8) for i in range(48)],"apparent_temperature":[17.0+(i%8) for i in range(48)],"weather_code":[1]*48,"precipitation_probability":[10]*48,"precipitation":[0.0]*48,"wind_speed_10m":[8.0]*48,"relative_humidity_2m":[40]*48,"is_day":[1]*48},
"daily":{"time":[str(today+datetime.timedelta(days=d)) for d in range(10)],"weather_code":[1,2,3,61,1,2,1,3,2,1],"temperature_2m_max":[20.0+d for d in range(10)],"temperature_2m_min":[10.0+d for d in range(10)],"sunrise":[str(today)+"T06:30"]*10,"sunset":[str(today)+"T18:45"]*10,"uv_index_max":[5.0]*10}}
json.dump({"fetched_at":int(time.time()),"data":data},open(os.path.join(home,".cache/markhor/weather-Lahore.json"),"w"))
PYEOF
fail(){ echo "V211_FAIL: $1"; tail -30 "$TMPDIR/session.log" 2>/dev/null||true; tail -20 "$TMPDIR/weather.log" 2>/dev/null||true; exit 1; }
PIDS=""
cleanup(){ for p in $PIDS; do kill "$p" 2>/dev/null||true; done; sleep 1; for p in $PIDS; do kill -9 "$p" 2>/dev/null||true; done; rm -rf "$LOCKDIR" "$HOME" "$TMPDIR" 2>/dev/null||true; }
trap cleanup EXIT
export DISPLAY="$DISP"
Xvfb "$DISPLAY" -screen 0 1280x720x24 >"$TMPDIR/xvfb.log" 2>&1 & PIDS="$PIDS $!"; sleep 1
eval "$(dbus-daemon --session --fork --print-address=1 --print-pid=1 | awk 'NR==1{print "DBUS_SESSION_BUS_ADDRESS="$1} NR==2{print "DBUS_PID="$1}')"
export DBUS_SESSION_BUS_ADDRESS; PIDS="$PIDS $DBUS_PID"
shot(){
  ROOT_ID=$(xwininfo -root | awk "/Window id:/ {print \$4}")
  OV_ID="$ROOT_ID" OV_W=1280 OV_H=720 OV_OUT="$TMPDIR/root.rgb" target/debug/examples/ovdump >/dev/null 2>&1 || fail "shot $1"
  python3 -c "
from PIL import Image
d=open('$TMPDIR/root.rgb','rb').read(); assert len(d)==1280*720*4
Image.frombytes('RGB',(1280,720),d,'raw','BGRX').save('$OUT/$1')" || fail "shot $1"
  [ -s "$OUT/$1" ] || fail "shot $1 empty"
}
start_session(){ # mode autohide
  printf 'mode = "%s"\n' "$1" > "$CFG/theme.toml"
  printf 'icon_size = 54\nmagnification = true\nautohide = %s\n' "$2" > "$CFG/dock.toml"
  : > "$TMPDIR/session.log"
  markhor-session >"$TMPDIR/session.log" 2>&1 & SES_PID=$!; PIDS="$PIDS $SES_PID"
  i=0; while [ $i -lt 60 ]; do grep -q SESSION_STARTED "$TMPDIR/session.log" 2>/dev/null && break; sleep 0.5; i=$((i+1)); done
  grep -q SESSION_STARTED "$TMPDIR/session.log" || fail "session $1"
  sleep 2
}
stop_session(){ for c in $(pgrep -P "$SES_PID" 2>/dev/null||true); do kill "$c" 2>/dev/null||true; done; kill "$SES_PID" 2>/dev/null||true; sleep 1; }
win_geo(){ WID=$(xdotool search --class "$1" 2>/dev/null | head -1); [ -n "$WID" ] || fail "window $1"; GEO=$(xdotool getwindowgeometry "$WID"); WX=$(echo "$GEO"|sed -n 's/.*Position: \([0-9-]*\),.*/\1/p'|head -1); WY=$(echo "$GEO"|sed -n 's/.*Position: [0-9-]*,\([0-9-]*\).*/\1/p'|head -1); WW=$(echo "$GEO"|sed -n 's/.*Geometry: \([0-9]*\)x.*/\1/p'|head -1); WH=$(echo "$GEO"|sed -n 's/.*Geometry: [0-9]*x\([0-9]*\).*/\1/p'|head -1); }

# Dark comp-off, autohide OFF, Weather maximised
start_session dark false
MARKHOR_WEATHER_OFFLINE=1 MARKHOR_WEATHER_GEOMETRY=140,60,1000,620 markhor-weather >"$TMPDIR/weather.log" 2>&1 & WE_PID=$!; PIDS="$PIDS $WE_PID"
sleep 3; grep -q "WEATHER_OFFLINE data=true" "$TMPDIR/weather.log" || fail "weather cache"
shot weather-dark.png
# maximise via WM ipc if available else xdotool key super+Up
WID=$(xdotool search --class markhor-weather | head -1); xdotool windowactivate $WID; sleep 0.5; xdotool key ctrl+alt+Return; sleep 1
win_geo markhor-weather; echo "V211_MAX_OFF geo=$WX,$WY ${WW}x$WH bottom=$((WY+WH))"
[ $((WY+WH)) -le 650 ] || fail "maximised under dock autohide off bottom=$((WY+WH))"
shot weather-max-autohide-off.png
# toggle autohide ON while maximised -> grows full height
printf 'icon_size = 54\nmagnification = true\nautohide = true\n' > "$CFG/dock.toml"; sleep 2
win_geo markhor-weather; echo "V211_MAX_ON geo=$WX,$WY ${WW}x$WH bottom=$((WY+WH))"
grep -q MAXIMISED_RELAYOUT "$TMPDIR/session.log" || fail "no relayout on autohide toggle"
shot weather-max-autohide-on.png
# toggle OFF again -> shrinks above dock (owner path)
printf 'icon_size = 54\nmagnification = true\nautohide = false\n' > "$CFG/dock.toml"; sleep 2
win_geo markhor-weather; echo "V211_MAX_OFF2 bottom=$((WY+WH))"
[ $((WY+WH)) -le 650 ] || fail "maximised stayed under dock after toggle off"
shot weather-max-toggle-back.png
# magnification hover over dock centre comp-off
eval "$(xprop -root _MARKHOR_DOCK_ICON_CENTERS 2>/dev/null | python3 -c '
import re,sys
for line in re.findall(r"\"([^\"]*)\"",sys.stdin.read()):
  for part in line.split("\\n"):
    f=part.split("\\t")
    if len(f)==3 and f[0]=="markhor-files": print("DX=%s DY=%s"%(f[1],f[2]))')"
[ -n "${DX:-}" ] || fail "dock centres"
xdotool mousemove "$DX" "$DY"; sleep 1; shot dock-magnified.png
grep DOCK_GEOMETRY "$TMPDIR/session.log" | tail -1
kill "$WE_PID" 2>/dev/null||true; sleep 1
# autohide ON + floating small window, band clear -> dock visible
printf 'icon_size = 54\nmagnification = true\nautohide = true\n' > "$CFG/dock.toml"
MARKHOR_WEATHER_OFFLINE=1 MARKHOR_WEATHER_GEOMETRY=140,60,700,420 markhor-weather >"$TMPDIR/weather.log" 2>&1 & WE_PID=$!; PIDS="$PIDS $WE_PID"
sleep 3; xdotool mousemove 640 300; sleep 2
shot dock-autohide-floating.png
grep DOCK_AUTOHIDE "$TMPDIR/session.log" | tail -3 || true
kill "$WE_PID" 2>/dev/null||true
stop_session
# Light weather cards
start_session light false
MARKHOR_WEATHER_OFFLINE=1 MARKHOR_WEATHER_GEOMETRY=140,60,1000,620 markhor-weather >"$TMPDIR/weather.log" 2>&1 & WE_PID=$!; PIDS="$PIDS $WE_PID"
sleep 3; shot weather-light.png
kill "$WE_PID" 2>/dev/null||true
stop_session
python3 scripts/audit-card-padding.py || fail "card padding audit"
echo "V211_PROOF_OK shots=$(ls $OUT/*.png | wc -l)"
