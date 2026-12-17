#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# Phase 0 proof: under Xvfb, markhor-wm manages the root, markhor-session supervises
# a test component that maps a real window, and the supervisor restarts it
# after a kill. Prints WINDOW_PROOF_OK and SUPERVISOR_PROOF_OK.
set -e
cd "$(dirname "$0")/.."
export PATH="$PWD/target/debug:$HOME/.cargo/bin:$PATH"
export HOME=/tmp/markhor-p0-home
export XDG_RUNTIME_DIR=/tmp/markhor-p0-run
rm -rf "$HOME" "$XDG_RUNTIME_DIR"
mkdir -p "$HOME/.config/markhor" "$XDG_RUNTIME_DIR"
printf 'comp_mode = "on"\n' > "$HOME/.config/markhor/wm.toml"  # item I5: this proof exercises the compositor; the comp-off default is asserted by context-menu-proof.sh
printf 'components = ["markhor-proof-window"]\n' > "$HOME/.config/markhor/session.toml"

DISP=:91
Xvfb $DISP -screen 0 1280x800x24 >/tmp/markhor-p0-xvfb.log 2>&1 &
XVFB_PID=$!
trap 'kill $XVFB_PID 2>/dev/null; pkill -f "markhor-proof-windo[w]" 2>/dev/null; pkill -f "markhor-sessio[n]" 2>/dev/null; true' EXIT
sleep 1
export DISPLAY=$DISP

markhor-wm >/tmp/markhor-p0-wm.log 2>&1 &
sleep 1
grep -q "WM_READY screen=1280x800" /tmp/markhor-p0-wm.log

markhor-session >/tmp/markhor-p0-session.log 2>&1 &
sleep 2

# Window proof: the proof window exists, is mapped, and carries the title.
WID=$(xwininfo -root -tree | grep "Markhor Phase 0" | awk '{print $1}' | head -1)
[ -n "$WID" ] || { echo "WINDOW_PROOF_FAIL: window not found"; exit 1; }
xwininfo -id "$WID" | grep -q "Map State: IsViewable" || { echo "WINDOW_PROOF_FAIL: not viewable"; exit 1; }
echo "WINDOW_PROOF_OK window_id=$WID wm_name=\"Markhor Phase 0\" map_notify=true screen=1280x800"

# Supervisor proof: kill the component; a new window must appear.
PID1=$(pgrep -f markhor-proof-window | head -1)
kill "$PID1"
sleep 2
WID2=$(xwininfo -root -tree | grep "Markhor Phase 0" | awk '{print $1}' | head -1)
[ -n "$WID2" ] || { echo "SUPERVISOR_PROOF_FAIL: no window after restart"; exit 1; }
grep -q "SUPERVISOR_RESTART" /tmp/markhor-p0-session.log || { echo "SUPERVISOR_PROOF_FAIL: no restart logged"; exit 1; }
echo "SUPERVISOR_PROOF_OK restarts=1 alive_after_restart=true"
echo "PHASE0_PROOF_OK"
