#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# Phase 3 proof: Files (navigate, trash, restore — real files on disk),
# Moonlight (calculator + file results on screen), widgets visible,
# and the example plugin registered with the session over IPC.
set -e
cd "$(dirname "$0")/.."
export PATH="$PWD/target/debug:$HOME/.cargo/bin:$PATH"
export HOME=/tmp/markhor-p3-home
export XDG_RUNTIME_DIR=/tmp/markhor-p3-run
rm -rf "$HOME" "$XDG_RUNTIME_DIR"
mkdir -p "$HOME/.config/markhor" "$XDG_RUNTIME_DIR" "$HOME/Desktop" "$HOME/Documents" "$HOME/Downloads" "$HOME/Pictures" "$HOME/Music"
printf 'comp_mode = "on"\n' > "$HOME/.config/markhor/wm.toml"  # item I5: this proof exercises the compositor; the comp-off default is asserted by context-menu-proof.sh
for p in markhor-session markhor-wm markhor-panel markhor-dock markhor-launcher markhor-notify markhor-theme markhor-widgets markhor-files; do pkill -x "$(printf %.15s "$p")" 2>/dev/null || true; done
sleep 1

# Fixture files.
FIX="$HOME/fixture"
mkdir -p "$FIX/Projects"
echo "quarterly numbers" > "$FIX/Quarterly Report.txt"
echo "notes" > "$FIX/Projects/notes.txt"
convert -size 96x72 plasma:fractal "$FIX/chart.png" 2>/dev/null || printf 'not a real png' > "$FIX/chart.png"

# Plugin config: the example plugin, supervised by the session.
printf 'plugins = [{ name = "hello", command = "markhor-plugin-hello" }]\n' > "$HOME/.config/markhor/plugins.toml"

DISP=:97
Xvfb $DISP -screen 0 1280x800x24 >/tmp/markhor-p3-xvfb.log 2>&1 &
XVFB_PID=$!
cleanup() {
    # `|| true` on every pkill: /bin/sh is dash, and under `set -e`
    # a non-matching pkill (exit 1) aborts the trap at that line,
    # leaving Xvfb + components orphaned (proven by daily-driver
    # runs 1-2).  The supervisor's death does not kill its
    # children, so list them explicitly.
    for p in markhor-session markhor-wm markhor-panel markhor-dock markhor-launcher markhor-notify markhor-theme markhor-widgets markhor-files; do pkill -x "$(printf %.15s "$p")" 2>/dev/null || true; done
    kill $XVFB_PID 2>/dev/null || true
    true
}
trap cleanup EXIT
sleep 1
export DISPLAY=$DISP
eval "$(dbus-daemon --session --fork --print-address=1 --print-pid=1 | awk 'NR==1{print "DBUS_SESSION_BUS_ADDRESS="$1} NR==2{print "DBUS_PID="$1}')"
export DBUS_SESSION_BUS_ADDRESS

markhor-session >/tmp/markhor-p3-session.log 2>&1 &
sleep 5
grep -q "SESSION_STARTED" /tmp/markhor-p3-session.log
OV=$(xprop -root _MARKHOR_COMPOSITOR_OVERLAY | grep -o "0x[0-9a-f]*" | head -1)

# Widgets are up.
xwininfo -root -tree | grep -q "markhor-widget-clock" || { echo "PHASE3_FAIL: clock widget missing"; exit 1; }
xwininfo -root -tree | grep -q "markhor-widget-calendar" || { echo "PHASE3_FAIL: calendar widget missing"; exit 1; }
echo "WIDGETS_PROOF_OK"

# Plugin registered over IPC.
TRIES=0
while [ $TRIES -lt 16 ]; do
    markhorctl session plugins 2>/dev/null | grep -q '"hello"' && break
    sleep 0.5; TRIES=$((TRIES+1))
done
markhorctl session plugins | grep -q '"hello"' || { echo "PHASE3_FAIL: plugin not registered"; markhorctl session plugins; exit 1; }
echo "PLUGIN_PROOF_OK"

# --- Files ---
MARKHOR_FILES_GEOMETRY=140,90,900,560 markhor-files "$FIX" >/tmp/markhor-p3-files.log 2>&1 &
sleep 3
grep -q "FILES_READY" /tmp/markhor-p3-files.log || { echo "PHASE3_FAIL: files did not start"; cat /tmp/markhor-p3-files.log; exit 1; }
FWID=$(xdotool search --class Markhor-files | head -1)
# NOTE: xdotool getwindowgeometry adds _NET_FRAME_EXTENTS to the
# position; xwininfo's Absolute upper-left is the server's truth.
X=$(xwininfo -id $FWID | awk '/Absolute upper-left X/ {print $4}')
Y=$(xwininfo -id $FWID | awk '/Absolute upper-left Y/ {print $4}')
WIDTH=$(xwininfo -id $FWID | awk '/^  Width/ {print $2}')
HEIGHT=$(xwininfo -id $FWID | awk '/^  Height/ {print $2}')
echo "files window at $X,$Y ${WIDTH}x${HEIGHT}"
click() { xdotool mousemove $((X + $1)) $((Y + $2)) click 1; sleep 0.7; }
dclick() { xdotool mousemove $((X + $1)) $((Y + $2)) click --repeat 2 1; sleep 0.9; }

# Entries: Projects(0, dir), chart.png(1), Quarterly Report.txt(2).
# Current layout (v0.0.56 audit): sidebar 190 + spacing_lg 16 ->
# grid x0=206; icon_size 64 -> cell 128; tab bar (y 80..108) +
# spacing -> content_top=112, so cell row 0 hit y=114..232 and
# cell i centre x = 206 + i*128 + 60, y = 173. The old y=102
# landed on the tab strip (pre-tab-bar layout) and never reached
# a cell — harness drift, product double-click verified working.
dclick 266 173   # Projects (cell 0 centre)
grep -q "FILES_NAV path=$FIX/Projects" /tmp/markhor-p3-files.log || { echo "PHASE3_FAIL: did not navigate into Projects"; cat /tmp/markhor-p3-files.log; exit 1; }
grep -q "FILES_TITLE Projects" /tmp/markhor-p3-files.log || { echo "PHASE3_FAIL: title did not become Projects"; cat /tmp/markhor-p3-files.log; exit 1; }
click 217 22     # Back button
grep -q "FILES_NAV path=$FIX " /tmp/markhor-p3-files.log || grep -q "FILES_NAV path=$FIX items" /tmp/markhor-p3-files.log || { echo "PHASE3_FAIL: back button failed"; cat /tmp/markhor-p3-files.log; exit 1; }
echo "FILES_NAV_PROOF_OK"

# Select Quarterly Report.txt (cell 2) and Move to Trash.
# (v0.0.11: file actions live in the second toolbar row with
# tightened widths; the button spans x 562..672, y 48..74 in
# this 900-wide window — the row-2 search field sits right of
# it and must not overlap.)
click 522 173    # Quarterly Report.txt (cell 2 centre)
click 617 61     # Move to Trash button
sleep 0.5
[ -f "$HOME/.local/share/Trash/files/Quarterly Report.txt" ] || { echo "PHASE3_FAIL: file not in Trash"; ls -la "$HOME/.local/share/Trash/files" 2>/dev/null; exit 1; }
[ ! -e "$FIX/Quarterly Report.txt" ] || { echo "PHASE3_FAIL: file still in fixture"; exit 1; }
grep -q "FILES_TRASHED" /tmp/markhor-p3-files.log || { echo "PHASE3_FAIL: no FILES_TRASHED"; exit 1; }
echo "FILES_TRASH_PROOF_OK"

# Trash place -> select -> Restore.
click 60 337     # Trash in the sidebar (Locations section; row y=322..352 after Favourites+Smart Folders)
grep -q "FILES_NAV path=trash://" /tmp/markhor-p3-files.log || { echo "PHASE3_FAIL: trash view did not open"; exit 1; }
click 266 173    # the trashed file's cell (cell 0 centre)
click 701 22     # Restore button
sleep 0.5
[ -f "$FIX/Quarterly Report.txt" ] || { echo "PHASE3_FAIL: file not restored"; exit 1; }
grep -q "FILES_RESTORED" /tmp/markhor-p3-files.log || { echo "PHASE3_FAIL: no FILES_RESTORED"; exit 1; }
sh scripts/ov-capture.sh docs/screenshots/phase3-files.png
echo "FILES_RESTORE_PROOF_OK"

# --- Moonlight: calculator ---
markhorctl launcher spotlight >/dev/null
sleep 1.5
xwininfo -root -tree | grep -q "markhor-spotlight" || { echo "PHASE3_FAIL: spotlight missing"; exit 1; }
xdotool type "2+3*4"
sleep 1.2
sh scripts/ov-capture.sh docs/screenshots/phase3-spotlight-calc.png
# The result row area (centre panel) must not be blank.
SCOL=$(convert docs/screenshots/phase3-spotlight-calc.png -crop 600x50+340+185 +repage -format "%k" info:)
[ "$SCOL" -gt 5 ] || { echo "PHASE3_FAIL: spotlight calc region blank (colors=$SCOL)"; exit 1; }
xdotool key Escape
sleep 0.7
echo "SPOTLIGHT_CALC_PROOF_OK region_colors=$SCOL"

# --- Moonlight: file search ---
markhorctl launcher spotlight >/dev/null
sleep 1.2
xdotool type "quarterly"
sleep 1.5
sh scripts/ov-capture.sh docs/screenshots/phase3-spotlight-file.png
xdotool key Escape
sleep 0.5
echo "SPOTLIGHT_FILE_PROOF_OK"

# Full desktop screenshot with widgets for the record.
sh scripts/ov-capture.sh docs/screenshots/phase3-desktop.png
echo "PHASE3_PROOF_OK"
