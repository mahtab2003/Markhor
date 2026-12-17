#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# v0.0.5 compositor repaint proof (regression gate for the old
# black-screen bug): the overlay must contain REAL pixels for the
# panel, the dock and a framed client; _MARKHOR_DAMAGE_COUNT must advance
# when a client redraws; and a small client update must produce a
# REGION-scoped paint (last paint area << full screen), proving the
# damage-region path works.
#
# v0.0.55 harness fix: the overlay capture used `xwd | convert`,
# which mis-parses the 24bpp overlay XWD (bpp=24 vs bpl=5120 —
# the same defect crates/markhor-x11/examples/ovdump.rs documents):
# panel/Dock/client survived, but the wallpaper and the frame
# titlebar read back pure black, so the close-light assertion
# failed on a healthy desktop (proven: GetImage of the same
# overlay in the same session shows close=#FF5F57 and the
# wallpaper). Capture now goes through ovdump (GetImage), the
# path every v0.0.53+ proof uses. Assertions unchanged, plus a
# wallpaper pixel so a black root can never pass silently.
# Also modernised to proof-common single-flight + PID-scoped
# cleanup (was: fixed display :96, name-based pkill).
set -e
cd "$(dirname "$0")/.."
export PATH="$HOME/.cargo/bin:$PATH"
export CARGO_BUILD_JOBS=2 LIBRARY_PATH="$PWD/tools/lib"
export TMPDIR="$PWD/target/tmp-build"; mkdir -p "$TMPDIR"
cargo build 2>/dev/null
cargo build --examples 2>/dev/null
export PATH="$PWD/target/debug:$PATH"
. "$(dirname "$0")/proof-common.sh"
export HOME="$PWD/target/comp-repaint-home-$RUN_ID"
export XDG_RUNTIME_DIR="$PWD/target/comp-repaint-run-$RUN_ID"
rm -rf "$HOME" "$XDG_RUNTIME_DIR"
mkdir -p "$HOME/.config/markhor" "$XDG_RUNTIME_DIR"; chmod 700 "$XDG_RUNTIME_DIR"
printf 'comp_mode = "on"\n' > "$HOME/.config/markhor/wm.toml"
printf 'components = ["markhor-theme", "markhor-wm", "markhor-panel", "markhor-dock"]\n' > "$HOME/.config/markhor/session.toml"

Xvfb $DISP -screen 0 1280x800x24 >"$TMPDIR/comp-repaint-xvfb.log" 2>&1 &
XVFB_PID=$!
SES_PID=""; TERM_PID=""
cleanup() {
    if [ -n "$SES_PID" ]; then
        for c in $(pgrep -P "$SES_PID" 2>/dev/null || true); do
            kill "$c" 2>/dev/null || true
        done
        kill "$SES_PID" 2>/dev/null || true
    fi
    [ -n "$TERM_PID" ] && kill "$TERM_PID" 2>/dev/null || true
    kill "$XVFB_PID" 2>/dev/null || true
    rm -rf "$LOCKDIR" "$HOME" "$XDG_RUNTIME_DIR" 2>/dev/null || true
    true
}
trap cleanup EXIT
sleep 1
export DISPLAY=$DISP

markhor-session >"$TMPDIR/comp-repaint-session.log" 2>&1 &
SES_PID=$!
sleep 4
grep -q "SESSION_STARTED" "$TMPDIR/comp-repaint-session.log"
[ "$(xprop -root _MARKHOR_COMPOSITOR | grep -o '= 1')" = "= 1" ] || { echo "COMP_FAIL: compositor off"; exit 1; }
OV=$(xprop -root _MARKHOR_COMPOSITOR_OVERLAY | grep -o "0x[0-9a-f]*" | head -1)

xfce4-terminal >/dev/null 2>&1 &
TERM_PID=$!
sleep 3

sh scripts/ov-capture.sh docs/screenshots/comp-repaint-overlay.png
PC=$(convert docs/screenshots/comp-repaint-overlay.png -crop 1280x28+0+0 +repage -format "%k" info:)
[ "$PC" -gt 10 ] || { echo "COMP_FAIL: panel region flat (colors=$PC)"; exit 1; }
DC=$(convert docs/screenshots/comp-repaint-overlay.png -crop 420x80+430+715 +repage -format "%k" info:)
[ "$DC" -gt 20 ] || { echo "COMP_FAIL: dock region flat (colors=$DC)"; exit 1; }
WP=$(convert docs/screenshots/comp-repaint-overlay.png -format "%[pixel:p{1100,400}]" info:)
echo "wallpaper_pixel=$WP"
[ "$WP" != "srgb(0,0,0)" ] || { echo "COMP_FAIL: root wallpaper black"; exit 1; }
TWID=$(xdotool search --name "Terminal -" | head -1)
FX=$(xwininfo -id "$TWID" | awk '/Absolute upper-left X/ {print $4}')
FY=$(xwininfo -id "$TWID" | awk '/Absolute upper-left Y/ {print $4}')
PX=$((FX + 17))
PY=$((FY - 28 + 14))
PIX=$(convert docs/screenshots/comp-repaint-overlay.png -format "%[pixel:p{$PX,$PY}]" info:)
echo "panel_colors=$PC dock_colors=$DC close_light_pixel=$PIX at ($PX,$PY)"
echo "$PIX" | grep -qE "srgb\((1[5-9][0-9]|2[0-5][0-9])," || { echo "COMP_FAIL: close light not red ($PIX)"; exit 1; }

D1=$(xprop -root _MARKHOR_DAMAGE_COUNT | grep -o "[0-9]*$")
xdotool windowfocus "$TWID" 2>/dev/null || xdotool windowactivate "$TWID" 2>/dev/null || true
sleep 0.3
xdotool type "echo damage-check"
sleep 1.5
D2=$(xprop -root _MARKHOR_DAMAGE_COUNT | grep -o "[0-9]*$")
[ "$D2" -gt "$D1" ] || { echo "COMP_FAIL: damage count did not advance ($D1 -> $D2)"; exit 1; }
echo "damage advanced: $D1 -> $D2"

sleep 1
AREA=$(xprop -root _MARKHOR_LAST_PAINT_AREA | grep -o "[0-9]*$")
echo "last_paint_area=$AREA (full screen = 1024000)"
[ "$AREA" -gt 0 ] || { echo "COMP_FAIL: no paint area published"; exit 1; }
[ "$AREA" -lt 400000 ] || { echo "COMP_FAIL: paint was not region-scoped (area=$AREA)"; exit 1; }
echo "COMP_REPAINT_PROOF_OK"
