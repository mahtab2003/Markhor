#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# v199-proof.sh — v0.0.199 proof. markhor-music
# header bounded pass: at narrow 480 the view
# heading collapsed to 0 behind a full-pane
# search field (both text sizes) and the group
# back button painted over the sidebar. Now
# once the heading would fall below
# music_header_heading_min_width (80) search
# (and back) shrink proportionally inside the
# pane (heading 80 / search 116 at 480;
# heading 80 / back 48 / search 58 with a
# group; exact at 900 and wherever the heading
# stayed usable).
#
# Deterministic gate: GUI under Xvfb
# 1280x720, seeded scratch HOME (one real wav
# in Music), light+dark, default +
# font_size 17, Music 900 wide + real resize
# to narrow 480, real clicks on the search
# field (typed), Albums + a group row into
# the back-button header, and Back.
# MUSIC_HEADER geometry is machine-checked
# at every capture. Captures
# docs/screenshots/v0.0.199/. PID-scoped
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
OUT=docs/screenshots/v0.0.199; mkdir -p "$OUT"; rm -f "$OUT"/*.png
. scripts/proof-common.sh
export HOME="$PWD/target/v199-home-$RUN_ID"
export TMPDIR="$PWD/target/v199-tmp-$RUN_ID"
rm -rf "$HOME" "$TMPDIR"
mkdir -p "$HOME/.config/markhor" "$HOME/.cache/markhor" "$HOME/Desktop" "$HOME/Documents" "$HOME/Downloads" "$HOME/Pictures" "$HOME/Music" "$HOME/Videos" "$HOME/.local/share/markhor" "$HOME/.local/share/applications" "$TMPDIR"
python3 - "$HOME/Music/sample-tone.wav" <<'PYEOF'
import math,struct,sys,wave
w=wave.open(sys.argv[1],"wb"); w.setnchannels(1); w.setsampwidth(2); w.setframerate(8000)
w.writeframes(b"".join(struct.pack("<h",int(8000*math.sin(2*math.pi*440*i/8000))) for i in range(8000*5)))
w.close()
PYEOF
printf 'comp_mode = "on"\n' > "$HOME/.config/markhor/wm.toml"
printf 'dnd = true\n' > "$HOME/.config/markhor/notify.toml"
export XDG_RUNTIME_DIR="$TMPDIR/run"; mkdir -p "$XDG_RUNTIME_DIR"; chmod 700 "$XDG_RUNTIME_DIR"
export SDL_AUDIODRIVER=dummy
CFG="$HOME/.config/markhor"
fail(){ echo "V199_FAIL $1"; tail -20 "$TMPDIR/music.log" 2>/dev/null||true; exit 1; }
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

check_geom(){ # $1 tag $2 mode exact|bounded|bounded-back
  python3 - "$TMPDIR/music.log" "$1" "$2" <<'PYEOF' || fail "geom $1"
import re,sys
mode=sys.argv[3]
rows=[]
for l in open(sys.argv[1],errors="replace"):
    if l.startswith("MUSIC_HEADER "):
        rows.append(dict((k,int(v)) for k,v in re.findall(r"(\w+)=(-?\d+)",l)))
assert rows,"no MUSIC_HEADER"
m=rows[-1]
if mode=="exact":
    assert (m["w"],m["pw"],m["back"],m["heading_max_w"],m["search_off"],m["search_w"])==(900,628,0,396,408,220),m
elif mode=="bounded":
    assert (m["w"],m["pw"],m["back"],m["heading_max_w"],m["search_off"],m["search_w"])==(480,208,0,80,92,116),m
else:
    assert (m["w"],m["pw"],m["back"],m["heading_max_w"],m["back_off"],m["back_w"],m["search_off"],m["search_w"])==(480,208,1,80,92,48,150,58),m
print("GUI_MUSIC_HEADER_OK %s mode=%s w=%d heading=%d search_off=%d search_w=%d back_w=%d"%(sys.argv[2],mode,m["w"],m["heading_max_w"],m["search_off"],m["search_w"],m["back_w"]))
PYEOF
}
run_case(){ # mode metrics tag shotset
  if [ "$2" = large ]; then printf 'font_size = 17.0\n' > "$CFG/metrics.toml"; else rm -f "$CFG/metrics.toml"; fi
  start_session "$1"
  : > "$TMPDIR/music.log"
  MARKHOR_MUSIC_GEOMETRY=130,40,900,580 markhor-music >"$TMPDIR/music.log" 2>&1 & APP_PID=$!
  wait_log "$TMPDIR/music.log" "MUSIC_READY tracks=1" ready; sleep 1; win_xy
  case "$4" in a|b|d) shot "music-$3.png";; esac
  check_geom "music-$3" exact
  xdotool windowsize "$WID" 480 580; sleep 1.5; win_xy
  check_geom "music-$3-narrow" bounded
  case "$4" in b) shot "music-$3-narrow.png";; esac
  # Real click into the narrow search field, type.
  click_rel 398 24 1
  xdotool type --delay 5 "sample"; sleep 1; win_xy
  case "$4" in a|c) shot "music-$3-narrow-search.png";; esac
  xdotool key End; xdotool key BackSpace BackSpace BackSpace BackSpace BackSpace BackSpace; sleep 1
  # Real clicks: Albums, then the group row into
  # the back-button header at narrow.
  click_rel 60 98 1
  click_rel 340 82 1
  check_geom "music-$3-narrow-group" bounded-back
  case "$4" in c|d) shot "music-$3-narrow-group.png";; esac
  # Real click on the narrow back button.
  click_rel 364 26 2
  check_geom "music-$3-back" bounded
  echo "GUI_MUSIC_CLICKS_OK $3"
  kill_pid "$APP_PID"; APP_PID=""; sleep 1; stop_session
}
run_case light default light a
run_case light large light-large b
run_case dark large dark-large c
run_case dark default dark d
python3 - <<'PYEOF' || fail "screenshots missing/identical"
import glob,hashlib
files=sorted(glob.glob("docs/screenshots/v0.0.199/*.png"))
assert len(files)==8,files
hashes={hashlib.md5(open(f,"rb").read()).hexdigest() for f in files}
assert len(hashes)==8,"duplicate screenshots"
print("V199_SHOTS_OK",len(files))
PYEOF
python3 scripts/audit-broken-spaces.py "$OUT" || fail "broken spaces audit"
echo V199_PROOF_OK
