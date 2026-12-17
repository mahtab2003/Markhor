#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# clean-root-icons-proof.sh — item N4 permanent gate.
#
# Unpacks the built .deb into a temp root and runs the icon
# resolver with ONLY that root's paths visible (MARKHOR_ICON_ROOT):
# the dev tree and the host's icon dirs cannot leak in and hide
# a packaging miss. Every shipped markhor-*.desktop must resolve to
# a real image (never a letter tile); sampled system apps must
# resolve or category-fall-back. This gate would have caught
# the owner's "missing app icons" report — it stays in the set.
set -e
cd "$(dirname "$0")/.."
. "$(dirname "$0")/proof-common.sh"
export PATH="$HOME/.cargo/bin:$PATH"
export CARGO_BUILD_JOBS=2 LIBRARY_PATH="$PWD/tools/lib"
cargo build -p markhorctl 2>/dev/null || cargo build -p markhorctl
# The resolver rasterizes SVGs through rsvg-convert (a hard
# Depends of the .deb since v0.0.12). If it is missing here,
# every SVG fails to load and the gate reports TILEs — say so
# plainly instead of looking like a packaging miss.
command -v rsvg-convert >/dev/null || { echo "ICON_GATE_FAIL: rsvg-convert not installed (librsvg2-bin) — install it; SVG icons cannot rasterize without it"; exit 1; }
./scripts/package.sh >/tmp/markhor-pkg-$RUN_ID.log 2>&1
VER=$(grep -m1 '^version' Cargo.toml | sed 's/.*"\(.*\)".*/\1/'); VER=${VER%.0} # 0.1 scheme: Cargo 0.1.0 -> 0.1
DEB="markhor_${VER}_amd64.deb"
[ -f "$DEB" ] || { echo "ICON_GATE_FAIL: no .deb $DEB"; exit 1; }
ROOT=$(mktemp -d /tmp/markhor-cleanroot.XXXXXX)
trap 'rm -rf "$ROOT" /tmp/markhor-cleanroot-home-$RUN_ID' EXIT
dpkg-deb -x "$DEB" "$ROOT"
# Sampled system apps (host .desktop files): their icons must
# resolve from the root's themes or fall back to a category
# glyph — never a tile.
for d in firefox mousepad htop; do
    if [ -f "/usr/share/applications/$d.desktop" ]; then
        cp "/usr/share/applications/$d.desktop" "$ROOT/usr/share/applications/"
        echo "ICON_GATE_SAMPLE $d"
    fi
done
mkdir -p /tmp/markhor-cleanroot-home-$RUN_ID
HOME=/tmp/markhor-cleanroot-home-$RUN_ID MARKHOR_ICON_ROOT="$ROOT" target/debug/markhorctl iconcheck "$ROOT" | tee /tmp/markhor-iconcheck-$RUN_ID.log
grep -q "ICON_CLEANROOT_OK" /tmp/markhor-iconcheck-$RUN_ID.log || { echo "ICON_GATE_FAIL"; cat /tmp/markhor-iconcheck-$RUN_ID.log; exit 1; }
# Every markhor-* entry must resolve to a real IMAGE (not category).
if grep "ICONCHECK markhor-" /tmp/markhor-iconcheck-$RUN_ID.log | grep -vq -- "-> image"; then
    echo "ICON_GATE_FAIL: an Markhor app fell back to a category glyph"
    grep "ICONCHECK markhor-" /tmp/markhor-iconcheck-$RUN_ID.log | grep -v -- "-> image"
    exit 1
fi
echo "Markhor apps resolving to real images: $(grep -c 'ICONCHECK markhor-.*-> image' /tmp/markhor-iconcheck-$RUN_ID.log)"
# Item P9 (v0.0.14): optical-centring audit of the 21 first-party
# SVGs. The glyph (everything except the tile rect) is rendered
# alone at 96px; its alpha ink-bbox centre must sit within
# ±1px (at 48px scale) of the canvas centre. The owner's
# "music note sits off-centre" report is what this catches.
python3 - "$ROOT" <<'PYEOF'
import os, sys, copy, subprocess
import xml.etree.ElementTree as ET
from PIL import Image
root = sys.argv[1]
src_dir = os.path.join(root, "usr/share/icons/hicolor/scalable/apps")
NS = "{http://www.w3.org/2000/svg}"
SIZE = 96
tmp = "/tmp/markhor-iconcentre"
os.makedirs(tmp, exist_ok=True)
bad = []
count = 0
for name in sorted(os.listdir(src_dir)):
    if not name.startswith("markhor-") or not name.endswith(".svg"):
        continue
    count += 1
    tree = ET.parse(os.path.join(src_dir, name))
    r = tree.getroot()
    glyph = copy.deepcopy(r)
    for child in list(glyph):
        if child.tag == NS + "rect":
            glyph.remove(child)
            break
    gp = os.path.join(tmp, name)
    ET.ElementTree(glyph).write(gp)
    png = gp + ".png"
    subprocess.run(["rsvg-convert", "-w", str(SIZE), "-h", str(SIZE), gp, "-o", png], check=True)
    im = Image.open(png).convert("RGBA")
    px = im.load()
    pts = [(x, y) for y in range(SIZE) for x in range(SIZE) if px[x, y][3] > 100]
    if not pts:
        bad.append((name, "no glyph ink"))
        continue
    xs = [p[0] for p in pts]; ys = [p[1] for p in pts]
    dx = ((min(xs) + max(xs)) / 2.0 - (SIZE - 1) / 2.0) / 2.0
    dy = ((min(ys) + max(ys)) / 2.0 - (SIZE - 1) / 2.0) / 2.0
    if abs(dx) > 1.0 or abs(dy) > 1.0:
        bad.append((name, f"d48=({dx:+.2f},{dy:+.2f})"))
if bad:
    print("ICON_CENTRE_FAIL:", bad)
    sys.exit(1)
print(f"ICON_CENTRE_OK count={count}")
PYEOF
echo "ICON_CLEANROOT_GATE_OK"
