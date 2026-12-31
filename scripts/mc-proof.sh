#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# mc-proof.sh — item N6 proof.
#
# On a session under Xvfb :94 with two app windows, exercises
# every Mission Deck interaction against the geometry
# draw_mission_control() lays out (1280x800: 300x200 tiles in
# a 3-column grid, pills of 92x30 at panel_height+10):
#   1. open MC (tiles + pills render)
#   2. hover × on a tile closes that window, MC stays open
#   3. "+" adds a Space (_NET_NUMBER_OF_DESKTOPS grows)
#   4. hover × on the new empty Space removes it again
#   5. drag the remaining thumbnail onto Space 2's pill moves
#      the window there (MC_MOVED, _NET_WM_DESKTOP == 1)
#   6. click the thumbnail activates the window and exits MC
set -e
cd "$(dirname "$0")/.."
export PATH="$HOME/.cargo/bin:$PATH"
export CARGO_BUILD_JOBS=2 LIBRARY_PATH="$PWD/tools/lib"
cargo build 2>/dev/null
cargo build --examples 2>/dev/null || true
export PATH="$PWD/target/debug:$PWD/assets/terminal:$PATH"
mkdir -p docs/screenshots/v0.0.12

export HOME=/tmp/markhor-mc-home
rm -rf "$HOME"
mkdir -p "$HOME/.config/markhor" "$HOME/.local/share/applications" "$HOME/.local/share/markhor/notes"
cp assets/applications/*.desktop "$HOME/.local/share/applications/" 2>/dev/null || true
printf '# Test\nHello\n' > "$HOME/.local/share/markhor/notes/Test.md"
for p in markhor-session markhor-wm markhor-panel markhor-dock markhor-launcher markhor-notify markhor-theme markhor-widgets markhor-notes markhor-calculator; do pkill -x "$(printf %.15s "$p")" 2>/dev/null || true; done
sleep 1

Xvfb :94 -screen 0 1280x800x24 >/dev/null 2>&1 &
_XV=$!
trap 'for p in markhor-session markhor-wm markhor-panel markhor-dock markhor-launcher markhor-notify markhor-theme markhor-widgets markhor-notes markhor-calculator; do pkill -x "$(printf %.15s "$p")" 2>/dev/null || true; done; kill $_XV 2>/dev/null || true' EXIT
sleep 1
export DISPLAY=:94
export XDG_RUNTIME_DIR=/tmp/markhor-mc-run
mkdir -p "$XDG_RUNTIME_DIR"
# dbus-daemon refuses a runtime dir writable by others; the
# default umask here leaves it 0770, so tighten it first.
chmod 700 "$XDG_RUNTIME_DIR"
eval "$(dbus-daemon --session --fork --print-address=1 --print-pid=1 | awk 'NR==1{print "DBUS_SESSION_BUS_ADDRESS="$1} NR==2{print "DBUS_PID="$1}')"
export DBUS_SESSION_BUS_ADDRESS DBUS_PID
markhor-session >/tmp/markhor-mc-session.log 2>&1 &
sleep 6
grep -q "SESSION_STARTED" /tmp/markhor-mc-session.log || { echo "MC_FAIL: session did not start"; tail -5 /tmp/markhor-mc-session.log; exit 1; }

markhor-notes >/dev/null 2>&1 &
markhor-calculator >/dev/null 2>&1 &
sleep 3
NWIN=$(xdotool search --class markhor-notes 2>/dev/null | head -1)
CWIN=$(xdotool search --class markhor-calculator 2>/dev/null | head -1)
[ -n "$NWIN" ] && [ -n "$CWIN" ] || { echo "MC_FAIL: app windows missing notes=$NWIN calc=$CWIN"; exit 1; }
echo "MC windows notes=$NWIN calc=$CWIN"

mc_shot() {
    DISPLAY=:94 RD_OUT=/tmp/mc-$1.rgb target/debug/examples/rootdump >/dev/null 2>&1
    python3 -c "
from PIL import Image
d = open('/tmp/mc-$1.rgb', 'rb').read()
Image.frombytes('RGB', (1280, 800), d, 'raw', 'BGRX').save('docs/screenshots/v0.0.12/mc-$1.png')
"
}
mc_open() {
    xwininfo -root -tree | grep -q "markhor-mission-control" || { echo "MC_FAIL: mission control not open ($1)"; exit 1; }
}

# 1. Open MC.
markhorctl wm mission-control >/dev/null 2>&1
sleep 2
mc_open "open"
mc_shot open
echo "MC_OPEN_OK"

# 2. Hover × on the Notes tile closes Notes; MC stays open.
# Tile order follows _NET_CLIENT_LIST_STACKING (focus timing
# makes it nondeterministic), so compute the Notes tile index:
# 2 tiles centred at gx=326, tile 300x200, gap 28, gy=305.
NOTES_TILE=$(python3 -c "
import subprocess
out = subprocess.check_output(['xprop','-root','_NET_CLIENT_LIST_STACKING'], text=True)
ids = [int(x, 16) for x in out.split('#')[-1].replace(',',' ').split()]
pair = [i for i in ids if i in ($NWIN, $CWIN)]
print(pair.index($NWIN) if $NWIN in pair else 0)")
BADGE_X=$((326 + NOTES_TILE * 328 + 10))
HOVER_X=$((326 + NOTES_TILE * 328 + 150))
echo "MC notes tile=$NOTES_TILE badge_x=$BADGE_X"
xdotool mousemove $HOVER_X 400 sleep 0.5
xdotool mousemove $BADGE_X 315 sleep 0.5
xdotool click 1
sleep 1.5
if xdotool search --class markhor-notes 2>/dev/null | grep -q .; then
    echo "MC_FAIL: Notes window still open after tile x"
    exit 1
fi
grep -q "MC_CLOSE_WIN" /tmp/markhor-mc-session.log || { echo "MC_FAIL: no MC_CLOSE_WIN"; exit 1; }
mc_open "after tile close"
mc_shot after-close
echo "MC_TILE_CLOSE_OK"

# 3. "+" adds a Space (4 desktops: pills start at x=414, + at 822).
xdotool mousemove 844 53 click 1
sleep 1.5
N=$(xprop -root _NET_NUMBER_OF_DESKTOPS | grep -o "[0-9]*$")
[ "$N" = "5" ] || { echo "MC_FAIL: desktops=$N after + (expected 5)"; exit 1; }
grep -q "MC_SPACE_ADDED count=5" /tmp/markhor-mc-session.log || { echo "MC_FAIL: no MC_SPACE_ADDED"; exit 1; }
mc_open "after add"
mc_shot after-add
echo "MC_SPACE_ADD_OK"

# 4. Hover × on the new empty Space 5 (pill at 771, badge at 860,41) removes it.
xdotool mousemove 817 53 sleep 0.5
xdotool mousemove 860 41 click 1
sleep 1.5
N=$(xprop -root _NET_NUMBER_OF_DESKTOPS | grep -o "[0-9]*$")
[ "$N" = "4" ] || { echo "MC_FAIL: desktops=$N after remove (expected 4)"; exit 1; }
grep -q "MC_SPACE_REMOVED index=4 count=4" /tmp/markhor-mc-session.log || { echo "MC_FAIL: no MC_SPACE_REMOVED"; grep MC_SPACE /tmp/markhor-mc-session.log | tail -3; exit 1; }
mc_open "after remove"
mc_shot after-remove
echo "MC_SPACE_REMOVE_OK"

# 5. Drag the Calculator tile (only tile left, centred at 490,305) onto
# Space 2's pill (pill 2 centre: 414+92+10+46 = 562, y=53).
xdotool mousemove 600 400 sleep 0.5 mousedown 1
sleep 0.5
xdotool mousemove 580 360 sleep 0.5
xdotool mousemove 560 250 sleep 0.5
xdotool mousemove 562 120 sleep 0.5
xdotool mousemove 562 53 sleep 0.8
xdotool mouseup 1
sleep 1.5
grep -q "MC_MOVED" /tmp/markhor-mc-session.log || { echo "MC_FAIL: no MC_MOVED after drag"; exit 1; }
D=$(xprop -id "$CWIN" _NET_WM_DESKTOP | grep -o "[0-9]*$")
[ "$D" = "1" ] || { echo "MC_FAIL: calculator desktop=$D (expected 1)"; exit 1; }
mc_open "after drag"
mc_shot after-drag
echo "MC_DRAG_MOVE_OK"

# 6. Click a thumbnail activates + exits: MC is still showing
# Space 1 (now empty — the Calculator moved). Leave MC, switch
# to Space 2, reopen MC there, and click the Calculator tile.
xdotool key Escape
sleep 1
markhorctl wm space 1 >/dev/null 2>&1
sleep 1
markhorctl wm mission-control >/dev/null 2>&1
sleep 2
mc_open "on space 2"
mc_shot on-space2
# The Calculator tile is again centred at 490,305 (only window on Space 2).
xdotool mousemove 640 400 click 1
sleep 1.5
if xwininfo -root -tree | grep -q "markhor-mission-control"; then
    echo "MC_FAIL: mission control still open after tile click"
    exit 1
fi
# xprop prints the active window in hex, xdotool in decimal —
# compare numerically, not as strings.
ACTIVE=$(xprop -root _NET_ACTIVE_WINDOW | grep -o "0x[0-9a-f]*" | head -1)
ACTIVE_DEC=$(printf "%d" "$ACTIVE")
[ "$ACTIVE_DEC" = "$CWIN" ] || { echo "MC_FAIL: active=$ACTIVE ($ACTIVE_DEC) calc=$CWIN after tile click"; exit 1; }
echo "MC_CLICK_ACTIVATE_OK"
echo "MC_PROOF_OK"
