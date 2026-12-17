#!/bin/sh
# v215-proof.sh — remaining card-padding surfaces: panel bar/menu
# bubble, Moonlight bubble/header, Settings h24 controls. Real
# clicks/keys (logo menu + hover, ctrl+space + typed query,
# Settings appearance), light/dark x default/font17, comp-off.
# PID-scoped cleanup.
set -e
cd "$(dirname "$0")/.."
export PATH="$HOME/.cargo/bin:$PWD/target/apt-tools/root/usr/bin:$PATH"
export LD_LIBRARY_PATH="$PWD/target/apt-tools/root/usr/lib/x86_64-linux-gnu${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}"
export CARGO_BUILD_JOBS=2 LIBRARY_PATH="$PWD/tools/lib"
export TMPDIR="$PWD/target/tmp-build"; mkdir -p "$TMPDIR"
cargo build 2>/dev/null
cargo build --examples 2>/dev/null
export PATH="$PWD/target/debug:$PATH"
OUT=docs/screenshots/v0.0.215; mkdir -p "$OUT"; rm -f "$OUT"/*.png
. scripts/proof-common.sh
export HOME="$PWD/target/v215-home-$RUN_ID"
export TMPDIR="$PWD/target/v215-tmp-$RUN_ID"
rm -rf "$HOME" "$TMPDIR"
mkdir -p "$HOME/.config/markhor" "$HOME/.cache/markhor" "$HOME/.local/share/applications" "$TMPDIR/run" "$HOME/Desktop" "$HOME/Documents" "$HOME/Downloads" "$HOME/Pictures" "$HOME/Music"
cp assets/applications/*.desktop "$HOME/.local/share/applications/" 2>/dev/null || true
printf 'dnd = true\n' > "$HOME/.config/markhor/notify.toml"
printf 'comp_mode = "off"\n' > "$HOME/.config/markhor/wm.toml"
export XDG_RUNTIME_DIR="$TMPDIR/run"; chmod 700 "$XDG_RUNTIME_DIR"
export SDL_AUDIODRIVER=dummy
CFG="$HOME/.config/markhor"
fail(){ echo "V215_FAIL: $1"; tail -30 "$TMPDIR/session.log" 2>/dev/null||true; exit 1; }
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
start_session(){ # mode font
  printf 'mode = "%s"\n' "$1" > "$CFG/theme.toml"
  if [ "$2" = font17 ]; then printf 'font_size = 17.0\n' > "$CFG/metrics.toml"; else rm -f "$CFG/metrics.toml"; fi
  printf 'icon_size = 54\nmagnification = true\nautohide = false\n' > "$CFG/dock.toml"
  : > "$TMPDIR/session.log"
  markhor-session >"$TMPDIR/session.log" 2>&1 & SES_PID=$!; PIDS="$PIDS $SES_PID"
  i=0; while [ $i -lt 60 ]; do grep -q SESSION_STARTED "$TMPDIR/session.log" 2>/dev/null && break; sleep 0.5; i=$((i+1)); done
  grep -q SESSION_STARTED "$TMPDIR/session.log" || fail "session $1 $2"
  sleep 2
}
stop_session(){ for c in $(pgrep -P "$SES_PID" 2>/dev/null||true); do kill "$c" 2>/dev/null||true; done; kill "$SES_PID" 2>/dev/null||true; sleep 1; }

for mode in dark light; do
 for font in default font17; do
  tag="$mode-$font"
  start_session $mode $font
  # Panel: open Markhor logo menu (x=16..50), hover first item.
  xdotool mousemove 33 14 click 1; sleep 1
  xdotool mousemove 90 48; sleep 1
  shot panel-menu-$tag.png
  xdotool key Escape; sleep 0.5
  xdotool mousemove 640 400 click 1; sleep 0.5
  # Moonlight via ctrl+space, type query for result rows.
  xdotool key ctrl+space; sleep 1.5
  xdotool type --delay 60 "se"; sleep 1.5
  shot spotlight-$tag.png
  xdotool key Escape; sleep 0.5
  # Settings appearance page (segmented h24 buttons).
  markhor-settings --page appearance >"$TMPDIR/settings.log" 2>&1 & SET_PID=$!; PIDS="$PIDS $SET_PID"
  sleep 2; shot settings-$tag.png
  kill "$SET_PID" 2>/dev/null||true; sleep 0.5
  stop_session
 done
done
python3 scripts/audit-card-padding.py || fail "card padding audit"
echo "V215_PROOF_OK shots=$(ls $OUT/*.png | wc -l)"
