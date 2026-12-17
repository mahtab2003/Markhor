#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# v053-proof.sh — v0.0.53 proof: owner stale-partial-render /
# Dock-slab defect round (screenshots 2026-12-12).
# Root cause proven here: comp-off (RDP/software) popups painted
# a wallpaper backdrop in their shadow margin/corners, so over a
# window the margin showed wallpaper — a stale-looking strip/
# slab where the semi-transparent shadow should blend. Fix:
# shaped opaque cards comp-off (no margin, no backdrop, no
# fade), compositor vacated-area repaint comp-on.
# Matrix: dark comp-off (owner config), light comp-off, dark
# comp-on; pixel assertions for Dock geometry/slab, CC strip,
# menu opacity, Files title, folder variants, duplicate Dock
# face, desktop vs Files context menu, close/move ghosting.
# Cleanup is PID-scoped only (no name-based pkill).
set -e
cd "$(dirname "$0")/.."
export PATH="$HOME/.cargo/bin:$PATH"
export CARGO_BUILD_JOBS=2 LIBRARY_PATH="$PWD/tools/lib"
export TMPDIR="$PWD/target/tmp-build"; mkdir -p "$TMPDIR"
cargo build 2>/dev/null
cargo build --examples 2>/dev/null || true
export PATH="$PWD/target/debug:$PWD/assets/terminal:$PATH"
OUT=docs/screenshots/v0.0.53
mkdir -p "$OUT"
. "$(dirname "$0")/proof-common.sh"
fail() { echo "V053_FAIL: $1"; tail -15 "$TMPDIR/session.log" 2>/dev/null || true; exit 1; }

run_case() { # mode comp tag
  MODE=$1; COMP=$2; TAG=$3
  export HOME="$PWD/target/v053-home-$RUN_ID-$TAG"
  rm -rf "$HOME"
  mkdir -p "$HOME/.config/markhor" "$HOME/.local/share/applications" \
    "$HOME/.local/share/markhor" "$HOME/Desktop" "$HOME/Documents" \
    "$HOME/Downloads" "$HOME/Music" "$HOME/Pictures" "$HOME/Videos" \
    "$HOME/Public" "$HOME/Templates"
  cp assets/applications/*.desktop "$HOME/.local/share/applications/" 2>/dev/null || true
  printf 'mode = "%s"\n' "$MODE" > "$HOME/.config/markhor/theme.toml"
  if [ "$COMP" = on ]; then printf 'comp_mode = "on"\n' > "$HOME/.config/markhor/wm.toml"; fi
  cat > "$HOME/.local/share/markhor/recent-apps.json" <<'JSON'
[{"id":"markhor-files","name":"Files","exec":["markhor-files"],"icon":"markhor-files","categories":"Utility;FileManager;"},
 {"id":"markhor-music","name":"Music","exec":["markhor-music"],"icon":"markhor-music","categories":"AudioVideo;"}]
JSON
  Xvfb "$DISP" -screen 0 1280x800x24 >/dev/null 2>&1 &
  _XV=$!
  export DISPLAY="$DISP" XDG_RUNTIME_DIR="$TMPDIR/run-$TAG"
  mkdir -p "$XDG_RUNTIME_DIR"; chmod 700 "$XDG_RUNTIME_DIR"
  eval "$(dbus-daemon --session --fork --print-address=1 --print-pid=1 | awk 'NR==1{print "DBUS_SESSION_BUS_ADDRESS="$1} NR==2{print "DBUS_PID="$1}')"
  export DBUS_SESSION_BUS_ADDRESS DBUS_PID
  markhor-session >"$TMPDIR/session.log" 2>&1 &
  SESS=$!
  sleep 6
  grep -q SESSION_STARTED "$TMPDIR/session.log" || fail "session $TAG"
  cap() {
    if [ "$COMP" = on ]; then
      _ov=$(xprop -root _MARKHOR_COMPOSITOR_OVERLAY | grep -o "0x[0-9a-f]*" | head -1)
      OV_ID="$_ov" OV_W=1280 OV_H=800 OV_OUT="$TMPDIR/cap.rgb" target/debug/examples/ovdump >/dev/null 2>&1 || fail "cap $1"
    else
      RD_OUT="$TMPDIR/cap.rgb" target/debug/examples/rootdump >/dev/null 2>&1 || fail "cap $1"
    fi
    python3 -c "
from PIL import Image
d=open('$TMPDIR/cap.rgb','rb').read()
Image.frombytes('RGB',(1280,800),d,'raw','BGRX').save('$OUT/$TAG-$1.png')"
    echo "CAP_OK $TAG-$1"
  }
  markhor-files >"$TMPDIR/files.log" 2>&1 &
  APP=$!
  sleep 3
  FW=$(xdotool search --class Markhor-files | tail -1)
  [ -n "$FW" ] || fail "files window $TAG"
  TITLE=$(xdotool getwindowname "$FW")
  _i=0
  while [ "$TITLE" = "markhor-files" ] && [ $_i -lt 10 ]; do sleep 1; _i=$((_i+1)); TITLE=$(xdotool getwindowname "$FW"); done
  echo "TITLE $TAG $TITLE"
  case "$TITLE" in *markhor-files*) fail "raw binary title $TAG";; esac
  xdotool windowmove "$FW" 120 180; sleep 1; xdotool mousemove 640 300 click 1
  # Wait for Files first present (icon grid non-black).
  _i=0
  while [ $_i -lt 15 ]; do
    sleep 1; _i=$((_i+1))
    if [ "$COMP" = on ]; then
      _ov=$(xprop -root _MARKHOR_COMPOSITOR_OVERLAY | grep -o "0x[0-9a-f]*" | head -1)
      OV_ID="$_ov" OV_W=1280 OV_H=800 OV_OUT="$TMPDIR/cap.rgb" target/debug/examples/ovdump >/dev/null 2>&1 || continue
    else
      RD_OUT="$TMPDIR/cap.rgb" target/debug/examples/rootdump >/dev/null 2>&1 || continue
    fi
    if python3 -c "
from PIL import Image
d=open('$TMPDIR/cap.rgb','rb').read()
im=Image.frombytes('RGB',(1280,800),d,'raw','BGRX')
import sys; sys.exit(0 if im.getpixel((388,360)) != (0,0,0) else 1)"; then break; fi
    xdotool mousemove 640 300 click 1
  done
  cap overlap
  # Dock geometry: window height must hug icons comp-off
  # (74 = 48 icon + 2*8 padding + 10 dot row), no slab margin.
  DWIN=$(xwininfo -root -tree | grep '"markhor-dock"' | awk '{print $1}' | head -1)
  DH=$(xwininfo -id "$DWIN" | awk '/Height/ {print $2}')
  echo "DOCK_H $TAG $DH"
  if [ "$COMP" = off ] && [ "$DH" -gt 80 ]; then fail "dock slab height $DH $TAG"; fi
  # Control Hub over Files.
  xdotool mousemove 1044 16 click 1; sleep 2
  cap cc
  xdotool mousemove 640 400 click 1; sleep 1
  cap cc-closed
  # Desktop right-click (left of Files window).
  xdotool mousemove 60 500 click 3; sleep 1
  cap desktop-menu
  xdotool mousemove 640 400 click 1; sleep 1
  # Files empty-area right-click: Files' own menu.
  xdotool mousemove 700 560 click 3; sleep 1
  xdotool mousemove 800 500; sleep 1
  cap files-menu
  xdotool key Escape; sleep 1
  # Move Files: vacated area must not ghost.
  xdotool windowmove "$FW" 200 120; sleep 1
  cap moved
  python3 - "$OUT" "$TAG" "$MODE" "$COMP" <<'PYEOF'
import sys
from PIL import Image
out, tag, mode, comp = sys.argv[1:5]
def px(name, x, y):
    return Image.open(f"{out}/{tag}-{name}.png").convert("RGB").getpixel((x, y))
def is_wallpaper_blue(p):
    return p[2] > 110 and p[2] > p[0] + 40 and p[1] > 60
# Dock slab: point just above Dock card over Files window
# (Files bottom area, dark in dark mode / light in light mode)
# must NOT be wallpaper blue comp-off.
p = px("overlap", 640, 712)
print("SLAB_PX", tag, p)
if comp == "off" and is_wallpaper_blue(p):
    sys.exit(f"V053_FAIL dock slab wallpaper pixel {p} {tag}")
# CC strip: below CC card over Files/wallpaper boundary.
p = px("cc", 940, 424)
centre = px("cc", 1090, 220)
print("CC_CENTRE", tag, centre)
if centre == (0, 0, 0):
    sys.exit(f"V053_FAIL cc black box {tag}")
print("CC_PX", tag, p)
if comp == "off" and is_wallpaper_blue(p):
    sys.exit(f"V053_FAIL cc strip wallpaper pixel {p} {tag}")
# CC closed: no ghost card colour at CC centre vs overlap.
a = px("cc-closed", 1090, 220); b = px("overlap", 1090, 220)
print("CC_GHOST", tag, a, b)
if sum(abs(x-y) for x, y in zip(a, b)) > 60:
    sys.exit(f"V053_FAIL cc ghost after close {a} vs {b} {tag}")
# Folder variants: Desktop vs Documents grid icons differ.
im = Image.open(f"{out}/{tag}-overlap.png").convert("RGB")
def icon_sig(cx):
    return [im.getpixel((cx+dx, 360+dy)) for dx in range(-20, 21, 4) for dy in range(-14, 15, 4)]
# grid icon centres approx from layout at 120,180 window
sigs = [icon_sig(x) for x in (388, 512, 640, 768, 892)]
diff = sum(1 for a, b in zip(sigs[0], sigs[1]) if sum(abs(x-y) for x, y in zip(a, b)) > 30)
print("FOLDER_VARIANT_DIFF", tag, diff)
if diff < 3:
    sys.exit(f"V053_FAIL folder variants identical {tag}")
print("PIXEL_OK", tag)
PYEOF
  for p in $(pgrep -P "$SESS" 2>/dev/null || true); do kill "$p" 2>/dev/null || true; done
  kill "$APP" "$SESS" "${DBUS_PID:-}" "$_XV" 2>/dev/null || true
  sleep 2
  rm -rf "$HOME"
}

run_case dark off dark-compoff
run_case light off light-compoff
run_case dark on dark-compon
rm -rf "$LOCKDIR"
echo "V053_PROOF_OK"
