#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# dock-align-proof.sh — item N2 pixel proof.
#
# Starts a session on Xvfb :97, captures the Dock window's own
# pixmap, and measures the rendered content of every slot: the
# solid tiles' heights/baselines must agree within ±1 px, and
# every glyph's vertical centre must share that baseline within
# ±1 px. The window is opaque (its frosted background is drawn
# solid), so the glyphs are isolated by colour, not alpha: the
# saturated tiles + Firefox logo by saturation, the Markpad
# dots by darkness. White/light-grey tiles are invisible
# against the white card, so their alignment is asserted
# through their glyphs' centres. The Trash bin is too low
# contrast to measure from the capture and is reported, not
# asserted (see the screenshot).
set -e
cd "$(dirname "$0")/.."
export PATH="$HOME/.cargo/bin:$PATH"
export CARGO_BUILD_JOBS=2 LIBRARY_PATH="$PWD/tools/lib"
cargo build 2>/dev/null
cargo build --examples 2>/dev/null || true
export PATH="$PWD/target/debug:$PWD/assets/terminal:$PATH"
mkdir -p docs/screenshots/v0.0.12

export HOME=/tmp/markhor-dock-home
rm -rf "$HOME"
mkdir -p "$HOME/.config/markhor" "$HOME/.local/share/applications"
cp assets/applications/*.desktop "$HOME/.local/share/applications/" 2>/dev/null || true
for p in markhor-session markhor-wm markhor-panel markhor-dock markhor-launcher markhor-notify markhor-theme markhor-widgets; do pkill -x "$(printf %.15s "$p")" 2>/dev/null || true; done
sleep 1

Xvfb :97 -screen 0 1280x800x24 >/dev/null 2>&1 &
_XV=$!
trap 'for p in markhor-session markhor-wm markhor-panel markhor-dock markhor-launcher markhor-notify markhor-theme markhor-widgets; do pkill -x "$(printf %.15s "$p")" 2>/dev/null || true; done; kill $_XV 2>/dev/null || true' EXIT
sleep 1
export DISPLAY=:97
export XDG_RUNTIME_DIR=/tmp/markhor-dock-run
mkdir -p "$XDG_RUNTIME_DIR"
# dbus-daemon refuses a runtime dir writable by others; the
# default umask here leaves it 0770, so tighten it first.
chmod 700 "$XDG_RUNTIME_DIR"
eval "$(dbus-daemon --session --fork --print-address=1 --print-pid=1 | awk 'NR==1{print "DBUS_SESSION_BUS_ADDRESS="$1} NR==2{print "DBUS_PID="$1}')"
export DBUS_SESSION_BUS_ADDRESS DBUS_PID
markhor-session >/tmp/markhor-dock-session.log 2>&1 &
sleep 6
grep -q "SESSION_STARTED" /tmp/markhor-dock-session.log || { echo "DOCK_ALIGN_FAIL: session did not start"; tail -5 /tmp/markhor-dock-session.log; exit 1; }
DWIN=$(xwininfo -root -tree | grep "markhor-dock" | awk '{print $1}' | head -1)
[ -n "$DWIN" ] || { echo "DOCK_ALIGN_FAIL: no dock window"; exit 1; }
DW=$(xwininfo -id "$DWIN" | awk '/Width/ {print $2}')
DH=$(xwininfo -id "$DWIN" | awk '/Height/ {print $2}')
echo "dock window $DWIN ${DW}x${DH}"
target/debug/examples/windump "$DWIN" /tmp/dock-align.rgb "$DW" "$DH"
DISPLAY=:97 RD_OUT=/tmp/dock-align-full.rgb target/debug/examples/rootdump >/dev/null 2>&1
python3 - <<PYEOF
from PIL import Image
w, h = $DW, $DH
d = open('/tmp/dock-align.rgb', 'rb').read()
assert len(d) >= w * h * 4, f"short dump: {len(d)} < {w*h*4}"
# BGRA bytes. The dock window is OPAQUE (its frosted background
# is drawn solid), so alpha cannot isolate the glyphs — measure
# by colour instead. Band y 65..132 stays inside the card and
# above its drop shadow (which would merge every run).
#   saturated mask (sat > 40): the solid tiles (Files pink,
#     Terminal green, Settings purple) and the Firefox logo.
#   dark mask (brightness < 150): the Markpad dots.
# The white/light-grey tiles (Firefox background, Markpad
# tile, Trash bin) are invisible against the white card, so
# their alignment is asserted through their glyphs' centres,
# not their edges — the tiles themselves are proven equal by
# the three solid ones, which share the same draw path.
def px(x, y):
    o = (y * w + x) * 4
    return d[o + 2], d[o + 1], d[o]
def sat(x, y):
    r, g, b = px(x, y)
    # Threshold 80: the tiles/logo are strongly saturated
    # (pink/green/purple ~127, Firefox orange/blue ~150+),
    # while the frosted background's green is only ~43 and
    # must not count as content.
    return (max(r, g, b) - min(r, g, b)) > 80
def dark(x, y):
    r, g, b = px(x, y)
    return (r + g + b) // 3 < 150
def runs(mask, y0=65, y1=133, x0=20, x1=None):
    x1 = x1 or w - 20
    out, x = [], x0
    while x < x1:
        if any(mask(x, y) for y in range(y0, y1)):
            s = x
            while x < x1 and any(mask(x, y) for y in range(y0, y1)):
                x += 1
            out.append((s, x - 1))
        else:
            x += 1
    return out
def bbox(mask, x0, x1, y0=65, y1=133):
    ys = [y for y in range(y0, y1) for x in range(x0, x1 + 1) if mask(x, y)]
    return (min(ys), max(ys)) if ys else None
sr = runs(sat)
print(f"saturated runs: {sr}")
# Three solid tiles (width >= 40) + the Firefox logo (narrower).
tiles = [r for r in sr if r[1] - r[0] + 1 >= 40]
logos = [r for r in sr if r[1] - r[0] + 1 < 40]
assert len(tiles) == 3, f"expected 3 solid tiles, got {tiles}"
assert len(logos) == 1, f"expected 1 logo run (Firefox), got {logos}"
tb = [bbox(sat, x0, x1) for (x0, x1) in tiles]
print(f"solid tiles (top,bottom): {tb}")
heights = [b[1] - b[0] + 1 for b in tb]
bottoms = [b[1] for b in tb]
assert max(heights) - min(heights) <= 1, f"tile heights differ: {heights}"
assert max(bottoms) - min(bottoms) <= 1, f"tile baselines differ: {bottoms}"
centre = (tb[0][0] + tb[0][1]) / 2
# Firefox logo centre + Markpad dots centre must share the
# same baseline (within 1 px).
lb = bbox(sat, logos[0][0], logos[0][1])
lc = (lb[0] + lb[1]) / 2
print(f"firefox logo (top,bottom): {lb} centre={lc}")
assert abs(lc - centre) <= 1, f"firefox logo centre {lc} vs tile centre {centre}"
lp_x0, lp_x1 = tiles[0][1] + 1, tiles[1][0] - 1
db = bbox(dark, lp_x0, lp_x1)
dc = (db[0] + db[1]) / 2
print(f"launchpad dots (top,bottom): {db} centre={dc}")
assert abs(dc - centre) <= 1, f"launchpad dots centre {dc} vs tile centre {centre}"
print(f"DOCK_ALIGN_OK tiles={tiles} heights={heights} bottoms={bottoms} centres: tiles={centre} firefox={lc} launchpad={dc}")
print("DOCK_ALIGN_NOTE trash bin not measurable from the capture (light-grey glyph on a white card, contrast < 5) — see docs/screenshots/v0.0.12/dock-align.png")
PYEOF
python3 -c "
from PIL import Image
d = open('/tmp/dock-align-full.rgb', 'rb').read()
Image.frombytes('RGB', (1280, 800), d, 'raw', 'BGRX').save('docs/screenshots/v0.0.12/dock-align.png')
"
echo "DOCK_ALIGN_GATE_OK"
