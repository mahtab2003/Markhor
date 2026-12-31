#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# v018-proof.sh — comp-on Dock slab (D1) + widget right-edge
# clip (D2) proofs, from the v0.0.17 demo-video recording.
#
# D1 root cause: the Dock's BOUNDING shape (bar + 20px halo)
# clips DRAWING as well as display on the bare server, so the
# opaque wallpaper backdrop painted into the popup margin
# during the startup race (comp_off() true before markhor-wm
# published _MARKHOR_COMPOSITOR) could never be cleared by later
# present()s, and the compositor painted the full pixmap
# ignoring the shape — a frosted slab around the Dock
# whenever a window sat under it or the wallpaper changed.
# Fixes: compositor masks each source by its bounding shape
# (source picture clips are ineffective on this server) and
# expands shaped-window damage to the full bbox (XDamage is
# shape-clipped, so the margin never repainted);
# Dock presents with the shape dropped comp-on and redraws
# once after startup; Dock window clamped to the screen.
#
# D2: widget windows (card + full margin) extended 52px past
# the right screen edge; clamped on-screen, plus the same
# forced post-startup rebuild as the Dock.
#
# Proof: comp-on 1920x1080, Files open under the Dock,
# light -> dark -> light. The Dock-margin point above the
# bar must show the Files body / current wallpaper, never
# the stale light backdrop (164,201,189); widget card right
# edge + margin must render inside the screen in both
# appearances; window geometry must be on-screen.
set -e
cd "$(dirname "$0")/.."
export PATH="$HOME/.cargo/bin:$PATH"
export CARGO_BUILD_JOBS=2 LIBRARY_PATH="$PWD/tools/lib"
cargo build 2>/dev/null
cargo build --examples 2>/dev/null || true
export PATH="$PWD/target/debug:$PWD/assets/terminal:$PATH"
mkdir -p docs/screenshots/v0.0.18
. "$(dirname "$0")/proof-common.sh"

export HOME=/tmp/markhor-v018p-home-$RUN_ID
rm -rf "$HOME"
mkdir -p "$HOME/.config/markhor" "$HOME/.local/share/applications" "$HOME/Desktop" "$HOME/Documents"
cp assets/applications/*.desktop "$HOME/.local/share/applications/" 2>/dev/null || true
export XDG_RUNTIME_DIR=/tmp/markhor-v018p-run-$RUN_ID
mkdir -p "$XDG_RUNTIME_DIR"; chmod 700 "$XDG_RUNTIME_DIR"
eval "$(dbus-daemon --session --fork --print-address=1 --print-pid=1 | awk 'NR==1{print "DBUS_SESSION_BUS_ADDRESS="$1} NR==2{print "DBUS_PID="$1}')"
export DBUS_SESSION_BUS_ADDRESS DBUS_PID

cleanup() {
    for p in markhor-session markhor-wm markhor-panel markhor-dock markhor-launcher markhor-notify markhor-theme markhor-widgets markhor-files; do
        pkill -x "$(printf %.15s "$p")" 2>/dev/null || true
    done
    [ -n "${DBUS_PID:-}" ] && kill $DBUS_PID 2>/dev/null || true
    [ -n "${_XV:-}" ] && kill $_XV 2>/dev/null || true
    rm -rf "$LOCKDIR" 2>/dev/null || true
}
trap cleanup EXIT

cap() { # $1 name — compositor overlay capture 1920x1080
    _ov=$(xprop -root _MARKHOR_COMPOSITOR_OVERLAY 2>/dev/null | grep -o "0x[0-9a-f]*" | head -1)
    OV_ID="$_ov" OV_W=1920 OV_H=1080 OV_OUT="/tmp/v018p-$RUN_ID-$1.rgb" \
        target/debug/examples/ovdump >/dev/null 2>&1
    python3 -c "
from PIL import Image
d = open('/tmp/v018p-$RUN_ID-$1.rgb','rb').read()
Image.frombytes('RGB', (1920,1080), d, 'raw', 'BGRX').save('docs/screenshots/v0.0.18/$1.png')
"
    rm -f "/tmp/v018p-$RUN_ID-$1.rgb"
}

printf 'comp_mode = "on"\n' > "$HOME/.config/markhor/wm.toml"
printf 'mode = "light"\n' > "$HOME/.config/markhor/theme.toml"
printf 'widgets = ["clock", "calendar", "weather", "reminders", "upnext"]\n' \
    > "$HOME/.config/markhor/widgets.toml"
Xvfb $DISP -screen 0 1920x1080x24 >/dev/null 2>&1 &
_XV=$!
sleep 1
export DISPLAY=$DISP
markhor-session >/tmp/markhor-v018p-session-$RUN_ID.log 2>&1 &
sleep 8
grep -q "COMP_DECISION comp=on" /tmp/markhor-v018p-session-$RUN_ID.log \
    || { echo "V018_FAIL: not comp-on"; exit 1; }

# Geometry: Dock + widget windows fully on-screen.
xwininfo -root -tree > /tmp/v018p-$RUN_ID-tree.txt
python3 - <<'PYEOF'
import re, os
tree = open(f"/tmp/v018p-{os.environ['RUN_ID']}-tree.txt").read()
for name in ["markhor-dock", "markhor-widget-clock", "markhor-widget-calendar"]:
    m = re.search(rf'"{name}": \(\)\s+(\d+)x(\d+)\+(-?\d+)\+(-?\d+)', tree)
    assert m, f"{name} window not found"
    w, h, x, y = map(int, m.groups())
    print(f"GEOM {name} {w}x{h}+{x}+{y} right={x+w} bottom={y+h}")
    assert x + w <= 1920, f"{name} extends past right edge ({x+w})"
    if name == "markhor-dock":
        assert y + h <= 1080, f"dock extends past bottom ({y+h})"
print("V018_GEOMETRY_OK")
PYEOF

cap light-desktop
# Files open under the Dock (the slab's reveal condition).
setsid env MARKHOR_FILES_GEOMETRY=240,90,1440,880 markhor-files >/tmp/v018p-$RUN_ID-files.log 2>&1 &
sleep 4
cap light-files
printf 'mode = "dark"\n' > "$HOME/.config/markhor/theme.toml"
sleep 4
cap dark-files
pkill -x markhor-files 2>/dev/null || true
sleep 1
cap dark-desktop
printf 'mode = "light"\n' > "$HOME/.config/markhor/theme.toml"
sleep 4
cap light2-desktop

python3 - <<'PYEOF'
from PIL import Image
STALE = (164, 201, 189)  # light wallpaper backdrop (the slab)
def px(name, x, y):
    return Image.open(f"docs/screenshots/v0.0.18/{name}.png").convert("RGB").getpixel((x, y))
def close(a, b, tol=24):
    return all(abs(a[i] - b[i]) <= tol for i in range(3))

# D1: Dock margin point (750,945) is inside the Dock window
# (722..1198 x 932..1080), outside its bounding shape, over
# the Files window / wallpaper. It must never be the stale
# light backdrop once the scene under it changes.
for name, want in [("light-files", "files body"), ("dark-files", "dark files body")]:
    p = px(name, 750, 945)
    print(f"D1 {name} dock-margin={p} (want {want})")
    assert not close(p, STALE), f"{name}: stale slab at Dock margin {p}"
assert sum(px("dark-files", 750, 945)) < 160, "dark-files margin not dark"
p = px("dark-desktop", 750, 945)
print(f"D1 dark-desktop dock-margin={p} (want dark wallpaper)")
assert sum(p) < 420 and not close(p, STALE), f"dark-desktop stale slab {p}"
# Dock card itself present (icon row ink) in both modes.
for name in ["light-files", "dark-files", "dark-desktop", "light2-desktop"]:
    img = Image.open(f"docs/screenshots/v0.0.18/{name}.png").convert("RGB")
    ink = sum(1 for y in range(1000, 1070) for x in range(790, 1130)
              if max(img.getpixel((x, y))) > 90)
    print(f"D1 {name} dock-icon-ink={ink}")
    assert ink > 800, f"{name}: Dock icons missing"
print("V018_DOCK_SLAB_OK")

# D2: widget card right edge (card 1662..1898) + margin to
# the screen edge render correctly in both appearances:
# card pixel inside the right edge, wallpaper (not stale
# light backdrop, not card colour) at the extreme edge.
for name, dark in [("light-desktop", False), ("dark-desktop", True),
                   ("light2-desktop", False)]:
    card = px(name, 1890, 90)
    edge = px(name, 1916, 90)
    print(f"D2 {name} widget-card-r={card} edge={edge}")
    if dark:
        assert sum(card) < 300, f"{name}: widget card not dark at right edge {card}"
        assert not close(edge, STALE) and sum(edge) < 500, \
            f"{name}: stale/clipped margin at right edge {edge}"
    else:
        assert sum(card) > 600, f"{name}: widget card missing at right edge {card}"
    assert card != edge, f"{name}: card runs into screen edge (clipped)"
print("V018_WIDGET_EDGE_OK")
PYEOF

echo "V018_PROOF_OK"
