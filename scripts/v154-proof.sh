#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# v154-proof.sh — owner video-review item 5: Accessibility
# page (Reduce Motion mirror, NEW Reduce Transparency /
# Increase Contrast / Differentiate Without Colour tokens,
# colour-mode + cursor/text mirrors). Proof: page renders
# light+dark with glyph, a real switch click writes
# metrics.toml, Control Hub card is opaque under Reduce
# Transparency (pixel sample vs translucent) and on-tiles
# gain checkmarks under Differentiate Without Colour.
set -e
cd "$(dirname "$0")/.."
export PATH="$HOME/.cargo/bin:$PWD/target/apt-tools/root/usr/bin:$PATH"
export LD_LIBRARY_PATH="$PWD/target/apt-tools/root/usr/lib/x86_64-linux-gnu${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}"
export CARGO_BUILD_JOBS=2 LIBRARY_PATH="$PWD/tools/lib"
export TMPDIR="$PWD/target/tmp-build"; mkdir -p "$TMPDIR"
cargo build 2>/dev/null
cargo build --examples 2>/dev/null
export PATH="$PWD/target/debug:$PATH"
OUT=docs/screenshots/v0.0.154
mkdir -p "$OUT"; rm -f "$OUT"/*.png
. "$(dirname "$0")/proof-common.sh"
export HOME="$PWD/target/v154-home-$RUN_ID"
export TMPDIR="$PWD/target/v154-tmp-$RUN_ID"
rm -rf "$HOME" "$TMPDIR"
mkdir -p "$HOME/.config/markhor" "$HOME/.local/share/applications" "$TMPDIR/run"
cp assets/applications/*.desktop "$HOME/.local/share/applications/" 2>/dev/null || true
printf 'mode = "light"\n' > "$HOME/.config/markhor/theme.toml"
export XDG_RUNTIME_DIR="$TMPDIR/run"; chmod 700 "$XDG_RUNTIME_DIR"
export SDL_AUDIODRIVER=dummy

fail() { echo "V154_FAIL: $1"; tail -20 "$TMPDIR/session.log" 2>/dev/null || true; exit 1; }
PIDS=""
cleanup() {
    for p in $PIDS; do kill "$p" 2>/dev/null || true; done
    sleep 1
    for p in $PIDS; do kill -9 "$p" 2>/dev/null || true; done
    rm -f "/tmp/.X${DISP#:}-lock" "/tmp/.X${DISP2#:}-lock"
    rm -rf "$LOCKDIR" "$HOME" "$TMPDIR" 2>/dev/null || true
}
trap cleanup EXIT

printf 'comp_mode = "on"\n' > "$HOME/.config/markhor/wm.toml"
export DISPLAY="$DISP"
Xvfb "$DISPLAY" -screen 0 1280x800x24 >"$TMPDIR/xvfb.log" 2>&1 &
PIDS="$PIDS $!"
sleep 1
eval "$(dbus-daemon --session --fork --print-address=1 --print-pid=1 | awk 'NR==1{print "DBUS_SESSION_BUS_ADDRESS="$1} NR==2{print "DBUS_PID="$1}')"
export DBUS_SESSION_BUS_ADDRESS
PIDS="$PIDS $DBUS_PID"
markhor-session >"$TMPDIR/session.log" 2>&1 &
SES_PID=$!; PIDS="$PIDS $SES_PID"
_i=0
while [ $_i -lt 60 ]; do
    grep -q "SESSION_STARTED" "$TMPDIR/session.log" 2>/dev/null && break
    sleep 0.5; _i=$((_i + 1))
done
grep -q "SESSION_STARTED" "$TMPDIR/session.log" || fail "session did not start"
sleep 2
shot() { sh scripts/ov-capture.sh "$1" 1280 800 || fail "shot $1"; [ -s "$1" ] || fail "shot $1 empty"; }

# Accessibility page, light. Sidebar must show the new
# page with a drawn glyph (no SETTINGS_GLYPH_MISSING).
markhor-settings --page accessibility >"$TMPDIR/settings.log" 2>&1 &
SET_PID=$!; PIDS="$PIDS $SET_PID"; sleep 3
kill -0 "$SET_PID" 2>/dev/null || fail "markhor-settings died"
shot "$OUT/light-accessibility.png"
grep -q "SETTINGS_GLYPH_MISSING" "$TMPDIR/settings.log" && fail "glyph missing"

# Real switch click: Reduce Transparency switch. Window
# geometry from xwininfo; content x = sidebar(232)+24,
# switch column x+300, row y=112 (window-relative).
WID=$(xdotool search --name "System Settings" 2>/dev/null | head -1)
GEO=$(xdotool getwindowgeometry "$WID" 2>/dev/null)
echo "settings geometry: $GEO"
WX=$(echo "$GEO" | sed -n 's/.*Position: \([0-9-]*\),.*/\1/p' | head -1)
WY=$(echo "$GEO" | sed -n 's/.*Position: [0-9-]*,\([0-9-]*\).*/\1/p' | head -1)
[ -n "$WX" ] && [ -n "$WY" ] || fail "settings window geometry"
xdotool mousemove $((WX + 232 + 24 + 322)) $((WY - 28 + 112 + 12)) click 1
sleep 1
grep -q "SETTINGS_A11Y reduce_transparency true" "$TMPDIR/settings.log" \
    || { cat "$TMPDIR/settings.log"; fail "switch click did not toggle reduce_transparency"; }
grep -q "reduce_transparency = true" "$HOME/.config/markhor/metrics.toml" \
    || fail "metrics.toml not written"
shot "$OUT/light-accessibility-on.png"

# Turn the other two on via metrics.toml (live reload),
# then Control Hub: opaque card + checkmarks.
printf 'reduce_transparency = true\nincrease_contrast = true\ndifferentiate_without_colour = true\n' \
    > "$HOME/.config/markhor/metrics.toml"
printf 'dnd = true\n' > "$HOME/.config/markhor/notify.toml"
sleep 1
markhor-control gui >"$TMPDIR/control.log" 2>&1 &
CC_PID=$!; PIDS="$PIDS $CC_PID"; sleep 3
shot "$OUT/light-control-a11y.png"
kill "$CC_PID" 2>/dev/null || true; sleep 1
kill "$SET_PID" 2>/dev/null || true; sleep 1

# Translucent baseline for the pixel comparison.
printf 'reduce_transparency = false\nincrease_contrast = false\ndifferentiate_without_colour = false\n' \
    > "$HOME/.config/markhor/metrics.toml"
sleep 1
markhor-control gui >"$TMPDIR/control2.log" 2>&1 &
CC_PID=$!; PIDS="$PIDS $CC_PID"; sleep 3
shot "$OUT/light-control-baseline.png"
kill "$CC_PID" 2>/dev/null || true; sleep 1

python3 - "$OUT" <<'PYEOF'
import sys
from PIL import Image
out = sys.argv[1]
a = Image.open(f"{out}/light-control-a11y.png").convert("RGB")
b = Image.open(f"{out}/light-control-baseline.png").convert("RGB")
# CC panel is top-right; sample a grid over the card area
# and require a real pixel difference (opaque vs frosted
# tint over wallpaper + checkmarks).
diff = 0; total = 0
for y in range(40, 420, 4):
    for x in range(880, 1260, 4):
        total += 1
        pa, pb = a.getpixel((x, y)), b.getpixel((x, y))
        if sum(abs(pa[i] - pb[i]) for i in range(3)) > 30:
            diff += 1
print(f"CC_A11Y_PIXEL_DIFF {diff}/{total}")
assert diff > total // 20, "CC barely changed under a11y tokens"
PYEOF

# Dark page.
printf 'mode = "dark"\n' > "$HOME/.config/markhor/theme.toml"
printf 'reduce_transparency = true\nincrease_contrast = true\ndifferentiate_without_colour = true\n' \
    > "$HOME/.config/markhor/metrics.toml"
sleep 2
markhor-settings --page accessibility >"$TMPDIR/settings-dark.log" 2>&1 &
SET_PID=$!; PIDS="$PIDS $SET_PID"; sleep 3
shot "$OUT/dark-accessibility.png"
markhor-control gui >"$TMPDIR/control-dark.log" 2>&1 &
CC_PID=$!; PIDS="$PIDS $CC_PID"; sleep 3
shot "$OUT/dark-control-a11y.png"
kill "$CC_PID" "$SET_PID" 2>/dev/null || true; sleep 1

echo "V154_PROOF_OK"
