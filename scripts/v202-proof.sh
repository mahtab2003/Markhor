#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# v202-proof.sh — v0.0.202 proof. markhor-photos
# viewer toolbar/bottom-bar bounded pass: at
# narrow 480 the title bound collapsed to
# 40 px, the count to 24 (0 at font_size 17)
# and the status to 0 beside the full-size
# back/icon toolbar and bottom buttons, and
# the Zoom label painted under Move to
# Trash. Now title, count, Zoom and status
# reserve photos_viewer_text_min_width (80)
# and the control groups shrink
# proportionally (back 65 + 26 px icons,
# bottom 32/32/80/97 at 480; back 77 + 24 px
# icons, bottom 27/27/82/105 at font_size
# 17; exact at 980).
#
# Deterministic gate: GUI under Xvfb
# 1280x720, seeded scratch HOME (three real
# photos in Pictures), light+dark, default +
# font_size 17, Photos viewer 980 wide + real
# resize to narrow 480, real clicks on the
# narrow favourite icon, narrow zoom +,
# narrow Actual size and narrow Back.
# PHOTOS_LINES geometry is machine-checked
# at every capture. Captures
# docs/screenshots/v0.0.202/. PID-scoped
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
OUT=docs/screenshots/v0.0.202; mkdir -p "$OUT"; rm -f "$OUT"/*.png
. scripts/proof-common.sh
export HOME="$PWD/target/v202-home-$RUN_ID"
export TMPDIR="$PWD/target/v202-tmp-$RUN_ID"
rm -rf "$HOME" "$TMPDIR"
mkdir -p "$HOME/.config/markhor" "$HOME/.cache/markhor" "$HOME/Desktop" "$HOME/Documents" "$HOME/Downloads" "$HOME/Pictures" "$HOME/Music" "$HOME/Videos" "$HOME/.local/share/markhor" "$HOME/.local/share/applications" "$TMPDIR"
cp docs/screenshots/v0.0.197/store-light.png "$HOME/Pictures/sample-photo-2026.png"
cp docs/screenshots/v0.0.197/store-light.png "$HOME/Pictures/second-photo.png"
cp docs/screenshots/v0.0.197/store-light.png "$HOME/Pictures/third-photo.png"
printf 'comp_mode = "on"\n' > "$HOME/.config/markhor/wm.toml"
printf 'dnd = true\n' > "$HOME/.config/markhor/notify.toml"
export XDG_RUNTIME_DIR="$TMPDIR/run"; mkdir -p "$XDG_RUNTIME_DIR"; chmod 700 "$XDG_RUNTIME_DIR"
export SDL_AUDIODRIVER=dummy
CFG="$HOME/.config/markhor"
fail(){ echo "V202_FAIL $1"; tail -20 "$TMPDIR/photos.log" 2>/dev/null||true; exit 1; }
kill_pid(){ [ -n "${1:-}" ] && kill "$1" 2>/dev/null || true; }
cleanup(){ kill_pid "${APP_PID:-}"; if [ -n "${SES_PID:-}" ]; then for c in $(pgrep -P "$SES_PID" 2>/dev/null||true); do kill_pid "$c"; done; kill_pid "$SES_PID"; fi; sleep 1; kill_pid "${_XV:-}"; kill_pid "${DBUS_PID:-}"; rm -rf "$LOCKDIR" "$HOME" "$TMPDIR" 2>/dev/null||true; }
trap cleanup EXIT
Xvfb $DISP -screen 0 1280x720x24 >/dev/null 2>&1 & _XV=$!; sleep 1; export DISPLAY=$DISP
eval "$(dbus-daemon --session --fork --print-address=1 --print-pid=1 | awk 'NR==1{print "DBUS_SESSION_BUS_ADDRESS="$1} NR==2{print "DBUS_PID="$1}')"
export DBUS_SESSION_BUS_ADDRESS
start_session(){ printf 'mode = "%s"\n' "$1" > "$CFG/theme.toml"; : > "$TMPDIR/session.log"; markhor-session >"$TMPDIR/session.log" 2>&1 & SES_PID=$!; i=0; while [ $i -lt 60 ]; do grep -q SESSION_STARTED "$TMPDIR/session.log" 2>/dev/null && break; sleep 0.5; i=$((i+1)); done; grep -q SESSION_STARTED "$TMPDIR/session.log" || fail session; sleep 2; }
stop_session(){ if [ -n "${SES_PID:-}" ]; then for c in $(pgrep -P "$SES_PID" 2>/dev/null||true); do kill_pid "$c"; done; kill_pid "$SES_PID"; SES_PID=""; fi; sleep 1; }
win_xy(){ i=0; WID=""; while [ $i -lt 20 ]; do WID=$(xdotool search --class markhor-photos | head -1); [ -n "$WID" ] && break; sleep 0.5; i=$((i+1)); done; [ -n "$WID" ] || fail "no window"; WX=$(xwininfo -id "$WID"|awk '/Absolute upper-left X/{print $4}'); WY=$(xwininfo -id "$WID"|awk '/Absolute upper-left Y/{print $4}'); WW=$(xwininfo -id "$WID"|awk '/Width:/{print $2}'); echo "WIN $WX $WY $WW"; }
shot(){ sh scripts/ov-capture.sh "$OUT/$1" 1280 720 || fail "shot $1"; }
wait_log(){ i=0; while [ $i -lt 90 ]; do grep -q "$2" "$1" 2>/dev/null && return 0; sleep 0.5; i=$((i+1)); done; fail "$3"; }
click_rel(){ xdotool mousemove $(($WX + $1)) $(($WY + $2)) click 1; sleep "${3:-1}"; }

check_geom(){ # $1 tag $2 mode exact|exact-large|bounded|bounded-large
  python3 - "$TMPDIR/photos.log" "$1" "$2" <<'PYEOF' || fail "geom $1"
import re,sys
mode=sys.argv[3]
rows=[]
for l in open(sys.argv[1],errors="replace"):
    if l.startswith("PHOTOS_LINES "):
        rows.append(dict((k,int(v)) for k,v in re.findall(r"(\w+)=(-?\d+)",l)))
assert rows,"no PHOTOS_LINES"
m=rows[-1]
keys=("w","back_w","title_x","title_max","count_x","count_max","zoom_x","zoom_max","status_x","status_max","tb_btn","tb_gap","tb_x0","minus_w","plus_x","plus_w","actual_x","actual_w","trash_x","trash_w")
got=tuple(m[k] for k in keys)
if mode=="exact":
    want=(980,90,120,405,537,159,244,88,340,482,36,8,710,44,68,44,120,110,830,134)
elif mode=="exact-large":
    want=(980,115,145,290,447,249,267,109,384,401,36,8,710,44,68,44,120,133,793,171)
elif mode=="bounded":
    want=(480,65,95,80,187,84,190,80,278,81,26,5,285,32,56,32,96,80,367,97)
else:
    want=(480,77,107,80,199,84,182,80,270,81,24,5,297,27,51,27,86,82,359,105)
assert got==want,(mode,got,want)
# No label under a neighbour; controls inside.
assert m["title_x"]+m["title_max"]+12<=m["count_x"],m
assert m["count_x"]+m["count_max"]+14<=m["tb_x0"],m
assert m["tb_x0"]+6*m["tb_btn"]+5*m["tb_gap"]==m["w"]-14,m
assert m["zoom_x"]+m["zoom_max"]+8<=m["status_x"],m
assert m["status_x"]+m["status_max"]+8<=m["trash_x"],m
assert m["trash_x"]+m["trash_w"]==m["w"]-16,m
print("GUI_PHOTOS_VIEWER_OK %s mode=%s w=%d title=%d count=%d status=%d tb_btn=%d trash_w=%d"%(sys.argv[2],mode,m["w"],m["title_max"],m["count_max"],m["status_max"],m["tb_btn"],m["trash_w"]))
PYEOF
}
run_case(){ # mode metrics tag shotset
  if [ "$2" = large ]; then printf 'font_size = 17.0\n' > "$CFG/metrics.toml"; else rm -f "$CFG/metrics.toml"; fi
  start_session "$1"
  : > "$TMPDIR/photos.log"
  MARKHOR_PHOTOS_GEOMETRY=150,40,980,540 markhor-photos >"$TMPDIR/photos.log" 2>&1 & APP_PID=$!
  wait_log "$TMPDIR/photos.log" "PHOTOS_READY photos=3" ready; sleep 1; win_xy
  # Real click on the grid cell into the viewer.
  click_rel 306 110 2; win_xy
  # Favourite at wide (710..746) sets the status.
  click_rel 728 30 1; win_xy
  grep -q "PHOTOS_FAVOURITE" "$TMPDIR/photos.log" || fail "wide favourite $3"
  case "$4" in a|b|d) shot "photos-$3.png";; esac
  if [ "$2" = large ]; then check_geom "photos-$3" exact-large; else check_geom "photos-$3" exact; fi
  xdotool windowsize "$WID" 480 540; sleep 1.5; win_xy
  if [ "$2" = large ]; then check_geom "photos-$3-narrow" bounded-large; else check_geom "photos-$3-narrow" bounded; fi
  case "$4" in b|c) shot "photos-$3-narrow.png";; esac
  # Real click on the narrow favourite icon.
  if [ "$2" = large ]; then click_rel 309 30 1; else click_rel 298 30 1; fi
  win_xy
  case "$4" in a) shot "photos-$3-narrow-favourite.png";; esac
  # Real click on narrow zoom + (bottom bar).
  if [ "$2" = large ]; then click_rel 64 511 1; else click_rel 72 511 1; fi
  win_xy
  case "$4" in c) shot "photos-$3-narrow-zoom.png";; esac
  # Real click on narrow Actual size.
  if [ "$2" = large ]; then click_rel 128 511 1; else click_rel 136 511 1; fi
  win_xy
  case "$4" in d) shot "photos-$3-narrow-actual.png";; esac
  if [ "$2" = large ]; then check_geom "photos-$3-actual" bounded-large; else check_geom "photos-$3-actual" bounded; fi
  # Real click on narrow Back returns to the grid.
  if [ "$2" = large ]; then click_rel 54 30 1; else click_rel 48 30 1; fi
  win_xy
  grep -q "PHOTOS_HEADER" "$TMPDIR/photos.log" || fail "back click $3"
  echo "GUI_PHOTOS_CLICKS_OK $3"
  kill_pid "$APP_PID"; APP_PID=""; sleep 1; stop_session
}
run_case light default light a
run_case light large light-large b
run_case dark large dark-large c
run_case dark default dark d
python3 - <<'PYEOF' || fail "screenshots missing/identical"
import glob,hashlib
files=sorted(glob.glob("docs/screenshots/v0.0.202/*.png"))
assert len(files)==8,files
hashes={hashlib.md5(open(f,"rb").read()).hexdigest() for f in files}
assert len(hashes)==8,"duplicate screenshots"
print("V202_SHOTS_OK",len(files))
PYEOF
python3 scripts/audit-broken-spaces.py "$OUT" || fail "broken spaces audit"
echo V202_PROOF_OK
