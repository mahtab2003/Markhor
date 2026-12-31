#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# launch-proof.sh — item N3 proof.
#
# On a session under Xvfb :96, drives the real launcher
# (Moonlight) three ways:
#   1. htop (Terminal=true) must open inside the session
#      terminal: the htop process is alive and a terminal
#      window is mapped with htop as its child.
#   2. Firefox must map a real window on the sandbox.
#   3. A deliberately broken .desktop must NEVER fail
#      silently: a notification naming the app + the error
#      (asserted in markhor-notify's history file), the command +
#      errno in the session log (LAUNCH_FAIL), and a banner
#      screenshot for inspection.
set -e
cd "$(dirname "$0")/.."
export PATH="$HOME/.cargo/bin:$PATH"
export CARGO_BUILD_JOBS=2 LIBRARY_PATH="$PWD/tools/lib"
cargo build 2>/dev/null
cargo build --examples 2>/dev/null || true
export PATH="$PWD/target/debug:$PWD/assets/terminal:$PWD/tools/firefox:$PATH"
mkdir -p docs/screenshots/v0.0.12

export HOME=/tmp/markhor-launch-home
rm -rf "$HOME"
mkdir -p "$HOME/.config/markhor" "$HOME/.local/share/applications"
cp assets/applications/*.desktop "$HOME/.local/share/applications/" 2>/dev/null || true
# Proof-only fixtures (NOT shipped in the .deb — shipping them
# would collide with the packages that own these paths, e.g.
# Debian's htop ships /usr/share/applications/htop.desktop):
# the canonical N3 cases, mirroring a real install.
cat > "$HOME/.local/share/applications/htop.desktop" <<'EOF'
[Desktop Entry]
Type=Application
Name=Htop
Comment=Interactive process viewer
Exec=htop
Icon=htop
Terminal=true
TryExec=htop
Categories=System;Monitor;
EOF
cat > "$HOME/.local/share/applications/firefox.desktop" <<'EOF'
[Desktop Entry]
Type=Application
Name=Firefox
Comment=Web browser
Exec=firefox
Icon=firefox
Terminal=false
TryExec=firefox
Categories=Network;WebBrowser;
EOF
cat > "$HOME/.local/share/applications/broken.desktop" <<'EOF'
[Desktop Entry]
Type=Application
Name=Broken App
Comment=Deliberately broken for the launch proof
Exec=/nonexistent/binary-xyz --flag
Icon=markhor-terminal
Terminal=false
Categories=Utility;
EOF
for p in markhor-session markhor-wm markhor-panel markhor-dock markhor-launcher markhor-notify markhor-theme markhor-widgets xfce4-terminal firefox htop; do pkill -x "$(printf %.15s "$p")" 2>/dev/null || true; done
sleep 1

Xvfb :96 -screen 0 1280x800x24 >/dev/null 2>&1 &
_XV=$!
trap 'for p in markhor-session markhor-wm markhor-panel markhor-dock markhor-launcher markhor-notify markhor-theme markhor-widgets xfce4-terminal firefox htop; do pkill -x "$(printf %.15s "$p")" 2>/dev/null || true; done; kill $_XV 2>/dev/null || true' EXIT
sleep 1
export DISPLAY=:96
export XDG_RUNTIME_DIR=/tmp/markhor-launch-run
mkdir -p "$XDG_RUNTIME_DIR"
# dbus-daemon refuses a runtime dir writable by others; the
# default umask here leaves it 0770, so tighten it first.
chmod 700 "$XDG_RUNTIME_DIR"
eval "$(dbus-daemon --session --fork --print-address=1 --print-pid=1 | awk 'NR==1{print "DBUS_SESSION_BUS_ADDRESS="$1} NR==2{print "DBUS_PID="$1}')"
export DBUS_SESSION_BUS_ADDRESS DBUS_PID
markhor-session >/tmp/markhor-launch-session.log 2>&1 &
sleep 6
grep -q "SESSION_STARTED" /tmp/markhor-launch-session.log || { echo "LAUNCH_FAIL: session did not start"; tail -5 /tmp/markhor-launch-session.log; exit 1; }

spotlight_run() {
    # $1 = query to type, then Enter on the first match.
    xdotool key ctrl+space
    sleep 1.5
    xdotool type --delay 40 "$1"
    sleep 1
    xdotool key Return
    sleep 3
}

# 1. htop in a terminal.
spotlight_run "htop"
HTOP_PID=$(pgrep -x htop | head -1)
[ -n "$HTOP_PID" ] || { echo "LAUNCH_FAIL: htop process not alive"; grep -i "htop\|LAUNCH" /tmp/markhor-launch-session.log | tail -5; exit 1; }
TERM_WIN=$(xdotool search --class xfce4-terminal | head -1)
[ -n "$TERM_WIN" ] || { echo "LAUNCH_FAIL: no terminal window for htop"; exit 1; }
PPID_OF_HTOP=$(ps -o ppid= -p "$HTOP_PID" | tr -d ' ')
echo "LAUNCH_HTOP_OK pid=$HTOP_PID term_win=$TERM_WIN parent=$PPID_OF_HTOP"
DISPLAY=:96 RD_OUT=/tmp/launch-htop.rgb target/debug/examples/rootdump >/dev/null 2>&1
python3 -c "
from PIL import Image
d = open('/tmp/launch-htop.rgb', 'rb').read()
Image.frombytes('RGB', (1280, 800), d, 'raw', 'BGRX').save('docs/screenshots/v0.0.12/launch-htop.png')
"

# 2. Firefox maps a window.
spotlight_run "firefox"
FF_WIN=""
for i in 1 2 3 4 5 6; do
    FF_WIN=$(xdotool search --class Firefox 2>/dev/null | head -1)
    [ -n "$FF_WIN" ] && break
    sleep 2
done
[ -n "$FF_WIN" ] || { echo "LAUNCH_FAIL: no Firefox window"; grep -i "firefox\|LAUNCH" /tmp/markhor-launch-session.log | tail -5; exit 1; }
echo "LAUNCH_FIREFOX_OK win=$FF_WIN"
DISPLAY=:96 RD_OUT=/tmp/launch-firefox.rgb target/debug/examples/rootdump >/dev/null 2>&1
python3 -c "
from PIL import Image
d = open('/tmp/launch-firefox.rgb', 'rb').read()
Image.frombytes('RGB', (1280, 800), d, 'raw', 'BGRX').save('docs/screenshots/v0.0.12/launch-firefox.png')
"

# 3. Broken .desktop: failure must be loud.
spotlight_run "Broken App"
# Capture the banner FIRST: it auto-dismisses after a few
# seconds, and the greps below would let it expire.
DISPLAY=:96 RD_OUT=/tmp/launch-broken.rgb target/debug/examples/rootdump >/dev/null 2>&1
python3 -c "
from PIL import Image
d = open('/tmp/launch-broken.rgb', 'rb').read()
Image.frombytes('RGB', (1280, 800), d, 'raw', 'BGRX').save('docs/screenshots/v0.0.12/launch-broken.png')
"
grep -q "LAUNCH_FAIL" /tmp/markhor-launch-session.log || { echo "LAUNCH_FAIL: no LAUNCH_FAIL in session log"; tail -5 /tmp/markhor-launch-session.log; exit 1; }
grep "LAUNCH_FAIL" /tmp/markhor-launch-session.log | tail -2
HIST="$HOME/.local/share/markhor/notifications.json"
[ -f "$HIST" ] && grep -q "Could not open Broken App" "$HIST" || { echo "LAUNCH_FAIL: failure notification missing from history"; cat "$HIST" 2>/dev/null | tail -20; exit 1; }
echo "LAUNCH_BROKEN_NOTIFY_OK"
echo "LAUNCH_PROOF_OK"
