#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# keybind-proof.sh — item N8 proof.
#
# On a session under Xvfb :93:
#   1. Open Settings → Keyboard → Shortcuts, click the
#      Terminal binding, press Ctrl+Alt+M: Settings must log
#      KEYBIND_SET and keybindings.toml must carry the new
#      binding (the WM drops its grabs while capturing, so
#      the chord reaches Settings).
#   2. Press Ctrl+Alt+M again: the WM fires the rebound
#      action and a terminal window maps.
#   3. Restore Defaults in Settings: the file returns to
#      ctrl+alt+t, and pressing it opens a terminal too.
set -e
cd "$(dirname "$0")/.."
export PATH="$HOME/.cargo/bin:$PATH"
export CARGO_BUILD_JOBS=2 LIBRARY_PATH="$PWD/tools/lib"
cargo build 2>/dev/null
cargo build --examples 2>/dev/null || true
export PATH="$PWD/target/debug:$PWD/assets/terminal:$PATH"
mkdir -p docs/screenshots/v0.0.12

export HOME=/tmp/markhor-keybind-home
rm -rf "$HOME"
mkdir -p "$HOME/.config/markhor" "$HOME/.local/share/applications"
cp assets/applications/*.desktop "$HOME/.local/share/applications/" 2>/dev/null || true
for p in markhor-session markhor-wm markhor-panel markhor-dock markhor-launcher markhor-notify markhor-theme markhor-widgets markhor-settings xfce4-terminal; do pkill -x "$(printf %.15s "$p")" 2>/dev/null || true; done
sleep 1

Xvfb :93 -screen 0 1280x800x24 >/dev/null 2>&1 &
_XV=$!
trap 'for p in markhor-session markhor-wm markhor-panel markhor-dock markhor-launcher markhor-notify markhor-theme markhor-widgets markhor-settings xfce4-terminal; do pkill -x "$(printf %.15s "$p")" 2>/dev/null || true; done; kill $_XV 2>/dev/null || true' EXIT
sleep 1
export DISPLAY=:93
export XDG_RUNTIME_DIR=/tmp/markhor-keybind-run
mkdir -p "$XDG_RUNTIME_DIR"
# dbus-daemon refuses a runtime dir writable by others; the
# default umask here leaves it 0770, so tighten it first.
chmod 700 "$XDG_RUNTIME_DIR"
eval "$(dbus-daemon --session --fork --print-address=1 --print-pid=1 | awk 'NR==1{print "DBUS_SESSION_BUS_ADDRESS="$1} NR==2{print "DBUS_PID="$1}')"
export DBUS_SESSION_BUS_ADDRESS DBUS_PID
markhor-session >/tmp/markhor-keybind-session.log 2>&1 &
sleep 6
grep -q "SESSION_STARTED" /tmp/markhor-keybind-session.log || { echo "KEYBIND_FAIL: session did not start"; tail -5 /tmp/markhor-keybind-session.log; exit 1; }
grep -q "KEYBINDS_LOADED count=20" /tmp/markhor-keybind-session.log || { echo "KEYBIND_FAIL: WM did not load 20 bindings"; grep KEYBIND /tmp/markhor-keybind-session.log | tail -3; exit 1; }
echo "KEYBINDS_LOADED_OK"

markhor-settings --page keyboard >/tmp/markhor-keybind-settings.log 2>&1 &
sleep 3
# The Settings window's WM_CLASS is markhor-settings/Settings; match
# on its title, which is unambiguous.
SWIN=$(xdotool search --name "System Settings" 2>/dev/null | head -1)
[ -n "$SWIN" ] || { echo "KEYBIND_FAIL: no settings window"; exit 1; }
xdotool windowactivate "$SWIN"
sleep 1
# Terminal is action index 6: row 3, column 0. Content starts
# at sidebar (200) + 24; col width 272; button at +144..+272.
# Window-relative coords (the app draws from its own origin).
xdotool mousemove --window "$SWIN" 432 294 click 1
sleep 2
grep -q "KEYBIND_CAPTURE_START action=terminal" /tmp/markhor-keybind-settings.log || { echo "KEYBIND_FAIL: capture did not start"; tail -5 /tmp/markhor-keybind-settings.log; exit 1; }
echo "KEYBIND_CAPTURE_OK"
# The WM drops its grabs while capturing (~1 s poll); then the
# chord reaches Settings.
sleep 1.5
xdotool key ctrl+alt+m
sleep 2
grep -q "KEYBIND_SET action=terminal binding=ctrl+alt+m" /tmp/markhor-keybind-settings.log || { echo "KEYBIND_FAIL: no KEYBIND_SET"; tail -5 /tmp/markhor-keybind-settings.log; exit 1; }
grep -q 'terminal = "ctrl+alt+m"' "$HOME/.config/markhor/keybindings.toml" || { echo "KEYBIND_FAIL: keybindings.toml not updated"; cat "$HOME/.config/markhor/keybindings.toml"; exit 1; }
echo "KEYBIND_REBIND_OK"
sleep 1.5
grep -q "KEYBINDS_RELOADED\|KEYBINDS_RESUMED" /tmp/markhor-keybind-session.log || { echo "KEYBIND_FAIL: WM did not re-grab"; grep KEYBIND /tmp/markhor-keybind-session.log | tail -3; exit 1; }

# 2. The new binding fires the action.
xdotool key ctrl+alt+m
sleep 3
T1=$(xdotool search --class xfce4-terminal 2>/dev/null | head -1)
[ -n "$T1" ] || { echo "KEYBIND_FAIL: rebound ctrl+alt+m did not open a terminal"; exit 1; }
echo "KEYBIND_FIRES_OK term=$T1 count=$(xdotool search --class xfce4-terminal 2>/dev/null | wc -l) pids=$(xdotool search --class xfce4-terminal getwindowpid %@ 2>/dev/null | tr "\n" " ")"
DISPLAY=:93 RD_OUT=/tmp/keybind-rebound.rgb target/debug/examples/rootdump >/dev/null 2>&1
python3 -c "
from PIL import Image
d = open('/tmp/keybind-rebound.rgb', 'rb').read()
Image.frombytes('RGB', (1280, 800), d, 'raw', 'BGRX').save('docs/screenshots/v0.0.12/keybind-rebound.png')
"

# 3. Restore defaults, then the default fires too.
xdotool windowactivate "$SWIN"
sleep 1
# Restore Defaults button: row after the grid, y=442, x=224..394.
xdotool mousemove --window "$SWIN" 309 454 click 1
sleep 2
grep -q "KEYBIND_RESET" /tmp/markhor-keybind-settings.log || { echo "KEYBIND_FAIL: no KEYBIND_RESET"; tail -3 /tmp/markhor-keybind-settings.log; exit 1; }
grep -q 'terminal = "ctrl+alt+t"' "$HOME/.config/markhor/keybindings.toml" || { echo "KEYBIND_FAIL: defaults not restored"; cat "$HOME/.config/markhor/keybindings.toml"; exit 1; }
echo "KEYBIND_RESET_OK"
sleep 1.5
xdotool key ctrl+alt+t
sleep 3
T2=$(xdotool search --class xfce4-terminal 2>/dev/null | wc -l)
[ "$T2" -ge 2 ] || { echo "KEYBIND_FAIL: default ctrl+alt+t did not open a second terminal (count=$T2)"; exit 1; }
echo "KEYBIND_DEFAULT_FIRES_OK terminals=$T2"
echo "KEYBIND_PROOF_OK"
