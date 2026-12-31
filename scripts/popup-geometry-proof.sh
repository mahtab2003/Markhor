#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# popup-geometry-proof.sh — pixel-level asserts for items K3
# (popup shadow margin + menu padding symmetry), L3 (window
# corner transparency) and M3 (control text alignment).
#
# Part A: full session on Xvfb $DISP over a KNOWN solid light
# wallpaper. A framed window's four extreme corner pixels must
# read as the wallpaper showing through (not black); an open
# panel app menu must show a shadow gradient that extends the
# full blur below the card with no hard cut, and first/last item
# ink must sit symmetrically inside the card.
# Part B: markhor-store standalone on :97 (rootdump): the search
# input's placeholder ink centroid, an Install button's label
# centroid and the two-line result row must centre within
# tolerance of their control boxes.
# Zoom crops for the version screenshot set are written to
# docs/screenshots/v0.0.10/zoom-*.png.
set -e
cd "$(dirname "$0")/.."
. "$(dirname "$0")/proof-common.sh"
export PATH="$HOME/.cargo/bin:$PATH"
export CARGO_BUILD_JOBS=2 LIBRARY_PATH="$PWD/tools/lib"
cargo build 2>/dev/null
cargo build --examples 2>/dev/null || true
export PATH="$PWD/target/debug:$PWD/assets/terminal:$PATH"
mkdir -p docs/screenshots/v0.0.10

# ---------- Part A: session ----------
export HOME=/tmp/markhor-geom-home-$RUN_ID
rm -rf "$HOME"
mkdir -p "$HOME/.config/markhor"
printf 'comp_mode = "on"\n' > "$HOME/.config/markhor/wm.toml"  # item I5: this proof exercises the compositor; the comp-off default is asserted by context-menu-proof.sh
python3 -c "
from PIL import Image
Image.new('RGB', (1280, 800), (216, 221, 227)).save('/tmp/markhor-solid-wall.png')
"
printf '0 = "/tmp/markhor-solid-wall.png"\n' > "$HOME/.config/markhor/wallpapers.toml"
for p in markhor-session markhor-wm markhor-panel markhor-dock markhor-launcher markhor-notify markhor-theme markhor-widgets markhor-stickies markhor-calculator markhor-store; do pkill -x "$(printf %.15s "$p")" 2>/dev/null || true; done
sleep 1
Xvfb $DISP -screen 0 1280x800x24 >/dev/null 2>&1 &
_XV=$!
sleep 1
export DISPLAY=$DISP
export XDG_RUNTIME_DIR=/tmp/markhor-geom-run-$RUN_ID
mkdir -p "$XDG_RUNTIME_DIR"
eval "$(dbus-daemon --session --fork --print-address=1 --print-pid=1 | awk 'NR==1{print "DBUS_SESSION_BUS_ADDRESS="$1} NR==2{print "DBUS_PID="$1}')"
markhor-session >/tmp/markhor-geom-$RUN_ID-session.log 2>&1 &
sleep 6
grep -q "COMPOSITOR_ON" /tmp/markhor-geom-$RUN_ID-session.log || { echo "GEOM_FAIL: no compositor"; exit 1; }
OV=$(timeout 5 xprop -root _MARKHOR_COMPOSITOR_OVERLAY | grep -o "0x[0-9a-f]*" | head -1)
[ -n "$OV" ] || { echo "GEOM_FAIL: no overlay"; exit 1; }
cap() {
    OV_ID="$OV" OV_W=1280 OV_H=800 OV_OUT="/tmp/geom-$RUN_ID-$1.rgb" target/debug/examples/ovdump >/dev/null 2>&1
    python3 -c "
from PIL import Image
d = open('/tmp/geom-$RUN_ID-$1.rgb', 'rb').read()
Image.frombytes('RGB', (1280, 800), d, 'raw', 'BGRX').save('/tmp/geom-$RUN_ID-$1.png')
"
    rm -f "/tmp/geom-$RUN_ID-$1.rgb"
}
setsid target/debug/markhor-calculator >/dev/null 2>&1 &
sleep 3
CWID=$(timeout 5 xdotool search --name "Calculator" 2>/dev/null | head -1)
[ -n "$CWID" ] || { echo "GEOM_FAIL: no calculator window"; exit 1; }
timeout 5 xdotool windowactivate "$CWID" 2>/dev/null || true
sleep 1
GEO=$(timeout 5 xdotool getwindowgeometry "$CWID" 2>/dev/null)
CX=$(echo "$GEO" | grep -o "Position: [0-9]*" | grep -o "[0-9]*$")
CY=$(echo "$GEO" | grep -o "Position: [0-9]*,[0-9]*" | grep -o "[0-9]*$")
CW=$(echo "$GEO" | grep -o "Geometry: [0-9]*" | grep -o "[0-9]*$")
CH=$(echo "$GEO" | grep -o "Geometry: [0-9]*x[0-9]*" | grep -o "[0-9]*$")
echo "calc client at $CX,$CY ${CW}x${CH}"
cap corners
python3 - /tmp/geom-$RUN_ID-corners.png "$CX" "$CY" "$CW" "$CH" <<'PYEOF'
import sys
from PIL import Image
img = Image.open(sys.argv[1]).convert('RGB')
cx, cy, cw, ch = (int(v) for v in sys.argv[2:6])
tb = 28
fx, fy, fw, fh = cx, cy - tb, cw, ch + tb
ref = img.getpixel((60, 760))
def dist(a, b):
    return sum(abs(x - y) for x, y in zip(a, b))
ok = True
for name, px in [
    ("TL", (fx + 1, fy + 1)),
    ("TR", (fx + fw - 2, fy + 1)),
    ("BL", (fx + 1, fy + fh - 2)),
    ("BR", (fx + fw - 2, fy + fh - 2)),
]:
    p = img.getpixel(px)
    d_wall = dist(p, ref)
    d_black = dist(p, (0, 0, 0))
    good = d_wall < d_black and min(p) > 70
    print(f"CORNER {name} pixel={p} ref={ref} d_wall={d_wall} d_black={d_black} {'OK' if good else 'BAD'}")
    ok = ok and good
print("CORNERS_OK" if ok else "CORNERS_FAIL")
sys.exit(0 if ok else 1)
PYEOF
# 200% zoom crop of the top-left corner for the screenshot set.
python3 - /tmp/geom-$RUN_ID-corners.png "$CX" "$CY" <<'PYEOF'
import sys
from PIL import Image
img = Image.open(sys.argv[1]).convert('RGB')
cx, cy = int(sys.argv[2]), int(sys.argv[3])
crop = img.crop((cx - 12, cy - 40, cx + 58, cy + 30)).resize((280, 280), Image.NEAREST)
crop.save('docs/screenshots/v0.0.10/zoom-window-corner.png')
PYEOF
# K3: open the panel app menu (Calculator active; the app-name
# menu sits right of the "nx" tile).
timeout 5 xdotool mousemove 64 14 click 1 2>/dev/null || true
sleep 1.5
GEOM_LINE=$(grep "PANEL_MENU_GEOM" /tmp/markhor-geom-$RUN_ID-session.log | tail -1)
[ -n "$GEOM_LINE" ] || { echo "GEOM_FAIL: menu did not open ($GEOM_LINE)"; exit 1; }
echo "$GEOM_LINE"
CARD_X=$(echo "$GEOM_LINE" | grep -o "card_x=[0-9]*" | cut -d= -f2)
CARD_Y=$(echo "$GEOM_LINE" | grep -o "card_y=[0-9]*" | cut -d= -f2)
CARD_W=$(echo "$GEOM_LINE" | grep -o "card_w=[0-9]*" | cut -d= -f2)
CARD_H=$(echo "$GEOM_LINE" | grep -o "card_h=[0-9]*" | cut -d= -f2)
cap menu
python3 - /tmp/geom-$RUN_ID-menu.png "$CARD_X" "$CARD_Y" "$CARD_W" "$CARD_H" <<'PYEOF'
import sys
from PIL import Image
img = Image.open(sys.argv[1]).convert('RGB')
x, y, w, h = (int(v) for v in sys.argv[2:6])
ref = img.getpixel((60, 760))
def lum(p):
    return 0.299 * p[0] + 0.587 * p[1] + 0.114 * p[2]
# --- shadow gradient below the card (centre column) ---
cx = x + w // 2
bottom = y + h
steps = []
prev = None
max_step = 0.0
for dy in range(0, 72):
    v = lum(img.getpixel((cx, bottom + dy)))
    if prev is not None:
        max_step = max(max_step, abs(v - prev))
    prev = v
near = lum(img.getpixel((cx, bottom + 3)))
far = lum(img.getpixel((cx, bottom + 68)))
shadow_ok = max_step < 42 and near < lum(ref) - 12 and abs(far - lum(ref)) < 16
print(f"SHADOW max_step={max_step:.1f} near={near:.0f} far={far:.0f} ref={lum(ref):.0f} {'OK' if shadow_ok else 'BAD'}")
# --- ink symmetry: first/last dark-text rows inside the card ---
def is_ink(px):
    return lum(px) < 118
rows = []
for ry in range(y + 2, y + h - 2):
    cnt = sum(1 for rx in range(x + 10, x + w - 10) if is_ink(img.getpixel((rx, ry))))
    if cnt >= 3:
        rows.append(ry)
if rows:
    top_gap = rows[0] - y
    bot_gap = (y + h) - rows[-1]
    pad_ok = abs(top_gap - bot_gap) <= 4
    print(f"PADDING top_gap={top_gap} bottom_gap={bot_gap} {'OK' if pad_ok else 'BAD'}")
else:
    pad_ok = False
    print("PADDING no ink rows found BAD")
print("MENU_GEOM_OK" if (shadow_ok and pad_ok) else "MENU_GEOM_FAIL")
sys.exit(0 if (shadow_ok and pad_ok) else 1)
PYEOF
python3 - /tmp/geom-$RUN_ID-menu.png "$CARD_X" "$CARD_Y" "$CARD_W" "$CARD_H" <<'PYEOF'
import sys
from PIL import Image
img = Image.open(sys.argv[1]).convert('RGB')
x, y, w, h = (int(v) for v in sys.argv[2:6])
crop = img.crop((x - 24, y + h - 80, x + w + 24, y + h + 60))
crop = crop.resize((crop.width * 2, crop.height * 2), Image.NEAREST)
crop.save('docs/screenshots/v0.0.10/zoom-menu-shadow.png')
PYEOF
timeout 5 xdotool key Escape 2>/dev/null || true
for p in markhor-session markhor-wm markhor-panel markhor-dock markhor-launcher markhor-notify markhor-theme markhor-widgets markhor-stickies markhor-calculator; do pkill -x "$(printf %.15s "$p")" 2>/dev/null || true; done
kill $_XV 2>/dev/null || true
sleep 1

# ---------- Part B: markhor-store standalone (M3) ----------
export HOME=/tmp/markhor-geom-home-$RUN_ID
Xvfb $DISP -screen 0 1280x800x24 >/dev/null 2>&1 &
_XV=$!
sleep 1
DISPLAY=$DISP MARKHOR_STORE_GEOMETRY=140,90,980,620 target/debug/markhor-store >/tmp/geom-store.log 2>&1 &
_SP=$!
# The catalogue parse (89k packages) takes a few seconds and
# varies with machine load — wait for readiness, don't guess.
for i in $(seq 1 40); do
    grep -q "STORE_READY" /tmp/geom-store.log && break
    sleep 0.5
done
grep -q "STORE_READY" /tmp/geom-store.log || { echo "GEOM_FAIL: store not ready"; cat /tmp/geom-store.log; exit 1; }
DISPLAY=$DISP RD_OUT=/tmp/geom-$RUN_ID-store.rgb target/debug/examples/rootdump >/dev/null 2>&1
python3 - <<'PYEOF'
from PIL import Image
import os as _os2
d = open('/tmp/geom-' + _os2.environ['RUN_ID'] + '-store.rgb', 'rb').read()
img = Image.frombytes('RGB', (1280, 800), d, 'raw', 'BGRX')
img.save('/tmp/geom-' + _os2.environ['RUN_ID'] + '-store.png')
import os as _os
_os.remove('/tmp/geom-' + _os.environ['RUN_ID'] + '-store.rgb')

def centroid_delta(img, box, bg_samples):
    x, y, w, h = box
    bg = tuple(sum(s[i] for s in bg_samples) // len(bg_samples) for i in range(3))
    tot = 0.0
    wy = 0.0
    for ry in range(y, y + h):
        for rx in range(x, x + w):
            p = img.getpixel((rx, ry))
            d = sum(abs(p[i] - bg[i]) for i in range(3))
            if d > 70:
                tot += d
                wy += d * (ry + 0.5)
    if tot == 0:
        return None
    centre = wy / tot
    return centre - (y + h / 2.0)

ok = True
# Search input: window (140,90); field at content (220,14,610,28).
box = (140 + 220, 90 + 14, 610, 28)
bg = [img.getpixel((box[0] + 4, box[1] + 3)), img.getpixel((box[0] + box[2] - 6, box[1] + 3))]
d = centroid_delta(img, box, bg)
good = d is not None and abs(d) <= 1.6
print(f"INPUT_ALIGN delta={d if d is None else round(d, 2)} {'OK' if good else 'BAD'}")
ok = ok and good
# First Install button: content (864,66,96,26).
box = (140 + 864, 90 + 66, 96, 26)
bg = [img.getpixel((box[0] + 3, box[1] + 3)), img.getpixel((box[0] + box[2] - 4, box[1] + box[3] - 4)), img.getpixel((box[0] + 3, box[1] + box[3] - 4))]
d = centroid_delta(img, box, bg)
good = d is not None and abs(d) <= 1.6
print(f"BUTTON_ALIGN delta={d if d is None else round(d, 2)} {'OK' if good else 'BAD'}")
ok = ok and good
# Two-line row: name line box content (266,61,?,21), desc (266,83,?,19).
for name, box in [("ROW_NAME", (140 + 266, 90 + 61, 300, 21)), ("ROW_DESC", (140 + 266, 90 + 83, 300, 19))]:
    bg = [img.getpixel((box[0] + 2, box[1] + 1)), img.getpixel((box[0] + 2, box[1] + box[3] - 2))]
    d = centroid_delta(img, box, bg)
    good = d is not None and abs(d) <= 1.8
    print(f"{name} delta={d if d is None else round(d, 2)} {'OK' if good else 'BAD'}")
    ok = ok and good
print("UI_ALIGN_OK" if ok else "UI_ALIGN_FAIL")
# Zoom crops for the set.
img.crop((140 + 850, 90 + 56, 140 + 980, 90 + 102)).resize((260, 92), Image.NEAREST).save('docs/screenshots/v0.0.10/zoom-button.png')
img.crop((140 + 210, 90 + 6, 140 + 700, 90 + 50)).resize((980, 88), Image.NEAREST).save('docs/screenshots/v0.0.10/zoom-search-input.png')
img.crop((140 + 210, 90 + 52, 140 + 980, 90 + 112)).resize((770, 120), Image.NEAREST).save('docs/screenshots/v0.0.10/zoom-list-row.png')
raise SystemExit(0 if ok else 1)
PYEOF
kill $_SP 2>/dev/null || true
kill $_XV 2>/dev/null || true
echo "POPUP_GEOMETRY_OK"
