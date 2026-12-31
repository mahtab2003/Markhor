#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# genie-shot.sh — focused capture for the v0.0.10 genie minimise
# (item H3): full session on Xvfb :93, minimise via the WM's own
# IPC (`markhorctl wm minimise` — the same trigger daily-driver
# uses; NO coordinate clicking and NO xwininfo, both of which
# proved flaky in this environment), capture mid-animation and
# after. Slow motion comes from the animation_scale token.
set -e
cd "$(dirname "$0")/.."
export HOME=/tmp/nxapp10-home
mkdir -p "$HOME/.config/markhor" docs/screenshots/v0.0.10
printf 'comp_mode = "on"\n' > "$HOME/.config/markhor/wm.toml"  # item I5: this proof exercises the compositor; the comp-off default is asserted by context-menu-proof.sh
export PATH="$PWD/target/debug:$PWD/assets/terminal:$PATH"
printf 'magnification = true\nminimise_effect = "genie"\n' > "$HOME/.config/markhor/dock.toml"
printf 'animation_scale = 12.0\n' > "$HOME/.config/markhor/metrics.toml"
# Mirror an installed system: the Markhor .desktop files visible to
# the app scanner (the .deb puts them in /usr/share/applications;
# the dev session seeds the per-user dir instead).
mkdir -p "$HOME/.local/share/applications"
cp assets/applications/*.desktop "$HOME/.local/share/applications/" 2>/dev/null || true
for p in markhor-session markhor-wm markhor-panel markhor-dock markhor-launcher markhor-notify markhor-theme markhor-widgets markhor-stickies markhor-calculator; do pkill -x "$(printf %.15s "$p")" 2>/dev/null || true; done
sleep 1
Xvfb :93 -screen 0 1280x800x24 >/dev/null 2>&1 &
_XV=$!
sleep 1
export DISPLAY=:93
export XDG_RUNTIME_DIR=/tmp/markhor-genie-run
mkdir -p "$XDG_RUNTIME_DIR"
eval "$(dbus-daemon --session --fork --print-address=1 --print-pid=1 | awk 'NR==1{print "DBUS_SESSION_BUS_ADDRESS="$1} NR==2{print "DBUS_PID="$1}')"
markhor-session >/tmp/markhor-genie-session.log 2>&1 &
sleep 6
OV=$(timeout 5 xprop -root _MARKHOR_COMPOSITOR_OVERLAY | grep -o "0x[0-9a-f]*" | head -1)
sshot() {
    OV_ID="$OV" OV_W=1280 OV_H=800 OV_OUT="/tmp/genie-$1.rgb" target/debug/examples/ovdump >/dev/null 2>&1
    python3 - "/tmp/genie-$1.rgb" "docs/screenshots/v0.0.10/$1.png" <<'PYEOF'
import sys
from PIL import Image
d = open(sys.argv[1], 'rb').read()
Image.frombytes('RGB', (1280, 800), d, 'raw', 'BGRX').save(sys.argv[2])
PYEOF
    echo "sshot $1"
}
setsid target/debug/markhor-calculator >/dev/null 2>&1 &
sleep 3
CWID=$(timeout 5 xdotool search --name "Calculator" 2>/dev/null | head -1)
if [ -n "$CWID" ]; then timeout 5 xdotool windowactivate "$CWID" 2>/dev/null || true; fi
sleep 1
# Animation: 160 ms base x scale 6 = ~960 ms. The compositor
# paints the overlay incrementally, so a single capture can
# tear; take a burst and pick the frame that verifiably shows
# the window mid-squash (white content bbox part-shrunk).
target/debug/markhorctl wm minimise >/dev/null 2>&1 || true
for i in 1 2 3 4 5 6 7 8; do
    OV_ID="$OV" OV_W=1280 OV_H=800 OV_OUT="/tmp/genie-burst-$i.rgb" target/debug/examples/ovdump >/dev/null 2>&1 || true
    sleep 0.2
done
python3 - <<'PYEOF'
from PIL import Image
best = None
for i in range(1, 9):
    try:
        d = open(f'/tmp/genie-burst-{i}.rgb', 'rb').read()
    except OSError:
        continue
    img = Image.frombytes('RGB', (1280, 800), d, 'raw', 'BGRX')
    px = img.load()
    xs, ys = [], []
    # Calculator's territory only — the widget cards on the
    # right are also near-white and would swamp the bbox.
    for y in range(60, 700, 3):
        for x in range(60, 900, 3):
            r, g, b = px[x, y]
            if r > 235 and g > 235 and b > 235:
                xs.append(x)
                ys.append(y)
    if not xs:
        continue
    w = max(xs) - min(xs)
    h = max(ys) - min(ys)
    print(f"burst {i}: content bbox {w}x{h}")
    # Mid-squash candidates: shrunk below full size but still
    # a substantial window (not the 48 px Dock target). Keep
    # the deepest squash that still qualifies.
    if 150 <= w <= 600 and h >= 150:
        if best is None or w < best[2]:
            best = (i, img, w)
if best is None:
    print("GENIE_MID_MISS")
    raise SystemExit(1)
best[1].save('docs/screenshots/v0.0.10/genie-mid.png')
print(f"GENIE_MID_OK burst={best[0]} width={best[2]}")
PYEOF
sleep 2.5
sshot genie-done
rm -f "$HOME/.config/markhor/metrics.toml"
for p in markhor-session markhor-wm markhor-panel markhor-dock markhor-launcher markhor-notify markhor-theme markhor-widgets markhor-stickies markhor-calculator; do pkill -x "$(printf %.15s "$p")" 2>/dev/null || true; done
kill $_XV 2>/dev/null || true
echo "GENIE_SHOT_DONE"
