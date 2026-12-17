#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# v198-proof.sh — v0.0.198 proof. markhor-photos
# grid-header bounded pass: at narrow 480 the
# search field collapsed to a 22 px sliver
# (17 px at font_size 17) beside a full-width
# Slideshow button, title ellipsised to
# "Ph...". Now once the field would fall
# below photos_header_search_min_width (120)
# search and Slideshow shrink proportionally
# inside the pane (92/52 at 480, 95/49 at
# font_size 17; exact at 980 and wherever the
# field stayed usable).
#
# Deterministic gate: GUI under Xvfb
# 1280x720, seeded scratch HOME (one real
# photo in Pictures), light+dark, default +
# font_size 17, Photos 980 wide + real resize
# to narrow 480, real clicks on the search
# field (typed), Slideshow at narrow, a grid
# cell into the viewer and Back.
# PHOTOS_HEADER geometry is machine-checked
# at every capture. Captures
# docs/screenshots/v0.0.198/. PID-scoped
# cleanup.
set -e
cd "$(dirname "$0")/.."
export PATH="$HOME/.cargo/bin:$PWD/target/apt-tools/root/usr/bin:$PATH"
export LD_LIBRARY_PATH="$PWD/target/apt-tools/root/usr/lib/x86_64-linux-gnu${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}"
export CARGO_BUILD_JOBS=2 LIBRARY_PATH="$PWD/tools/lib"
export TMPDIR="$PWD/target/tmp-build"; mkdir -p "$TMPDIR"
cargo build 2>/dev/null
export PATH="$PWD/target/debug:$PATH"
OUT=docs/screenshots/v0.0.198; mkdir -p "$OUT"; rm -f "$OUT"/*.png
. scripts/proof-common.sh
export HOME="$PWD/target/v198-home-$RUN_ID"
export TMPDIR="$PWD/target/v198-tmp-$RUN_ID"
rm -rf "$HOME" "$TMPDIR"
mkdir -p "$HOME/.config/markhor" "$HOME/.cache/markhor" "$HOME/Desktop" "$HOME/Documents" "$HOME/Downloads" "$HOME/Pictures" "$HOME/Music" "$HOME/Videos" "$HOME/.local/share/markhor" "$HOME/.local/share/applications" "$TMPDIR"
cp docs/screenshots/v0.0.197/store-light.png "$HOME/Pictures/sample-photo.png"
printf 'comp_mode = "on"\n' > "$HOME/.config/markhor/wm.toml"
printf 'dnd = true\n' > "$HOME/.config/markhor/notify.toml"
export XDG_RUNTIME_DIR="$TMPDIR/run"; mkdir -p "$XDG_RUNTIME_DIR"; chmod 700 "$XDG_RUNTIME_DIR"
export SDL_AUDIODRIVER=dummy
CFG="$HOME/.config/markhor"
fail(){ echo "V198_FAIL $1"; tail -20 "$TMPDIR/photos.log" 2>/dev/null||true; exit 1; }
kill_pid(){ [ -n "${1:-}" ] && kill "$1" 2>/dev/null || true; }
cleanup(){ kill_pid "${APP_PID:-}"; if [ -n "${SES_PID:-}" ]; then for c in $(pgrep -P "$SES_PID" 2>/dev/null||true); do kill_pid "$c"; done; kill_pid "$SES_PID"; fi; sleep 1; kill_pid "${_XV:-}"; kill_pid "${DBUS_PID:-}"; rm -rf "$LOCKDIR" "$HOME" "$TMPDIR" 2>/dev/null||true; }
trap cleanup EXIT
Xvfb $DISP -screen 0 1280x720x24 >/dev/null 2>&1 & _XV=$!; sleep 1; export DISPLAY=$DISP
eval "$(dbus-daemon --session --fork --print-address=1 --print-pid=1 | awk 'NR==1{print "DBUS_SESSION_BUS_ADDRESS="$1} NR==2{print "DBUS_PID="$1}')"
export DBUS_SESSION_BUS_ADDRESS
start_session(){ printf 'mode = "%s"\n' "$1" > "$CFG/theme.toml"; : > "$TMPDIR/session.log"; markhor-session >"$TMPDIR/session.log" 2>&1 & SES_PID=$!; i=0; while [ $i -lt 60 ]; do grep -q SESSION_STARTED "$TMPDIR/session.log" 2>/dev/null && break; sleep 0.5; i=$((i+1)); done; grep -q SESSION_STARTED "$TMPDIR/session.log" || fail session; sleep 2; }
stop_session(){ if [ -n "${SES_PID:-}" ]; then for c in $(pgrep -P "$SES_PID" 2>/dev/null||true); do kill_pid "$c"; done; kill_pid "$SES_PID"; SES_PID=""; fi; sleep 1; }
win_xy(){ WID=$(xdotool search --class markhor-photos | head -1); [ -n "$WID" ] || fail "no window"; WX=$(xwininfo -id "$WID"|awk '/Absolute upper-left X/{print $4}'); WY=$(xwininfo -id "$WID"|awk '/Absolute upper-left Y/{print $4}'); WW=$(xwininfo -id "$WID"|awk '/Width:/{print $2}'); echo "WIN $WX $WY $WW"; }
shot(){ sh scripts/ov-capture.sh "$OUT/$1" 1280 720 || fail "shot $1"; }
wait_log(){ i=0; while [ $i -lt 90 ]; do grep -q "$2" "$1" 2>/dev/null && return 0; sleep 0.5; i=$((i+1)); done; fail "$3"; }
click_rel(){ xdotool mousemove $(($WX + $1)) $(($WY + $2)) click 1; sleep "${3:-1}"; }

check_geom(){ # $1 tag $2 mode exact|large|bounded|bounded-large
  python3 - "$TMPDIR/photos.log" "$1" "$2" <<'PYEOF' || fail "geom $1"
import re,sys
mode=sys.argv[3]
rows=[]
for l in open(sys.argv[1],errors="replace"):
    if l.startswith("PHOTOS_HEADER "):
        rows.append(dict((k,int(v)) for k,v in re.findall(r"(\w+)=(-?\d+)",l)))
assert rows,"no PHOTOS_HEADER"
m=rows[-1]
assert m["search_x"]+m["search_w"]+10+m["show_w"]==m["win_w"]-14,m
if mode=="exact":
    assert (m["win_w"],m["search_x"],m["search_w"],m["show_w"])==(980,624,210,122),m
elif mode=="large":
    assert (m["win_w"],m["search_x"],m["search_w"],m["show_w"])==(980,583,246,127),m
elif mode=="bounded":
    assert (m["win_w"],m["search_x"],m["search_w"],m["show_w"])==(480,312,92,52),m
else:
    assert (m["win_w"],m["search_x"],m["search_w"],m["show_w"])==(480,312,95,49),m
print("GUI_PHOTOS_HEADER_OK %s mode=%s win_w=%d search_x=%d search_w=%d show_w=%d"%(sys.argv[2],mode,m["win_w"],m["search_x"],m["search_w"],m["show_w"]))
PYEOF
}
run_case(){ # mode metrics tag shotset
  if [ "$2" = large ]; then printf 'font_size = 17.0\n' > "$CFG/metrics.toml"; else rm -f "$CFG/metrics.toml"; fi
  start_session "$1"
  : > "$TMPDIR/photos.log"
  MARKHOR_PHOTOS_GEOMETRY=150,40,980,620 markhor-photos >"$TMPDIR/photos.log" 2>&1 & APP_PID=$!
  wait_log "$TMPDIR/photos.log" "PHOTOS_READY photos=1" ready; sleep 1; win_xy
  case "$4" in a|b|d) shot "photos-$3.png";; esac
  if [ "$2" = large ]; then check_geom "photos-$3" large; else check_geom "photos-$3" exact; fi
  xdotool windowsize "$WID" 480 620; sleep 1.5; win_xy
  if [ "$2" = large ]; then check_geom "photos-$3-narrow" bounded-large; else check_geom "photos-$3-narrow" bounded; fi
  case "$4" in b|c) shot "photos-$3-narrow.png";; esac
  # Real click into the narrow search field, type.
  click_rel 350 24 1
  xdotool type --delay 5 "sample"; sleep 1; win_xy
  case "$4" in a|c) shot "photos-$3-narrow-search.png";; esac
  xdotool key ctrl+a; xdotool key BackSpace; sleep 1
  if [ "$4" = c ]; then
    # Real click on the narrow Slideshow button
    # (x 417..466), then Escape out of the show.
    click_rel 440 24 2
    xdotool key Escape; sleep 1; win_xy
  fi
  if [ "$4" = d ]; then
    # Real click on the grid cell into the
    # viewer at narrow, then Back.
    click_rel 306 110 2
    shot "photos-$3-narrow-viewer.png"
    click_rel 60 30 1
    if [ "$2" = large ]; then check_geom "photos-$3-back" bounded-large; else check_geom "photos-$3-back" bounded; fi
  fi
  echo "GUI_PHOTOS_CLICKS_OK $3"
  kill_pid "$APP_PID"; APP_PID=""; sleep 1; stop_session
}
run_case light default light a
run_case light large light-large b
run_case dark large dark-large c
run_case dark default dark d
python3 - <<'PYEOF' || fail "screenshots missing/identical"
import glob,hashlib
files=sorted(glob.glob("docs/screenshots/v0.0.198/*.png"))
assert len(files)==8,files
hashes={hashlib.md5(open(f,"rb").read()).hexdigest() for f in files}
assert len(hashes)==8,"duplicate screenshots"
print("V198_SHOTS_OK",len(files))
PYEOF
python3 scripts/audit-broken-spaces.py "$OUT" || fail "broken spaces audit"
echo V198_PROOF_OK
