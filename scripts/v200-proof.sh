#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# v200-proof.sh — v0.0.200 proof. markhor-music
# player-bar bounded pass: at narrow 480 the
# title collapsed to 0, Prev painted over the
# sidebar and the Volume label over the elapsed
# clock (both text sizes). Now once the title
# would fall below music_player_title_min_width
# (80) transport takes its own row inside the
# pane (37/49/37/61 at 480, title 208) and the
# Volume label/slider shrink proportionally
# right of the reserved clock (48/61 default,
# 40/37 at font_size 17); exact at 900 and
# wherever the title stayed usable.
#
# Deterministic gate: GUI under Xvfb
# 1280x720, seeded scratch HOME (one real wav
# in Music), light+dark, default +
# font_size 17, Music 900 wide + real resize
# to narrow 480, real clicks on a track row
# (playing), narrow Play/Pause, the narrow
# volume slider and narrow Stop.
# MUSIC_LINES geometry is machine-checked
# at every capture. Captures
# docs/screenshots/v0.0.200/. PID-scoped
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
OUT=docs/screenshots/v0.0.200; mkdir -p "$OUT"; rm -f "$OUT"/*.png
. scripts/proof-common.sh
export HOME="$PWD/target/v200-home-$RUN_ID"
export TMPDIR="$PWD/target/v200-tmp-$RUN_ID"
rm -rf "$HOME" "$TMPDIR"
mkdir -p "$HOME/.config/markhor" "$HOME/.cache/markhor" "$HOME/Desktop" "$HOME/Documents" "$HOME/Downloads" "$HOME/Pictures" "$HOME/Music" "$HOME/Videos" "$HOME/.local/share/markhor" "$HOME/.local/share/applications" "$TMPDIR"
python3 - "$HOME/Music/sample-tone.wav" <<'PYEOF'
import math,struct,sys,wave
w=wave.open(sys.argv[1],"wb"); w.setnchannels(1); w.setsampwidth(2); w.setframerate(8000)
w.writeframes(b"".join(struct.pack("<h",int(8000*math.sin(2*math.pi*440*i/8000))) for i in range(8000*60)))
w.close()
PYEOF
printf 'comp_mode = "on"\n' > "$HOME/.config/markhor/wm.toml"
printf 'dnd = true\n' > "$HOME/.config/markhor/notify.toml"
export XDG_RUNTIME_DIR="$TMPDIR/run"; mkdir -p "$XDG_RUNTIME_DIR"; chmod 700 "$XDG_RUNTIME_DIR"
export SDL_AUDIODRIVER=dummy
CFG="$HOME/.config/markhor"
fail(){ echo "V200_FAIL $1"; tail -20 "$TMPDIR/music.log" 2>/dev/null||true; exit 1; }
kill_pid(){ [ -n "${1:-}" ] && kill "$1" 2>/dev/null || true; }
cleanup(){ kill_pid "${APP_PID:-}"; if [ -n "${SES_PID:-}" ]; then for c in $(pgrep -P "$SES_PID" 2>/dev/null||true); do kill_pid "$c"; done; kill_pid "$SES_PID"; fi; sleep 1; kill_pid "${_XV:-}"; kill_pid "${DBUS_PID:-}"; rm -rf "$LOCKDIR" "$HOME" "$TMPDIR" 2>/dev/null||true; }
trap cleanup EXIT
Xvfb $DISP -screen 0 1280x720x24 >/dev/null 2>&1 & _XV=$!; sleep 1; export DISPLAY=$DISP
eval "$(dbus-daemon --session --fork --print-address=1 --print-pid=1 | awk 'NR==1{print "DBUS_SESSION_BUS_ADDRESS="$1} NR==2{print "DBUS_PID="$1}')"
export DBUS_SESSION_BUS_ADDRESS
start_session(){ printf 'mode = "%s"\n' "$1" > "$CFG/theme.toml"; : > "$TMPDIR/session.log"; markhor-session >"$TMPDIR/session.log" 2>&1 & SES_PID=$!; i=0; while [ $i -lt 60 ]; do grep -q SESSION_STARTED "$TMPDIR/session.log" 2>/dev/null && break; sleep 0.5; i=$((i+1)); done; grep -q SESSION_STARTED "$TMPDIR/session.log" || fail session; sleep 2; }
stop_session(){ if [ -n "${SES_PID:-}" ]; then for c in $(pgrep -P "$SES_PID" 2>/dev/null||true); do kill_pid "$c"; done; kill_pid "$SES_PID"; SES_PID=""; fi; sleep 1; }
win_xy(){ WID=$(xdotool search --class markhor-music | head -1); [ -n "$WID" ] || fail "no window"; WX=$(xwininfo -id "$WID"|awk '/Absolute upper-left X/{print $4}'); WY=$(xwininfo -id "$WID"|awk '/Absolute upper-left Y/{print $4}'); WW=$(xwininfo -id "$WID"|awk '/Width:/{print $2}'); echo "WIN $WX $WY $WW"; }
shot(){ sh scripts/ov-capture.sh "$OUT/$1" 1280 720 || fail "shot $1"; }
wait_log(){ i=0; while [ $i -lt 90 ]; do grep -q "$2" "$1" 2>/dev/null && return 0; sleep 0.5; i=$((i+1)); done; fail "$3"; }
click_rel(){ xdotool mousemove $(($WX + $1)) $(($WY + $2)) click 1; sleep "${3:-1}"; }

check_geom(){ # $1 tag $2 mode exact|exact-large|bounded|bounded-large
  python3 - "$TMPDIR/music.log" "$1" "$2" <<'PYEOF' || fail "geom $1"
import re,sys
mode=sys.argv[3]
rows=[]; bars=[]
for l in open(sys.argv[1],errors="replace"):
    if l.startswith("MUSIC_LINES "):
        rows.append(dict((k,int(v)) for k,v in re.findall(r"(\w+)=(-?\d+)",l)))
    if l.startswith("MUSIC_BUTTONS "):
        bars.append(dict((k,int(v)) for k,v in re.findall(r"(\w+)=(-?\d+)",l)))
assert rows and bars,"no MUSIC_LINES/BUTTONS"
m=rows[-1]; b=bars[-1]
if mode=="exact":
    assert (m["w"],m["title_max_w"],m["transport_row"],m["transport_x"],m["prev_w"],m["play_w"],m["next_w"],m["stop_w"],m["vol_x"],m["slider_x"],m["slider_w"],b["bar_h"])==(900,374,0,626,44,56,44,70,626,719,120,112),m
elif mode=="exact-large":
    assert (m["w"],m["title_max_w"],m["transport_row"],m["transport_x"],m["prev_w"],m["play_w"],m["next_w"],m["stop_w"],m["vol_x"],m["slider_x"],m["slider_w"],b["bar_h"])==(900,374,0,626,44,56,44,70,622,756,120,154),m
elif mode=="bounded":
    assert (m["w"],m["title_max_w"],m["transport_row"],m["transport_x"],m["prev_w"],m["play_w"],m["next_w"],m["stop_w"],m["elapsed_max_w"],m["vol_x"],m["vol_max_w"],m["slider_x"],m["slider_w"],b["bar_h"])==(480,208,1,248,37,49,37,61,83,339,48,395,61,188),m
else:
    assert (m["w"],m["title_max_w"],m["transport_row"],m["transport_x"],m["prev_w"],m["play_w"],m["next_w"],m["stop_w"],m["elapsed_max_w"],m["vol_x"],m["vol_max_w"],m["slider_x"],m["slider_w"],b["bar_h"])==(480,208,1,248,37,49,37,61,115,371,40,419,37,188),m
print("GUI_MUSIC_PLAYER_OK %s mode=%s w=%d title=%d transport_x=%d vol_x=%d slider_x=%d slider_w=%d bar_h=%d"%(sys.argv[2],mode,m["w"],m["title_max_w"],m["transport_x"],m["vol_x"],m["slider_x"],m["slider_w"],b["bar_h"]))
PYEOF
}
run_case(){ # mode metrics tag shotset
  if [ "$2" = large ]; then printf 'font_size = 17.0\n' > "$CFG/metrics.toml"; else rm -f "$CFG/metrics.toml"; fi
  start_session "$1"
  : > "$TMPDIR/music.log"
  MARKHOR_MUSIC_GEOMETRY=130,40,900,580 markhor-music >"$TMPDIR/music.log" 2>&1 & APP_PID=$!
  wait_log "$TMPDIR/music.log" "MUSIC_READY tracks=1" ready; sleep 1; win_xy
  # Real click on the track row: playing.
  click_rel 340 82 2; win_xy
  case "$4" in a|b|d) shot "music-$3.png";; esac
  if [ "$2" = large ]; then check_geom "music-$3" exact-large; else check_geom "music-$3" exact; fi
  xdotool windowsize "$WID" 480 580; sleep 1.5; win_xy
  if [ "$2" = large ]; then check_geom "music-$3-narrow" bounded-large; else check_geom "music-$3-narrow" bounded; fi
  case "$4" in b|c) shot "music-$3-narrow.png";; esac
  # Real click on narrow Play/Pause (317,465).
  click_rel 317 465 1; win_xy
  case "$4" in a) shot "music-$3-narrow-paused.png";; esac
  click_rel 317 465 1
  # Real click on the narrow volume slider.
  if [ "$2" = large ]; then click_rel 437 559 1; else click_rel 425 559 1; fi
  grep -q "MUSIC_VOLUME" "$TMPDIR/music.log" || fail "volume click $3"
  case "$4" in c) shot "music-$3-narrow-volume.png";; esac
  # Real click on narrow Stop (425,465).
  click_rel 425 465 1; win_xy
  case "$4" in d) shot "music-$3-narrow-stop.png";; esac
  if [ "$2" = large ]; then check_geom "music-$3-stop" bounded-large; else check_geom "music-$3-stop" bounded; fi
  echo "GUI_MUSIC_CLICKS_OK $3"
  kill_pid "$APP_PID"; APP_PID=""; sleep 1; stop_session
}
run_case light default light a
run_case light large light-large b
run_case dark large dark-large c
run_case dark default dark d
python3 - <<'PYEOF' || fail "screenshots missing/identical"
import glob,hashlib
files=sorted(glob.glob("docs/screenshots/v0.0.200/*.png"))
assert len(files)==8,files
hashes={hashlib.md5(open(f,"rb").read()).hexdigest() for f in files}
assert len(hashes)==8,"duplicate screenshots"
print("V200_SHOTS_OK",len(files))
PYEOF
python3 scripts/audit-broken-spaces.py "$OUT" || fail "broken spaces audit"
echo V200_PROOF_OK
