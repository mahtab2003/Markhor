#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# v014-stage3-proof.sh — comp-ON Dock black-slab regression.
# Reproduces the exact stage-2 path: comp-off session, then a
# comp-on session in the SAME X server (stale root properties
# included). Asserts Dock window depth and that the bottom of
# the screen has no opaque black halo in either mode.
set -e
cd "$(dirname "$0")/.."
export PATH="$HOME/.cargo/bin:$PWD/target/apt-tools/root/usr/bin:$PATH"
export LD_LIBRARY_PATH="$PWD/target/apt-tools/root/usr/lib/x86_64-linux-gnu${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}"
export CARGO_BUILD_JOBS=2 LIBRARY_PATH="$PWD/tools/lib"
export TMPDIR="$PWD/target/tmp-build"; mkdir -p "$TMPDIR"
[ -n "${V014_SKIP_BUILD:-}" ] || { cargo build 2>/dev/null; cargo build --examples 2>/dev/null; }
export PATH="$PWD/target/${V014_PROFILE:-debug}:$PATH"
OUT="${V014_OUT:-docs/screenshots/v0.1.4}"; mkdir -p "$OUT"
. scripts/proof-common.sh
PROOF_HOME="$PWD/target/v014s3-home-$RUN_ID"; PROOF_TMP="$PWD/target/v014s3-tmp-$RUN_ID"
safe_rm() { case "$1" in "$PWD"/target/v014s3-home-*|"$PWD"/target/v014s3-tmp-*) rm -rf "$1";; *) echo "V014S3_FAIL refusing $1"; exit 1;; esac; }
export HOME="$PROOF_HOME" TMPDIR="$PROOF_TMP"
mkdir -p "$PROOF_HOME/.config/markhor" "$PROOF_HOME/Desktop" "$PROOF_HOME/Documents" \
  "$PROOF_HOME/Downloads" "$PROOF_HOME/Pictures" "$PROOF_HOME/.local/share/applications" "$PROOF_TMP/run"
cp assets/applications/*.desktop "$PROOF_HOME/.local/share/applications/" 2>/dev/null || true
cat > "$PROOF_HOME/.config/markhor/dock.toml" <<'EOF'
pinned = ["files", "launchpad", "markhor-notes", "markhor-calendar", "markhor-weather", "markhor-photos", "markhor-music", "markhor-store", "terminal", "settings"]
magnification = true
show_recents = false
EOF
export XDG_RUNTIME_DIR="$PROOF_TMP/run"; chmod 700 "$XDG_RUNTIME_DIR"
export SDL_AUDIODRIVER=dummy
CFG="$PROOF_HOME/.config/markhor"; SW=1280; SH=720; SES_PID=""
fail() { echo "V014S3_FAIL: $1"; V014_KEEP=1; exit 1; }
kill_pid() { [ -n "${1:-}" ] && kill "$1" 2>/dev/null || true; }
stop_session() {
  if [ -n "$SES_PID" ]; then
    for c in $(pgrep -P "$SES_PID" 2>/dev/null || true); do kill_pid "$c"; done
    kill_pid "$SES_PID"; SES_PID=""; sleep 2
  fi
}
cleanup() { kill_pid "${KEEP_PID:-}"; stop_session; kill_pid "${_XV:-}"; kill_pid "${DBUS_PID:-}"; rm -rf "$LOCKDIR" 2>/dev/null || true
  if [ -z "${V014_KEEP:-}" ]; then safe_rm "$PROOF_HOME"; safe_rm "$PROOF_TMP"; else echo "V014_KEEP $PROOF_TMP $PROOF_HOME"; fi; }
trap cleanup EXIT
Xvfb $DISP -screen 0 1280x720x24 >/dev/null 2>&1 & _XV=$!; sleep 1; export DISPLAY=$DISP
eval "$(dbus-daemon --session --fork --print-address=1 --print-pid=1 | awk 'NR==1{print "DBUS_SESSION_BUS_ADDRESS="$1} NR==2{print "DBUS_PID="$1}')"
export DBUS_SESSION_BUS_ADDRESS
shot() {
  ROOT_ID=$(xwininfo -root | awk '/Window id:/ {print $4}')
  OV_ID="$ROOT_ID" OV_W=$SW OV_H=$SH OV_OUT="$PROOF_TMP/root.rgb" target/debug/examples/ovdump >/dev/null 2>&1 || fail "capture $1"
  python3 -c "
from PIL import Image
d=open('$PROOF_TMP/root.rgb','rb').read(); assert len(d)==$SW*$SH*4, len(d)
Image.frombytes('RGB',($SW,$SH),d,'raw','BGRX').save('$OUT/$1')" || fail "capture $1"
  echo "SHOT $1"
}
dock_info() {
  W=$(xdotool search --name '^markhor-dock$' | head -1)
  [ -n "$W" ] || fail "no dock window"
  xwininfo -id "$W" | awk -v w="$W" '/Depth:|Width:|Height:|Absolute upper-left X:|Absolute upper-left Y:/ {printf "%s ", $0} END {print "win=" w}'
  xwininfo -id "$W" | awk '/Depth:/ {print $2}' > "$PROOF_TMP/depth"
}
check() { # file label expected_depth
  python3 - "$OUT/$1" "$2" <<'PYEOF' || fail "black halo $2"
import sys
from PIL import Image
im = Image.open(sys.argv[1]).convert("RGB")
# Bottom band where the Dock lives. A clean Dock has only the
# Terminal icon / dots near-black (~1-2k px); the opaque halo
# slab measured ~30k pure-black px. Wallpaper here is light.
crop = im.crop((150, 560, 1130, 720))
px = list(crop.getdata())
black = sum(1 for p in px if max(p) < 12)
print(f"DOCK_BLACK {sys.argv[2]} near_black_px={black}")
assert black < 5000, black
PYEOF
  D=$(cat "$PROOF_TMP/depth"); echo "DOCK_DEPTH $2 depth=$D expected=$3"
  [ "$D" = "$3" ] || fail "dock depth $2 $D != $3"
}
printf 'mode = "light"\n' > "$CFG/theme.toml"
printf 'comp_mode = "off"\n' > "$CFG/wm.toml"
markhor-session >"$PROOF_TMP/session-off.log" 2>&1 & SES_PID=$!
sleep 6; dock_info; shot dock-compoff-clean.png; check dock-compoff-clean.png comp-off 24
# Same X server, compositor on — the stage-2 flag path. An X
# client stays connected across the restart (stage 2 still had
# apps open), so the server does NOT reset and root properties
# from the comp-off session survive.
python3 -c "
import ctypes,time,os
x=ctypes.CDLL('libX11.so.6'); d=x.XOpenDisplay(os.environ['DISPLAY'].encode()); assert d
time.sleep(600)" & KEEP_PID=$!
echo "PROP_BEFORE_STOP $(xprop -root _MARKHOR_COMPOSITOR 2>&1) keeper=$KEEP_PID alive=$(kill -0 $KEEP_PID 2>/dev/null && echo yes || echo no)"
stop_session
echo "KEEPER_AFTER alive=$(kill -0 $KEEP_PID 2>/dev/null && echo yes || echo no)"
# Deterministic stale state (supervisor respawn timing made
# the leftover racy): exactly what the comp-off WM published.
xprop -root -f _MARKHOR_COMPOSITOR 32c -set _MARKHOR_COMPOSITOR 0
xprop -root -f _MARKHOR_COMP_OFF 32c -set _MARKHOR_COMP_OFF 1
echo "STALE_PROP $(xprop -root _MARKHOR_COMPOSITOR 2>/dev/null || true)"
printf 'comp_mode = "on"\n' > "$CFG/wm.toml"
markhor-session >"$PROOF_TMP/session-on.log" 2>&1 & SES_PID=$!
sleep 7; dock_info; shot dock-compon-clean.png; check dock-compon-clean.png comp-on 32
# Magnified comp-on: park pointer over Dock centre, let it settle.
xdotool mousemove 640 675; sleep 1.5; shot dock-compon-magnified.png
python3 - "$OUT/dock-compon-magnified.png" <<'PYEOF' || fail "magnified halo"
import sys
from PIL import Image
im = Image.open(sys.argv[1]).convert("RGB").crop((150, 520, 1130, 720))
black = sum(1 for p in im.getdata() if max(p) < 12)
print(f"DOCK_BLACK comp-on-magnified near_black_px={black}")
assert black < 6000, black
PYEOF
# Retake the stage-2 comp-on shots that carried the slab.
xdotool mousemove 640 300; sleep 0.8
printf 'animation_scale = 2.5\n' > "$CFG/metrics.toml"; sleep 1.2
cat > "$CFG/wallpapers.toml" <<'WEOF'
[default]
source = "image"
file = "markhor-highlands.png"
mode = "fill"
WEOF
markhorctl wm reload-wallpaper >/dev/null 2>&1 || true
sleep 1.1; shot anim-wallpaper-mid.png; sleep 1.8; shot anim-wallpaper-done.png
xdotool mousemove 24 12 click 1; sleep 0.2; shot anim-menu-compon-mid.png
xdotool key Escape; sleep 0.4
echo "V014_STAGE3_PROOF_OK"
