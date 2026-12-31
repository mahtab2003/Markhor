#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# menu-proof.sh — item N5 proof.
#
# On a session under Xvfb :95:
#   1. Focus markhor-notes: its published menu tree must be readable
#      from _MARKHOR_APP_MENU on its window, and the panel must have
#      logged PANEL_APP_MENUS for it.
#   2. Dispatch File ▸ New the way the panel does (a
#      _MARKHOR_MENU_ACTION ClientMessage) and assert a note is
#      created in the store.
#   3. Focus Firefox and Quit it from the panel's app-name
#      menu (a real click on the real dropdown): the window
#      must close and the panel must log PANEL_QUIT.
set -e
cd "$(dirname "$0")/.."
export PATH="$HOME/.cargo/bin:$PATH"
export CARGO_BUILD_JOBS=2 LIBRARY_PATH="$PWD/tools/lib"
cargo build 2>/dev/null
cargo build --examples 2>/dev/null || true
export PATH="$PWD/target/debug:$PWD/assets/terminal:$PWD/tools/firefox:$PATH"
mkdir -p docs/screenshots/v0.0.12

export HOME=/tmp/markhor-menu-home
rm -rf "$HOME"
mkdir -p "$HOME/.config/markhor" "$HOME/.local/share/applications" "$HOME/.local/share/markhor/notes"
cp assets/applications/*.desktop "$HOME/.local/share/applications/" 2>/dev/null || true
printf '# Existing\nHello\n' > "$HOME/.local/share/markhor/notes/Existing.md"
for p in markhor-session markhor-wm markhor-panel markhor-dock markhor-launcher markhor-notify markhor-theme markhor-widgets markhor-notes firefox; do pkill -x "$(printf %.15s "$p")" 2>/dev/null || true; done
sleep 1

Xvfb :95 -screen 0 1280x800x24 >/dev/null 2>&1 &
_XV=$!
trap 'for p in markhor-session markhor-wm markhor-panel markhor-dock markhor-launcher markhor-notify markhor-theme markhor-widgets markhor-notes firefox; do pkill -x "$(printf %.15s "$p")" 2>/dev/null || true; done; kill $_XV 2>/dev/null || true' EXIT
sleep 1
export DISPLAY=:95
export XDG_RUNTIME_DIR=/tmp/markhor-menu-run
mkdir -p "$XDG_RUNTIME_DIR"
# dbus-daemon refuses a runtime dir writable by others; the
# default umask here leaves it 0770, so tighten it first.
chmod 700 "$XDG_RUNTIME_DIR"
eval "$(dbus-daemon --session --fork --print-address=1 --print-pid=1 | awk 'NR==1{print "DBUS_SESSION_BUS_ADDRESS="$1} NR==2{print "DBUS_PID="$1}')"
export DBUS_SESSION_BUS_ADDRESS DBUS_PID
markhor-session >/tmp/markhor-menu-session.log 2>&1 &
sleep 6
grep -q "SESSION_STARTED" /tmp/markhor-menu-session.log || { echo "MENU_FAIL: session did not start"; tail -5 /tmp/markhor-menu-session.log; exit 1; }

# 1. markhor-notes publishes its menu tree.
markhor-notes >/dev/null 2>&1 &
sleep 2
NWIN=""
for i in 1 2 3 4 5; do
    NWIN=$(xdotool search --class markhor-notes 2>/dev/null | head -1)
    [ -n "$NWIN" ] && break
    sleep 1
done
[ -n "$NWIN" ] || { echo "MENU_FAIL: no markhor-notes window"; exit 1; }
xdotool windowactivate "$NWIN"
sleep 1.5
xprop -id "$NWIN" _MARKHOR_APP_MENU | grep -q "New Note" || { echo "MENU_FAIL: _MARKHOR_APP_MENU missing File/New Note"; xprop -id "$NWIN" _MARKHOR_APP_MENU; exit 1; }
echo "MENU_PUBLISH_OK win=$NWIN"
grep -q "PANEL_APP_MENUS app=Notes" /tmp/markhor-menu-session.log || { echo "MENU_FAIL: panel did not read the menus"; grep PANEL_APP /tmp/markhor-menu-session.log | tail -3; exit 1; }
echo "MENU_PANEL_READ_OK"

# 2. File ▸ New (menu 0, item 0) creates a note in the store.
BEFORE=$(ls "$HOME/.local/share/markhor/notes/"*.md 2>/dev/null | wc -l)
target/debug/examples/menu_action "$NWIN" 0 0
sleep 2
AFTER=$(ls "$HOME/.local/share/markhor/notes/"*.md 2>/dev/null | wc -l)
[ "$AFTER" = "$((BEFORE + 1))" ] || { echo "MENU_FAIL: note count $BEFORE -> $AFTER (expected +1)"; ls "$HOME/.local/share/markhor/notes/"; exit 1; }
echo "MENU_FILE_NEW_OK notes=$BEFORE->$AFTER"
DISPLAY=:95 RD_OUT=/tmp/menu-notes.rgb target/debug/examples/rootdump >/dev/null 2>&1
python3 -c "
from PIL import Image
d = open('/tmp/menu-notes.rgb', 'rb').read()
Image.frombytes('RGB', (1280, 800), d, 'raw', 'BGRX').save('docs/screenshots/v0.0.12/menu-notes.png')
"

# 3. Firefox: Quit from the panel's app-name menu (real click).
firefox >/dev/null 2>&1 &
sleep 4
FWIN=""
for i in 1 2 3 4 5 6; do
    FWIN=$(xdotool search --class Firefox 2>/dev/null | head -1)
    [ -n "$FWIN" ] && break
    sleep 2
done
[ -n "$FWIN" ] || { echo "MENU_FAIL: no Firefox window"; exit 1; }
xdotool windowactivate "$FWIN"
sleep 1.5
# App-name title: logo (panel_padding 12 + 34 wide) + 6 gap.
xdotool mousemove 72 14 click 1
sleep 1
grep -q "PANEL_MENU_GEOM" /tmp/markhor-menu-session.log || { echo "MENU_FAIL: panel menu did not open"; exit 1; }
DISPLAY=:95 RD_OUT=/tmp/menu-firefox.rgb target/debug/examples/rootdump >/dev/null 2>&1
python3 -c "
from PIL import Image
d = open('/tmp/menu-firefox.rgb', 'rb').read()
Image.frombytes('RGB', (1280, 800), d, 'raw', 'BGRX').save('docs/screenshots/v0.0.12/menu-firefox.png')
"
# Quit is the LAST item: its row centre is the card bottom minus
# menu_padding_y (5) minus half a menu item (13).
GEOM=$(grep "PANEL_MENU_GEOM" /tmp/markhor-menu-session.log | tail -1)
CARD_X=$(echo "$GEOM" | sed 's/.*card_x=\([0-9]*\).*/\1/')
CARD_Y=$(echo "$GEOM" | sed 's/.*card_y=\([0-9]*\).*/\1/')
CARD_W=$(echo "$GEOM" | sed 's/.*card_w=\([0-9]*\).*/\1/')
CARD_H=$(echo "$GEOM" | sed 's/.*card_h=\([0-9]*\).*/\1/')
QX=$((CARD_X + CARD_W / 2))
QY=$((CARD_Y + CARD_H - 5 - 13))
xdotool mousemove $QX $QY click 1
sleep 2
if xdotool search --class Firefox 2>/dev/null | grep -q .; then
    echo "MENU_FAIL: Firefox window still open after panel Quit"
    exit 1
fi
grep -q "PANEL_QUIT" /tmp/markhor-menu-session.log || { echo "MENU_FAIL: no PANEL_QUIT log line"; exit 1; }
echo "MENU_PANEL_QUIT_OK"
echo "MENU_PROOF_OK"
