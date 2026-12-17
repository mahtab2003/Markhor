#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# v205-proof.sh — v0.0.205 proof. Calculator
# scientific pad third column at narrow 480:
# the fixed sx=356 pad (cols 356/420/484, keys
# 58) put the whole third column (tan, tan-1,
# sqrt, 10^x, x!, Deg, x=484..542) off-window.
# Now calc_geom shrinks both pads
# proportionally below the full-size width 558
# (calculator_pad_width /
# calculator_scientific_width tokens): at 480
# pad=270 keys 50, scientific sx=308 keys 48,
# third column 416..464 flush at the right
# margin; wide 920 exact (pad 320, sx 356,
# keys 60/58, hx 560).
#
# Deterministic gate: GUI under Xvfb
# 1280x720, seeded scratch HOME (scientific
# on, history), light+dark, default +
# font_size 17, Calculator 920 wide + real
# resize to narrow 480, real narrow clicks on
# the previously off-window tan, sqrt and Deg
# keys (centres from the logged CALC_GEOM).
# CALC_GEOM is machine-checked at every
# capture; Deg click evidence is deg=false in
# the on-disk calculator.toml. Captures
# docs/screenshots/v0.0.205/. PID-scoped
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
OUT=docs/screenshots/v0.0.205; mkdir -p "$OUT"; rm -f "$OUT"/*.png
. scripts/proof-common.sh
export HOME="$PWD/target/v205-home-$RUN_ID"
export TMPDIR="$PWD/target/v205-tmp-$RUN_ID"
rm -rf "$HOME" "$TMPDIR"
mkdir -p "$HOME/.config/markhor" "$HOME/.cache/markhor" "$HOME/Desktop" "$HOME/Documents" "$HOME/Downloads" "$HOME/Pictures" "$HOME/Music" "$HOME/Videos" "$HOME/.local/share/applications" "$TMPDIR"
printf 'comp_mode = "on"\n' > "$HOME/.config/markhor/wm.toml"
printf 'dnd = true\n' > "$HOME/.config/markhor/notify.toml"
export XDG_RUNTIME_DIR="$TMPDIR/run"; mkdir -p "$XDG_RUNTIME_DIR"; chmod 700 "$XDG_RUNTIME_DIR"
export SDL_AUDIODRIVER=dummy
CFG="$HOME/.config/markhor"
fail(){ echo "V205_FAIL $1"; tail -20 "$TMPDIR/calc.log" 2>/dev/null||true; exit 1; }
kill_pid(){ [ -n "${1:-}" ] && kill "$1" 2>/dev/null || true; }
cleanup(){ kill_pid "${APP_PID:-}"; if [ -n "${SES_PID:-}" ]; then for c in $(pgrep -P "$SES_PID" 2>/dev/null||true); do kill_pid "$c"; done; kill_pid "$SES_PID"; fi; sleep 1; kill_pid "${_XV:-}"; kill_pid "${DBUS_PID:-}"; rm -rf "$LOCKDIR" "$HOME" "$TMPDIR" 2>/dev/null||true; }
trap cleanup EXIT
Xvfb $DISP -screen 0 1280x720x24 >/dev/null 2>&1 & _XV=$!; sleep 1; export DISPLAY=$DISP
eval "$(dbus-daemon --session --fork --print-address=1 --print-pid=1 | awk 'NR==1{print "DBUS_SESSION_BUS_ADDRESS="$1} NR==2{print "DBUS_PID="$1}')"
export DBUS_SESSION_BUS_ADDRESS
start_session(){ printf 'mode = "%s"\n' "$1" > "$CFG/theme.toml"; : > "$TMPDIR/session.log"; markhor-session >"$TMPDIR/session.log" 2>&1 & SES_PID=$!; i=0; while [ $i -lt 60 ]; do grep -q SESSION_STARTED "$TMPDIR/session.log" 2>/dev/null && break; sleep 0.5; i=$((i+1)); done; grep -q SESSION_STARTED "$TMPDIR/session.log" || fail session; sleep 2; }
stop_session(){ if [ -n "${SES_PID:-}" ]; then for c in $(pgrep -P "$SES_PID" 2>/dev/null||true); do kill_pid "$c"; done; kill_pid "$SES_PID"; SES_PID=""; fi; sleep 1; }
win_xy(){ i=0; WID=""; while [ $i -lt 20 ]; do WID=$(xdotool search --class markhor-calculator | head -1); [ -n "$WID" ] && break; sleep 0.5; i=$((i+1)); done; [ -n "$WID" ] || fail "no window"; WX=$(xwininfo -id "$WID"|awk '/Absolute upper-left X/{print $4}'); WY=$(xwininfo -id "$WID"|awk '/Absolute upper-left Y/{print $4}'); WW=$(xwininfo -id "$WID"|awk '/Width:/{print $2}'); echo "WIN $WX $WY $WW"; }
shot(){ sh scripts/ov-capture.sh "$OUT/$1" 1280 720 || fail "shot $1"; }
wait_log(){ i=0; while [ $i -lt 90 ]; do grep -q "$2" "$1" 2>/dev/null && return 0; sleep 0.5; i=$((i+1)); done; fail "$3"; }
click_rel(){ xdotool mousemove $(($WX + $1)) $(($WY + $2)) click 1; sleep "${3:-1}"; }
# Centre of scientific key col $1 row $2 from
# the last logged CALC_GEOM bounded geometry.
centre(){ python3 - "$TMPDIR/calc.log" "$1" "$2" <<'PYEOF'
import re,sys
rows=[]
for l in open(sys.argv[1],errors="replace"):
    if l.startswith("CALC_GEOM "):
        d=dict(re.findall(r"(\w+)=([-\w]+)",l)); rows.append(d)
m=rows[-1]; sx,k=int(m["sx"]),int(m["sci_key"])
print(sx+int(sys.argv[2])*(k+6)+k//2, 48+int(sys.argv[3])*56+24)
PYEOF
}
check_geom(){ # $1 tag $2 mode exact|bounded
  python3 - "$TMPDIR/calc.log" "$1" "$2" <<'PYEOF' || fail "geom $1"
import re,sys
mode=sys.argv[3]
rows=[]
for l in open(sys.argv[1],errors="replace"):
    if l.startswith("CALC_GEOM "):
        d=dict(re.findall(r"(\w+)=([-\w]+)",l)); rows.append(d)
assert rows,"no CALC_GEOM"
m=rows[-1]
w,pad,key,sx,sk,end,hx=(int(m[k]) for k in
    ("w","pad","key","sx","sci_key","sci_end","hx"))
assert m["sci"]=="true",m
if mode=="exact":
    assert (w,pad,key,sx,sk,end,hx)==(920,320,60,356,58,542,560),m
else:
    assert (w,pad,key,sx,sk,end)==(480,270,50,308,48,464),m
# No overlap, third column inside the window,
# every key a real hit width.
assert sx>=16+pad and end<=w-16,m
assert sx+2*(sk+6)+sk==end and key>=20 and sk>=20,m
print("GUI_CALC_GEOM_OK %s mode=%s w=%d pad=%d key=%d sx=%d sci_key=%d sci_end=%d hx=%d"
      %(sys.argv[2],mode,w,pad,key,sx,sk,end,hx))
PYEOF
}
seed(){ printf 'history = ["12+3 = 15", "sqrt(144) = 12"]\nmemory = 0.0\nscientific = true\ndeg = true\nconvert_mode = false\n' > "$CFG/calculator.toml"; }
run_case(){ # mode metrics tag shotset
  TAG=$3; SHOTSET=$4
  if [ "$2" = large ]; then printf 'font_size = 17.0\n' > "$CFG/metrics.toml"; else rm -f "$CFG/metrics.toml"; fi
  seed
  start_session "$1"
  : > "$TMPDIR/calc.log"
  MARKHOR_CALCULATOR_GEOMETRY=150,40,920,560 markhor-calculator >"$TMPDIR/calc.log" 2>&1 & APP_PID=$!
  wait_log "$TMPDIR/calc.log" "CALCULATOR_READY" ready; sleep 1; win_xy
  case "$SHOTSET" in a|b|d) shot "calc-$TAG.png";; esac
  check_geom "calc-$TAG" exact
  xdotool windowsize "$WID" 480 560; sleep 1.5; win_xy
  check_geom "calc-$TAG-narrow" bounded
  case "$SHOTSET" in b|c) shot "calc-$TAG-narrow.png";; esac
  # Real narrow clicks on previously
  # off-window third-column keys: tan (row 0),
  # sqrt (row 2), Deg (row 5).
  set -- $(centre 2 0); click_rel "$1" "$2" 1; win_xy
  case "$SHOTSET" in a) shot "calc-$TAG-narrow-tan.png";; esac
  set -- $(centre 2 2); click_rel "$1" "$2" 1; win_xy
  set -- $(centre 2 5); click_rel "$1" "$2" 1; win_xy
  grep -q '^deg = false' "$CFG/calculator.toml" || fail "deg click $TAG"
  case "$SHOTSET" in d) shot "calc-$TAG-narrow-deg.png";; esac
  case "$SHOTSET" in c) shot "calc-$TAG-narrow-clicks.png";; esac
  echo "GUI_CALC_CLICKS_OK $TAG"
  kill_pid "$APP_PID"; APP_PID=""; sleep 1; stop_session
}
run_case light default light a
run_case light large light-large b
run_case dark large dark-large c
run_case dark default dark d
python3 - <<'PYEOF' || fail "screenshots missing/identical"
import glob,hashlib
files=sorted(glob.glob("docs/screenshots/v0.0.205/*.png"))
assert len(files)==8,files
hashes={hashlib.md5(open(f,"rb").read()).hexdigest() for f in files}
assert len(hashes)==8,"duplicate screenshots"
print("V205_SHOTS_OK",len(files))
PYEOF
python3 scripts/audit-broken-spaces.py "$OUT" || fail "broken spaces audit"
echo V205_PROOF_OK
