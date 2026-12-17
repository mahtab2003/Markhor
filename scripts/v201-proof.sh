#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# v201-proof.sh — v0.0.201 proof. markhor-podcasts
# player-bar bounded pass: at narrow 480 the
# now-playing title bound collapsed to 10 px
# (0 at font_size 17) beside the full-size
# Volume/Speed/Pause/Stop group. Now once the
# title would fall below
# podcasts_player_title_min_width (80) the
# group shrinks proportionally right of the
# reserved title/clock (100/79/74/71 at 480,
# 87/99/76/62 at font_size 17, title 80);
# exact at 920 and wherever the title stayed
# usable.
#
# Deterministic gate: GUI under Xvfb
# 1280x720, seeded scratch HOME (no
# subscriptions), light+dark, default +
# font_size 17, Podcasts 920 wide + real
# resize to narrow 480, real clicks on narrow
# Speed, the narrow volume slider, narrow
# Pause and narrow Stop. PODCASTS_PLAYER
# geometry is machine-checked at every
# capture. Captures
# docs/screenshots/v0.0.201/. PID-scoped
# cleanup.
set -e
cd "$(dirname "$0")/.."
export PATH="$HOME/.cargo/bin:$PWD/target/apt-tools/root/usr/bin:$PATH"
export LD_LIBRARY_PATH="$PWD/target/apt-tools/root/usr/lib/x86_64-linux-gnu${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}"
export CARGO_BUILD_JOBS=2 LIBRARY_PATH="$PWD/tools/lib"
export TMPDIR="$PWD/target/tmp-build"; mkdir -p "$TMPDIR"
cargo build 2>/dev/null
cargo build -p markhor-x11 --example ovdump 2>/dev/null
export PATH="$PWD/target/debug:$PATH"
OUT=docs/screenshots/v0.0.201; mkdir -p "$OUT"; rm -f "$OUT"/*.png
. scripts/proof-common.sh
export HOME="$PWD/target/v201-home-$RUN_ID"
export TMPDIR="$PWD/target/v201-tmp-$RUN_ID"
rm -rf "$HOME" "$TMPDIR"
mkdir -p "$HOME/.config/markhor" "$HOME/.cache/markhor" "$HOME/Desktop" "$HOME/Documents" "$HOME/Downloads" "$HOME/Pictures" "$HOME/Music" "$HOME/Videos" "$HOME/.local/share/markhor" "$HOME/.local/share/applications" "$TMPDIR"
printf 'comp_mode = "on"\n' > "$HOME/.config/markhor/wm.toml"
printf 'dnd = true\n' > "$HOME/.config/markhor/notify.toml"
export XDG_RUNTIME_DIR="$TMPDIR/run"; mkdir -p "$XDG_RUNTIME_DIR"; chmod 700 "$XDG_RUNTIME_DIR"
export SDL_AUDIODRIVER=dummy
CFG="$HOME/.config/markhor"
fail(){ echo "V201_FAIL $1"; tail -20 "$TMPDIR/podcasts.log" 2>/dev/null||true; exit 1; }
kill_pid(){ [ -n "${1:-}" ] && kill "$1" 2>/dev/null || true; }
cleanup(){ kill_pid "${APP_PID:-}"; if [ -n "${SES_PID:-}" ]; then for c in $(pgrep -P "$SES_PID" 2>/dev/null||true); do kill_pid "$c"; done; kill_pid "$SES_PID"; fi; sleep 1; kill_pid "${_XV:-}"; kill_pid "${DBUS_PID:-}"; rm -rf "$LOCKDIR" "$HOME" "$TMPDIR" 2>/dev/null||true; }
trap cleanup EXIT
Xvfb $DISP -screen 0 1280x720x24 >/dev/null 2>&1 & _XV=$!; sleep 1; export DISPLAY=$DISP
eval "$(dbus-daemon --session --fork --print-address=1 --print-pid=1 | awk 'NR==1{print "DBUS_SESSION_BUS_ADDRESS="$1} NR==2{print "DBUS_PID="$1}')"
export DBUS_SESSION_BUS_ADDRESS
start_session(){ printf 'mode = "%s"\n' "$1" > "$CFG/theme.toml"; : > "$TMPDIR/session.log"; markhor-session >"$TMPDIR/session.log" 2>&1 & SES_PID=$!; i=0; while [ $i -lt 60 ]; do grep -q SESSION_STARTED "$TMPDIR/session.log" 2>/dev/null && break; sleep 0.5; i=$((i+1)); done; grep -q SESSION_STARTED "$TMPDIR/session.log" || fail session; sleep 2; }
stop_session(){ if [ -n "${SES_PID:-}" ]; then for c in $(pgrep -P "$SES_PID" 2>/dev/null||true); do kill_pid "$c"; done; kill_pid "$SES_PID"; SES_PID=""; fi; sleep 1; }
win_xy(){ i=0; WID=""; while [ $i -lt 20 ]; do WID=$(xdotool search --class markhor-podcasts | head -1); [ -n "$WID" ] && break; sleep 0.5; i=$((i+1)); done; [ -n "$WID" ] || fail "no window"; WX=$(xwininfo -id "$WID"|awk '/Absolute upper-left X/{print $4}'); WY=$(xwininfo -id "$WID"|awk '/Absolute upper-left Y/{print $4}'); WW=$(xwininfo -id "$WID"|awk '/Width:/{print $2}'); echo "WIN $WX $WY $WW"; }
shot(){ sh scripts/ov-capture.sh "$OUT/$1" 1280 720 || fail "shot $1"; }
wait_log(){ i=0; while [ $i -lt 90 ]; do grep -q "$2" "$1" 2>/dev/null && return 0; sleep 0.5; i=$((i+1)); done; fail "$3"; }
click_rel(){ xdotool mousemove $(($WX + $1)) $(($WY + $2)) click 1; sleep "${3:-1}"; }

check_geom(){ # $1 tag $2 mode exact|exact-large|bounded|bounded-large
  python3 - "$TMPDIR/podcasts.log" "$1" "$2" <<'PYEOF' || fail "geom $1"
import re,sys
mode=sys.argv[3]
rows=[]
for l in open(sys.argv[1],errors="replace"):
    if l.startswith("PODCASTS_PLAYER "):
        rows.append(dict((k,int(v)) for k,v in re.findall(r"(\w+)=(-?\d+)",l)))
assert rows,"no PODCASTS_PLAYER"
m=rows[-1]
if mode=="exact":
    assert (m["w"],m["title_max"],m["clock_max"],m["vol_x"],m["vol_w"],m["speed_x"],m["speed_w"],m["pause_x"],m["pause_w"],m["stop_x"],m["stop_w"])==(920,450,300,482,120,610,94,712,90,810,86),m
elif mode=="exact-large":
    assert (m["w"],m["title_max"],m["clock_max"],m["vol_x"],m["vol_w"],m["speed_x"],m["speed_w"],m["pause_x"],m["pause_w"],m["stop_x"],m["stop_w"])==(920,395,300,423,120,551,137,696,106,810,86),m
elif mode=="bounded":
    assert (m["w"],m["title_max"],m["clock_max"],m["vol_x"],m["vol_w"],m["speed_x"],m["speed_w"],m["pause_x"],m["pause_w"],m["stop_x"],m["stop_w"])==(480,80,80,108,100,216,79,303,74,385,71),m
else:
    assert (m["w"],m["title_max"],m["clock_max"],m["vol_x"],m["vol_w"],m["speed_x"],m["speed_w"],m["pause_x"],m["pause_w"],m["stop_x"],m["stop_w"])==(480,80,80,108,87,203,99,310,76,394,62),m
print("GUI_PODCASTS_PLAYER_OK %s mode=%s w=%d title=%d vol_x=%d vol_w=%d speed_w=%d pause_w=%d stop_w=%d"%(sys.argv[2],mode,m["w"],m["title_max"],m["vol_x"],m["vol_w"],m["speed_w"],m["pause_w"],m["stop_w"]))
PYEOF
}
run_case(){ # mode metrics tag shotset
  if [ "$2" = large ]; then printf 'font_size = 17.0\n' > "$CFG/metrics.toml"; else rm -f "$CFG/metrics.toml"; fi
  start_session "$1"
  : > "$TMPDIR/podcasts.log"
  MARKHOR_PODCASTS_GEOMETRY=130,40,920,600 markhor-podcasts >"$TMPDIR/podcasts.log" 2>&1 & APP_PID=$!
  wait_log "$TMPDIR/podcasts.log" "PODCASTS_READY" ready; sleep 1; win_xy
  case "$4" in a|b|d) shot "podcasts-$3.png";; esac
  if [ "$2" = large ]; then check_geom "podcasts-$3" exact-large; else check_geom "podcasts-$3" exact; fi
  xdotool windowsize "$WID" 480 600; sleep 1.5; win_xy
  if [ "$2" = large ]; then check_geom "podcasts-$3-narrow" bounded-large; else check_geom "podcasts-$3-narrow" bounded; fi
  case "$4" in b|c) shot "podcasts-$3-narrow.png";; esac
  # Real click on narrow Speed (255,558).
  click_rel 255 558 1; win_xy
  grep -q "PODCASTS_SPEED" "$TMPDIR/podcasts.log" || fail "speed click $3"
  case "$4" in a) shot "podcasts-$3-narrow-speed.png";; esac
  # Real click on the narrow volume slider.
  click_rel 140 562 1
  grep -q "PODCASTS_VOLUME" "$TMPDIR/podcasts.log" || fail "volume click $3"
  case "$4" in c) shot "podcasts-$3-narrow-volume.png";; esac
  # Real clicks on narrow Pause, then Stop.
  if [ "$2" = large ]; then click_rel 348 558 1; click_rel 425 558 1; else click_rel 340 558 1; click_rel 420 558 1; fi
  win_xy
  case "$4" in d) shot "podcasts-$3-narrow-stop.png";; esac
  if [ "$2" = large ]; then check_geom "podcasts-$3-stop" bounded-large; else check_geom "podcasts-$3-stop" bounded; fi
  echo "GUI_PODCASTS_CLICKS_OK $3"
  kill_pid "$APP_PID"; APP_PID=""; sleep 1; stop_session
}
run_case light default light a
run_case light large light-large b
run_case dark large dark-large c
run_case dark default dark d
python3 - <<'PYEOF' || fail "screenshots missing/identical"
import glob,hashlib
files=sorted(glob.glob("docs/screenshots/v0.0.201/*.png"))
assert len(files)==8,files
hashes={hashlib.md5(open(f,"rb").read()).hexdigest() for f in files}
assert len(hashes)==8,"duplicate screenshots"
print("V201_SHOTS_OK",len(files))
PYEOF
python3 scripts/audit-broken-spaces.py "$OUT" || fail "broken spaces audit"
echo V201_PROOF_OK
