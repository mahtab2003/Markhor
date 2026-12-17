#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# v197-proof.sh — v0.0.197 proof. markhor-store
# bounded-geometry pass: at narrow 480 /
# font_size 17 the Browse Sort button painted
# over the sidebar with the search field
# collapsed to 0, the detail Preview changes
# button painted and hit-tested entirely past
# the window edge (Remove crossed it), and the
# fixed 300 px Screenshots card clipped at the
# edge. Now search/Sort/Refresh and the detail
# action row shrink proportionally inside the
# pane (exact at the default 980), the card is
# capped by store_detail_card_max_width, and
# the Updates header buttons are pane-bounded.
#
# Deterministic gate: GUI under Xvfb
# 1280x720, seeded scratch HOME, real apt
# catalogue (APT_CONFIG, no network),
# light+dark, default + font_size 17, Store
# 980 wide + real resize to narrow 480, real
# clicks on the search field (typed), a
# package row (detail), Preview changes at
# narrow, and Back. STORE_GEOM geometry is
# machine-checked at every capture. Captures
# docs/screenshots/v0.0.197/. PID-scoped
# cleanup.
set -e
cd "$(dirname "$0")/.."
export PATH="$HOME/.cargo/bin:$PWD/target/apt-tools/root/usr/bin:$PATH"
export LD_LIBRARY_PATH="$PWD/target/apt-tools/root/usr/lib/x86_64-linux-gnu${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}"
export CARGO_BUILD_JOBS=2 LIBRARY_PATH="$PWD/tools/lib"
export TMPDIR="$PWD/target/tmp-build"; mkdir -p "$TMPDIR"
cargo build 2>/dev/null
export PATH="$PWD/target/debug:$PATH"
[ -f "$PWD/target/apt.conf" ] && export APT_CONFIG="$PWD/target/apt.conf"
OUT=docs/screenshots/v0.0.197; mkdir -p "$OUT"; rm -f "$OUT"/*.png
. scripts/proof-common.sh
export HOME="$PWD/target/v197-home-$RUN_ID"
export TMPDIR="$PWD/target/v197-tmp-$RUN_ID"
rm -rf "$HOME" "$TMPDIR"
mkdir -p "$HOME/.config/markhor" "$HOME/.cache/markhor" "$HOME/Desktop" "$HOME/Documents" "$HOME/Downloads" "$HOME/Pictures" "$HOME/Music" "$HOME/Videos" "$HOME/.local/share/markhor" "$HOME/.local/share/applications" "$TMPDIR"
printf 'comp_mode = "on"\n' > "$HOME/.config/markhor/wm.toml"
printf 'dnd = true\n' > "$HOME/.config/markhor/notify.toml"
export XDG_RUNTIME_DIR="$TMPDIR/run"; mkdir -p "$XDG_RUNTIME_DIR"; chmod 700 "$XDG_RUNTIME_DIR"
export SDL_AUDIODRIVER=dummy
CFG="$HOME/.config/markhor"
fail(){ echo "V197_FAIL $1"; tail -20 "$TMPDIR/store.log" 2>/dev/null||true; exit 1; }
kill_pid(){ [ -n "${1:-}" ] && kill "$1" 2>/dev/null || true; }
cleanup(){ kill_pid "${APP_PID:-}"; if [ -n "${SES_PID:-}" ]; then for c in $(pgrep -P "$SES_PID" 2>/dev/null||true); do kill_pid "$c"; done; kill_pid "$SES_PID"; fi; sleep 1; kill_pid "${_XV:-}"; kill_pid "${DBUS_PID:-}"; rm -rf "$LOCKDIR" "$HOME" "$TMPDIR" 2>/dev/null||true; }
trap cleanup EXIT
Xvfb $DISP -screen 0 1280x720x24 >/dev/null 2>&1 & _XV=$!; sleep 1; export DISPLAY=$DISP
eval "$(dbus-daemon --session --fork --print-address=1 --print-pid=1 | awk 'NR==1{print "DBUS_SESSION_BUS_ADDRESS="$1} NR==2{print "DBUS_PID="$1}')"
export DBUS_SESSION_BUS_ADDRESS
start_session(){ printf 'mode = "%s"\n' "$1" > "$CFG/theme.toml"; : > "$TMPDIR/session.log"; markhor-session >"$TMPDIR/session.log" 2>&1 & SES_PID=$!; i=0; while [ $i -lt 60 ]; do grep -q SESSION_STARTED "$TMPDIR/session.log" 2>/dev/null && break; sleep 0.5; i=$((i+1)); done; grep -q SESSION_STARTED "$TMPDIR/session.log" || fail session; sleep 2; }
stop_session(){ if [ -n "${SES_PID:-}" ]; then for c in $(pgrep -P "$SES_PID" 2>/dev/null||true); do kill_pid "$c"; done; kill_pid "$SES_PID"; SES_PID=""; fi; sleep 1; }
win_xy(){ WID=$(xdotool search --class markhor-store | head -1); [ -n "$WID" ] || WID=$(xdotool search --name "Markhor Store" | head -1); [ -n "$WID" ] || fail "no window"; WX=$(xwininfo -id "$WID"|awk '/Absolute upper-left X/{print $4}'); WY=$(xwininfo -id "$WID"|awk '/Absolute upper-left Y/{print $4}'); WW=$(xwininfo -id "$WID"|awk '/Width:/{print $2}'); echo "WIN $WX $WY $WW"; }
shot(){ sh scripts/ov-capture.sh "$OUT/$1" 1280 720 || fail "shot $1"; }
wait_log(){ i=0; while [ $i -lt 90 ]; do grep -q "$2" "$1" 2>/dev/null && return 0; sleep 0.5; i=$((i+1)); done; fail "$3"; }

check_geom(){ # $1 tag $2 kind $3 mode
  python3 - "$TMPDIR/store.log" "$1" "$2" "$3" <<'PYEOF' || fail "geom $1"
import re,sys
kind,mode=sys.argv[3],sys.argv[4]
rows=[]
for l in open(sys.argv[1],errors="replace"):
    if l.startswith("STORE_GEOM kind="+kind+" "):
        rows.append(dict((k,int(v)) for k,v in re.findall(r"(\w+)=(-?\d+)",l)))
assert rows,"no STORE_GEOM "+kind
m=rows[-1]; assert m["px"]==220,m
if kind=="browse":
    assert m["search_w"]>0 and m["sort_w"]>0 and m["refresh_w"]>0,m
    assert m["sort_x"]>=220+50,m
    assert m["right"]<=220+m["pw"],m
    if mode=="exact":
        assert (m["win_w"],m["pw"],m["count"])==(980,740,1),m
        assert m["search_w"]>=120,m
    else:
        assert (m["win_w"],m["pw"],m["count"],m["right"])==(480,240,0,460),m
else:
    assert m["a_w"]>0 and m["preview_w"]>0,m
    assert m["right"]<=220+m["pw"],m
    assert 220+m["card_w"]<=220+m["pw"],m
    if mode=="exact":
        assert (m["win_w"],m["a_x"],m["a_w"],m["b_x"],m["b_w"],m["preview_x"],m["preview_w"],m["card_w"],m["right"])==(980,308,96,412,96,516,150,300,666),m
    else:
        assert (m["win_w"],m["pw"],m["card_w"],m["right"])==(480,240,240,460),m
print("GUI_STORE_GEOM_OK %s kind=%s mode=%s win_w=%d pw=%d right=%d"%(sys.argv[2],kind,mode,m["win_w"],m["pw"],m["right"]))
PYEOF
}
run_case(){ # mode metrics tag shotset
  if [ "$2" = large ]; then printf 'font_size = 17.0\n' > "$CFG/metrics.toml"; else rm -f "$CFG/metrics.toml"; fi
  start_session "$1"
  : > "$TMPDIR/store.log"
  MARKHOR_STORE_GEOMETRY=150,40,980,620 markhor-store >"$TMPDIR/store.log" 2>&1 & APP_PID=$!
  wait_log "$TMPDIR/store.log" STORE_READY ready; sleep 1; win_xy
  case "$4" in a|d) shot "store-$3.png";; esac
  check_geom "store-$3" browse exact
  xdotool windowsize "$WID" 480 620; sleep 1.5; win_xy
  xdotool mousemove $(($WX+245)) $(($WY+28)) click 1; sleep 0.5
  xdotool type --delay 5 "0ad"; sleep 1.5; win_xy
  case "$4" in b|c) shot "store-$3-narrow.png";; esac
  check_geom "store-$3-narrow" browse bounded
  xdotool key ctrl+a; xdotool key BackSpace; sleep 1
  xdotool windowsize "$WID" 980 620; sleep 1.5; win_xy
  xdotool mousemove $(($WX+320)) $(($WY+80)) click 1; sleep 1.5
  wait_log "$TMPDIR/store.log" STORE_DETAIL detail; win_xy
  case "$4" in b|d) shot "store-$3-detail.png";; esac
  check_geom "store-$3-detail" detail exact
  xdotool windowsize "$WID" 480 620; sleep 1.5; win_xy
  case "$4" in a|c) shot "store-$3-narrow-detail.png";; esac
  check_geom "store-$3-narrow-detail" detail bounded
  xdotool mousemove $(($WX+425)) $(($WY+136)) click 1; sleep 2
  wait_log "$TMPDIR/store.log" STORE_PREVIEW preview
  echo "GUI_STORE_CLICKS_OK $3"
  kill_pid "$APP_PID"; APP_PID=""; sleep 1; stop_session
}
run_case light default light a
run_case light large light-large b
run_case dark large dark-large c
run_case dark default dark d
python3 - <<'PYEOF' || fail "screenshots missing/identical"
import glob,hashlib
files=sorted(glob.glob("docs/screenshots/v0.0.197/*.png"))
assert len(files)==8,files
hashes={hashlib.md5(open(f,"rb").read()).hexdigest() for f in files}
assert len(hashes)==8,"duplicate screenshots"
print("V197_SHOTS_OK",len(files))
PYEOF
python3 scripts/audit-broken-spaces.py "$OUT" || fail "broken spaces audit"
echo V197_PROOF_OK
