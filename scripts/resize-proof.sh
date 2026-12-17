#!/bin/bash
# resize-proof.sh — proves v0.0.9 item A: the shell follows LIVE
# RANDR resizes. Runs a real session on Xvnc (TigerVNC's server,
# which — like xorgxrdp — resizes the root when the client asks;
# Xvfb on this box silently drops created modes), screenshots the
# desktop at 1280x800, resizes to 1024x640 with xrandr --fb, and
# asserts: the WM logged SCREEN_RESIZED and rebuilt the wallpaper
# at the new size, the panel spans the NEW width, the Dock is
# centred on the NEW width, and a window that stuck out past the
# new right edge was clamped back inside. Screenshots both sizes
# into docs/screenshots/v0.0.9/.
set -e
cd "$(dirname "$0")/.."
export PATH="$PWD/target/debug:$HOME/.cargo/bin:$PATH"
export CARGO_BUILD_JOBS=${CARGO_BUILD_JOBS:-2}
export LIBRARY_PATH="$PWD/tools/lib"
SHOTS=docs/screenshots/v0.0.9
mkdir -p "$SHOTS"
note() { echo "[resize-proof] $*"; }

cargo build -p markhor-session -p markhor-theme -p markhor-wm -p markhor-panel -p markhor-dock -p markhor-widgets -p markhor-calculator --bins 2>&1 | tail -1
cargo build --example ovdump -p markhor-x11 2>&1 | tail -1

SCRATCH=$(mktemp -d /tmp/markhor-resize.XXXXXX)
export HOME="$SCRATCH"
export XDG_RUNTIME_DIR="$SCRATCH/run"
mkdir -p "$XDG_RUNTIME_DIR" "$HOME/.config/markhor"
printf 'comp_mode = "on"\n' > "$HOME/.config/markhor/wm.toml"  # item I5: this proof exercises the compositor; the comp-off default is asserted by context-menu-proof.sh
cat > "$HOME/.config/markhor/session.toml" <<'EOF'
components = ["markhor-theme", "markhor-wm", "markhor-panel", "markhor-dock", "markhor-widgets"]
EOF

D=93
Xvnc :$D -geometry 1280x800 -SecurityTypes None -rfbport 5993 > "$SCRATCH/xvnc.log" 2>&1 &
VNC_PID=$!
sleep 2
export DISPLAY=:$D
cleanup() {
    pkill -f "markhor-session" 2>/dev/null || true
    kill $VNC_PID 2>/dev/null || true
    sleep 1
    for p in $(pgrep -x markhor-panel) $(pgrep -x markhor-dock) $(pgrep -x markhor-wm) $(pgrep -x markhor-widgets) $(pgrep -x markhor-calculator); do kill -9 $p 2>/dev/null; done
    rm -rf "$SCRATCH"
}
trap cleanup EXIT

markhor-session > "$SCRATCH/session.log" 2>&1 &
for i in $(seq 1 40); do grep -q SESSION_STARTED "$SCRATCH/session.log" && break; sleep 0.5; done
grep -q SESSION_STARTED "$SCRATCH/session.log" || { echo "RESIZE_FAIL: session did not start"; cat "$SCRATCH/session.log"; exit 1; }
sleep 3
# A window sticking out past the future right edge (1024).
MARKHOR_CALCULATOR_GEOMETRY=1050,120,420,340 markhor-calculator > "$SCRATCH/calc.log" 2>&1 &
sleep 2

capture() { # $1 = out.png  $2 = width  $3 = height
    local ov=""
    for i in $(seq 1 10); do
        ov=$(xprop -root _MARKHOR_COMPOSITOR_OVERLAY 2>/dev/null | grep -o "0x[0-9a-f]*" | head -1)
        [ -n "$ov" ] && break
        sleep 0.5
    done
    OV_ID="$ov" OV_W=$2 OV_H=$3 OV_OUT="$SCRATCH/ov.raw" ./target/debug/examples/ovdump >/dev/null 2>&1
    python3 - "$SCRATCH/ov.raw" "$1" "$2" "$3" <<'PYEOF'
import sys
from PIL import Image
raw = open(sys.argv[1], 'rb').read()
w, h = int(sys.argv[3]), int(sys.argv[4])
Image.frombytes('RGB', (w, h), raw, 'raw', 'BGRX').save(sys.argv[2])
PYEOF
}
win_geom() { # $1 = exact WM_NAME -> "WxH+X+Y" (absolute, via xdotool)
    xdotool search --name "^$1\$" getwindowgeometry 2>/dev/null | head -3 | awk '
        /Position:/ { split($2, p, ","); x = p[1]; y = p[2] }
        /Geometry:/ { g = $2 }
        END { print g "+" x "+" y }'
}

capture "$SHOTS/resize-1280.png" 1280 800
PANEL_BEFORE=$(win_geom 'markhor-panel')
note "panel before: $PANEL_BEFORE"
echo "$PANEL_BEFORE" | grep -q '^1280x' || { echo "RESIZE_FAIL: panel not 1280 wide before resize ($PANEL_BEFORE)"; exit 1; }

note "resizing root to 1024x640 via xrandr --fb"
xrandr --fb 1024x640 2>/dev/null || true
for i in $(seq 1 20); do
    [ "$(xdotool getdisplaygeometry)" = "1024 640" ] && break
    sleep 0.5
done
[ "$(xdotool getdisplaygeometry)" = "1024 640" ] || { echo "RESIZE_FAIL: root did not resize"; exit 1; }
sleep 3  # components poll the live size on their own cadences

grep -q "SCREEN_RESIZED 1024x640" "$SCRATCH/session.log" || { echo "RESIZE_FAIL: WM did not log SCREEN_RESIZED"; grep RESIZED "$SCRATCH/session.log"; exit 1; }
grep -q "WALLPAPER_OK .* 1024x640" "$SCRATCH/session.log" || { echo "RESIZE_FAIL: wallpaper not rebuilt at 1024x640"; grep WALLPAPER "$SCRATCH/session.log" | tail -3; exit 1; }
grep -q "PANEL_RESIZED width=1024" "$SCRATCH/session.log" || { echo "RESIZE_FAIL: panel did not resize"; exit 1; }
grep -q "DOCK_RESIZED 1024x640" "$SCRATCH/session.log" || { echo "RESIZE_FAIL: dock did not resize"; exit 1; }

PANEL_AFTER=$(win_geom 'markhor-panel')
note "panel after: $PANEL_AFTER"
echo "$PANEL_AFTER" | grep -q '^1024x' || { echo "RESIZE_FAIL: panel not 1024 wide after resize ($PANEL_AFTER)"; exit 1; }
# Dock centred: its window x must be > 0 and x + w <= 1024, roughly centred.
DOCK_AFTER=$(win_geom 'markhor-dock')
note "dock after: $DOCK_AFTER"
python3 - "$DOCK_AFTER" <<'PYEOF'
import re, sys
m = re.match(r'(\d+)x(\d+)\+(\d+)\+(\d+)', sys.argv[1])
assert m, f"no dock geometry {sys.argv[1]}"
w, h, x, y = map(int, m.groups())
centre = x + w / 2
assert abs(centre - 512) <= 24, f"dock not centred: centre={centre}"
assert x >= 0 and x + w <= 1024, "dock out of bounds"
print(f"[resize-proof] dock centred at {centre}")
PYEOF
# The calculator window (frame) must be clamped inside 1024x640.
CALC_AFTER=$(win_geom 'Calculator')
note "calculator after: $CALC_AFTER"
python3 - "$CALC_AFTER" <<'PYEOF'
import re, sys
m = re.match(r'(\d+)x(\d+)\+(\d+)\+(\d+)', sys.argv[1])
assert m, f"no calculator geometry {sys.argv[1]}"
w, h, x, y = map(int, m.groups())
assert x + w <= 1024 + 2, f"window not clamped: right edge {x + w}"
assert y + h <= 640 + 40, f"window not clamped vertically: bottom {y + h}"
print(f"[resize-proof] calculator clamped: right={x + w} bottom={y + h}")
PYEOF

capture "$SHOTS/resize-1024.png" 1024 640
echo "RESIZE_PROOF_OK"
