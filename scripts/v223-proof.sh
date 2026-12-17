#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# v223-proof.sh — content_edge_padding was documented
# in docs/CUSTOMISATION.md, shipped in every theme
# and already a Theme Editor slider in Settings, but
# consumed by no crate: dragging the slider or
# editing metrics.toml changed nothing. It now
# drives the Markhor Store content pane (all five sites
# hard-coded exactly that 20 px inset, so default
# rendering is exact). This proof runs the REAL
# markhor-store under Xvfb with a temp HOME:
# (1) default token: STORE_GEOM edge_pad=20 px=220
#     pw=740 at 980 wide (the old geometry exact);
# (2) rewriting metrics.toml live to 36 moves the
#     same running window to px=236 pw=708;
# (3) narrow 480 with the custom token still bounds
#     the pane inside w-36 (px=236 pw=208).
# Screenshots docs/screenshots/v0.0.223/.
# PID-scoped cleanup.
set -e
cd "$(dirname "$0")/.."
export PATH="$HOME/.cargo/bin:$PWD/target/apt-tools/root/usr/bin:$PATH"
export LD_LIBRARY_PATH="$PWD/target/apt-tools/root/usr/lib/x86_64-linux-gnu${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}"
export CARGO_BUILD_JOBS=2 LIBRARY_PATH="$PWD/tools/lib"
export TMPDIR="$PWD/target/tmp-build"; mkdir -p "$TMPDIR"
cargo build 2>/dev/null
cargo build -p markhor-x11 --example ovdump 2>/dev/null
export PATH="$PWD/target/debug:$PATH"
OUT=docs/screenshots/v0.0.223; mkdir -p "$OUT"; rm -f "$OUT"/*.png
. scripts/proof-common.sh
export HOME="$PWD/target/v223-home-$RUN_ID"
export TMPDIR="$PWD/target/v223-tmp-$RUN_ID"
rm -rf "$HOME" "$TMPDIR"
mkdir -p "$HOME/.config/markhor" "$HOME/.cache/markhor" "$HOME/Desktop" "$HOME/Documents" "$HOME/Downloads" "$HOME/Pictures" "$HOME/Music" "$HOME/Videos" "$HOME/.local/share/markhor" "$HOME/.local/share/applications" "$TMPDIR"
printf 'comp_mode = "on"\n' > "$HOME/.config/markhor/wm.toml"
printf 'dnd = true\n' > "$HOME/.config/markhor/notify.toml"
printf 'mode = "light"\n' > "$HOME/.config/markhor/theme.toml"
export XDG_RUNTIME_DIR="$TMPDIR/run"; mkdir -p "$XDG_RUNTIME_DIR"; chmod 700 "$XDG_RUNTIME_DIR"
export SDL_AUDIODRIVER=dummy
CFG="$HOME/.config/markhor"
fail(){ echo "V223_FAIL $1"; tail -20 "$TMPDIR/store.log" 2>/dev/null||true; exit 1; }
kill_pid(){ [ -n "${1:-}" ] && kill "$1" 2>/dev/null || true; }
cleanup(){ kill_pid "${APP_PID:-}"; if [ -n "${SES_PID:-}" ]; then for c in $(pgrep -P "$SES_PID" 2>/dev/null||true); do kill_pid "$c"; done; kill_pid "$SES_PID"; fi; sleep 1; kill_pid "${DBUS_PID:-}"; kill_pid "${_XV:-}"; rm -rf "$LOCKDIR" "$HOME" "$TMPDIR" 2>/dev/null||true; }
trap cleanup EXIT
Xvfb $DISP -screen 0 1280x720x24 >/dev/null 2>&1 & _XV=$!; sleep 1; export DISPLAY=$DISP
eval "$(dbus-daemon --session --fork --print-address=1 --print-pid=1 | awk 'NR==1{print "DBUS_SESSION_BUS_ADDRESS="$1} NR==2{print "DBUS_PID="$1}')"
export DBUS_SESSION_BUS_ADDRESS
markhor-session >"$TMPDIR/session.log" 2>&1 & SES_PID=$!
i=0; while [ $i -lt 60 ]; do grep -q SESSION_STARTED "$TMPDIR/session.log" 2>/dev/null && break; sleep 0.5; i=$((i+1)); done
grep -q SESSION_STARTED "$TMPDIR/session.log" || fail session
sleep 2
win_xy(){ i=0; WID=""; while [ $i -lt 20 ]; do WID=$(xdotool search --class markhor-store | head -1); [ -n "$WID" ] && break; sleep 0.5; i=$((i+1)); done; [ -n "$WID" ] || fail "no window"; WX=$(xwininfo -id "$WID"|awk '/Absolute upper-left X/{print $4}'); WY=$(xwininfo -id "$WID"|awk '/Absolute upper-left Y/{print $4}'); WW=$(xwininfo -id "$WID"|awk '/Width:/{print $2}'); echo "WIN $WX $WY $WW"; }
shot(){ sh scripts/ov-capture.sh "$OUT/$1" 1280 720 || fail "shot $1"; }
wait_log(){ i=0; while [ $i -lt 90 ]; do grep -q "$2" "$1" 2>/dev/null && return 0; sleep 0.5; i=$((i+1)); done; fail "$3"; }
check_geom(){ # $1 tag $2 mode default|custom|custom-narrow
  python3 - "$TMPDIR/store.log" "$1" "$2" <<'PYEOF' || fail "geom $1"
import re,sys
mode=sys.argv[3]
rows=[]
for l in open(sys.argv[1],errors="replace"):
    if l.startswith("STORE_GEOM kind=browse "):
        rows.append(dict((k,int(v)) for k,v in re.findall(r"(\w+)=(-?\d+)",l)))
assert rows,"no STORE_GEOM browse"
m=rows[-1]
if mode=="default":
    assert (m["edge_pad"],m["win_w"],m["px"],m["pw"])==(20,980,220,740),m
elif mode=="custom":
    assert (m["edge_pad"],m["win_w"],m["px"],m["pw"])==(36,980,236,708),m
else:
    assert (m["edge_pad"],m["win_w"],m["px"],m["pw"])==(36,480,236,208),m
assert m["px"]+m["pw"]==m["win_w"]-m["edge_pad"],m
assert m["search_w"]>0 and m["refresh_x"]+m["refresh_w"]<=m["px"]+m["pw"],m
print("GUI_STORE_EDGE_PAD_OK %s mode=%s edge_pad=%d win_w=%d px=%d pw=%d search_w=%d"%(sys.argv[2],mode,m["edge_pad"],m["win_w"],m["px"],m["pw"],m["search_w"]))
PYEOF
}
: > "$TMPDIR/store.log"
MARKHOR_STORE_GEOMETRY=150,40,980,620 markhor-store >"$TMPDIR/store.log" 2>&1 & APP_PID=$!
wait_log "$TMPDIR/store.log" "STORE_READY" ready; sleep 1; win_xy
check_geom default default
shot "store-edge-pad-default.png"
echo "V223_CASE1_OK default edge_pad=20 px=220 pw=740 exact"

# Live rewrite: same running window must move.
sleep 1
printf 'content_edge_padding = 36\n' > "$CFG/metrics.toml"
wait_log "$TMPDIR/store.log" "edge_pad=36" "live reload"
sleep 1; win_xy
kill -0 "$APP_PID" 2>/dev/null || fail "store died on live rewrite"
check_geom custom custom
shot "store-edge-pad-custom.png"
echo "V223_CASE2_OK live edge_pad=36 px=236 pw=708"

xdotool windowsize "$WID" 480 620; sleep 1.5; win_xy
check_geom custom-narrow custom-narrow
shot "store-edge-pad-custom-narrow.png"
echo "V223_CASE3_OK narrow bounded inside w-36"

kill_pid "$APP_PID"; APP_PID=""; sleep 1
python3 - <<'PYEOF' || fail "screenshots missing/identical"
import hashlib,glob
files=sorted(glob.glob("docs/screenshots/v0.0.223/*.png"))
assert len(files)==3,files
hashes=[hashlib.md5(open(f,"rb").read()).hexdigest() for f in files]
assert len(set(hashes))==3,hashes
print("V223_SHOTS_OK",files)
PYEOF
echo "V223_PROOF_OK cases=3"
