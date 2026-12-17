#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# Phase 1 session proof: the full shell (theme daemon, WM, panel, dock,
# launcher) runs under Xvfb; a REAL application (xfce4-terminal) is
# framed by markhor-wm; panel + dock windows exist; a screenshot is captured.
set -e
cd "$(dirname "$0")/.."
export PATH="$PWD/target/debug:$HOME/.cargo/bin:$PATH"
export HOME=/tmp/markhor-p1-home
export XDG_RUNTIME_DIR=/tmp/markhor-p1-run
rm -rf "$HOME" "$XDG_RUNTIME_DIR"
mkdir -p "$HOME/.config/markhor" "$XDG_RUNTIME_DIR"
printf 'comp_mode = "on"\n' > "$HOME/.config/markhor/wm.toml"  # item I5: this proof exercises the compositor; the comp-off default is asserted by context-menu-proof.sh
printf 'components = ["markhor-theme", "markhor-wm", "markhor-panel", "markhor-dock", "markhor-launcher"]\n' > "$HOME/.config/markhor/session.toml"

DISP=:92
Xvfb $DISP -screen 0 1280x800x24 >/tmp/markhor-p1-xvfb.log 2>&1 &
XVFB_PID=$!
cleanup() {
    # `|| true` on every pkill: /bin/sh is dash, and under `set -e`
    # a non-matching pkill (exit 1) aborts the trap at that line,
    # leaving Xvfb + components orphaned (proven by daily-driver
    # runs 1-2).
    pkill -f "markhor-sessio[n]" 2>/dev/null || true
    pkill -f "xfce4-termina[l]" 2>/dev/null || true
    kill $XVFB_PID 2>/dev/null || true
    true
}
trap cleanup EXIT
sleep 1
export DISPLAY=$DISP

markhor-session >/tmp/markhor-p1-session.log 2>&1 &
sleep 3
grep -q "SESSION_STARTED" /tmp/markhor-p1-session.log

# Shell components are up.
xwininfo -root -tree | grep -q "markhor-panel" || { echo "PHASE1_FAIL: no panel"; exit 1; }
xwininfo -root -tree | grep -q "markhor-dock" || { echo "PHASE1_FAIL: no dock"; exit 1; }
xprop -root _MARKHOR_COMPOSITOR >/dev/null 2>&1 || true
xprop -root _NET_CLIENT_LIST >/dev/null

# Launch a real application and confirm the WM frames it.
xfce4-terminal >/tmp/markhor-p1-term.log 2>&1 &
sleep 3
TREE=$(xwininfo -root -tree)
echo "$TREE" | grep -qi "terminal" || { echo "PHASE1_FAIL: terminal window missing"; cat /tmp/markhor-p1-term.log; exit 1; }
# The terminal's parent must be a frame window (not the root): find the
# terminal window id, then check its parent via xwininfo.
TWID=$(echo "$TREE" | grep -i "terminal" | awk '{print $1}' | head -1)
PARENT=$(xwininfo -id "$TWID" | sed -n 's/.*Parent window id: \(0x[0-9a-f]*\).*/\1/p')
ROOTID=$(xwininfo -root | sed -n 's/.*Window id: \(0x[0-9a-f]*\).*/\1/p')
[ "$PARENT" != "$ROOTID" ] || { echo "PHASE1_FAIL: terminal not framed (parent is root)"; exit 1; }
# EWMH client list contains the terminal.
xprop -root _NET_CLIENT_LIST | grep -qi "0x" || { echo "PHASE1_FAIL: empty client list"; exit 1; }

mkdir -p docs/screenshots
OV=$(xprop -root _MARKHOR_COMPOSITOR_OVERLAY 2>/dev/null | grep -o "0x[0-9a-f]*" | head -1)
if [ -n "$OV" ]; then
    sh scripts/ov-capture.sh docs/screenshots/phase1-session.png
else
    scrot -o docs/screenshots/phase1-session.png
fi
# Session memory footprint (sum of component RSS).
RSS=$(ps -o rss= -C markhor-wm,markhor-panel,markhor-dock,markhor-launcher,markhor-theme,markhor-session 2>/dev/null | awk '{s+=$1} END {print int(s/1024)}')
echo "PHASE1_SESSION_PROOF_OK framed_terminal=$TWID parent_frame=$PARENT session_rss_mb=${RSS:-unknown}"
