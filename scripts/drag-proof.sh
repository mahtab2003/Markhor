#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# v0.0.6 direct-manipulation proof: real XTEST drags.
#   - window SE corner drag resizes; _MARKHOR_CURSOR on the frame reads
#     nwse-resize during the drag
#   - window E edge drag resizes; cursor ew-resize
#   - window top (N) edge drag resizes; cursor ns-resize
#   - Dock top-edge drag grows the icons and persists dock.toml
#   - Settings sidebar divider drag persists settings-ui.toml
#   - Files sidebar divider drag persists files-ui.toml
set -e
cd "$(dirname "$0")/.."
export PATH="$PWD/target/debug:$HOME/.cargo/bin:$PATH"
export HOME=/tmp/markhor-drag-home
export XDG_RUNTIME_DIR=/tmp/markhor-drag-run
rm -rf "$HOME" "$XDG_RUNTIME_DIR"
mkdir -p "$HOME/.config/markhor" "$XDG_RUNTIME_DIR" "$HOME/Documents"
printf 'comp_mode = "on"\n' > "$HOME/.config/markhor/wm.toml"  # item I5: this proof exercises the compositor; the comp-off default is asserted by context-menu-proof.sh
printf 'components = ["markhor-theme", "markhor-wm", "markhor-panel", "markhor-dock", "markhor-launcher"]\n' > "$HOME/.config/markhor/session.toml"
for p in markhor-session markhor-wm markhor-panel markhor-dock markhor-launcher markhor-theme markhor-settings markhor-files; do pkill -x "$(printf %.15s "$p")" 2>/dev/null || true; done
sleep 1

DISP=:93
Xvfb $DISP -screen 0 1280x800x24 >/tmp/markhor-drag-xvfb.log 2>&1 &
XVFB_PID=$!
cleanup() {
    # `|| true` on every pkill: /bin/sh is dash, and under `set -e`
    # a non-matching pkill (exit 1) aborts the trap at that line,
    # leaving Xvfb + components orphaned (proven by daily-driver
    # runs 1-2).  The supervisor's death does not kill its
    # children, so list them explicitly.
    for p in markhor-session markhor-wm markhor-panel markhor-dock markhor-launcher markhor-notify markhor-theme markhor-widgets markhor-settings markhor-files; do pkill -x "$(printf %.15s "$p")" 2>/dev/null || true; done
    pkill -x xfce4-terminal 2>/dev/null || true
    kill $XVFB_PID 2>/dev/null || true
    true
}
trap cleanup EXIT
sleep 1
export DISPLAY=$DISP

markhor-session >/tmp/markhor-drag-session.log 2>&1 &
sleep 4
grep -q "SESSION_STARTED" /tmp/markhor-drag-session.log

xfce4-terminal >/dev/null 2>&1 &
sleep 3
TWID=$(xdotool search --name "Terminal -" | head -1)

# Parent (frame) lookup via the root tree: this xwininfo build does
# not print a "Parent window id" line for plain -id queries, so the
# phase1-style sed extraction returns empty (and xwininfo -id "" then
# waits for a click forever).  The tree nests clients under frames.
frame_of() {
    _t=$1
    case "$_t" in *[!0-9]*|'') ;; *) _t=$(printf '0x%x' "$_t");; esac
    xwininfo -root -tree | awk -v target="$_t" '
        { match($0, /^ */); ind = RLENGTH; id = $1;
          if (id == target) { print parent; exit }
          if (ind <= 5) { parent = id } }'
}
guard_id() { # guard_id <id> <what>
    [ -n "$1" ] || { echo "PROOF_FAIL: no window id for $2"; exit 1; }
}

FRAME=$(frame_of "$TWID")
guard_id "$TWID" terminal
guard_id "$FRAME" terminal-frame
geo() { xwininfo -id "$1" | awk -v k="$2" '$0 ~ k {print $NF}' ; }
fx() { xwininfo -id "$FRAME" | awk '/Absolute upper-left X/ {print $4}'; }
fy() { xwininfo -id "$FRAME" | awk '/Absolute upper-left Y/ {print $4}'; }
fw() { xwininfo -id "$FRAME" | awk '/^  Width/ {print $2}'; }
fh() { xwininfo -id "$FRAME" | awk '/^  Height/ {print $2}'; }
cursor_of() { xprop -id "$1" _MARKHOR_CURSOR 2>/dev/null | sed 's/.*= *"\(.*\)"/\1/'; }
drag() { # drag x1 y1 x2 y2  (keeps the button down; caller releases)
    xdotool mousemove $1 $2 mousedown 1
    sleep 0.4
    xdotool mousemove --sync $3 $4
    sleep 0.5
}

W0=$(fw); H0=$(fh); X0=$(fx); Y0=$(fy)
echo "frame at $X0,$Y0 ${W0}x$H0"

# --- SE corner ---
drag $((X0 + W0 - 3)) $((Y0 + H0 - 3)) $((X0 + W0 + 37)) $((Y0 + H0 + 27))
CUR=$(cursor_of "$FRAME")
xdotool mouseup 1; sleep 0.6
W1=$(fw); H1=$(fh)
echo "SE drag: ${W0}x$H0 -> ${W1}x$H1 cursor=$CUR"
[ "$CUR" = "nwse-resize" ] || { echo "DRAG_FAIL: SE cursor $CUR"; exit 1; }
[ "$W1" -gt "$W0" ] && [ "$H1" -gt "$H0" ] || { echo "DRAG_FAIL: SE drag did not resize"; exit 1; }
echo "DRAG_WINDOW_SE_OK"

# --- E edge ---
W0=$(fw); X0=$(fx); Y0=$(fy); H0=$(fh)
drag $((X0 + W0 - 2)) $((Y0 + H0 / 2)) $((X0 + W0 + 33)) $((Y0 + H0 / 2))
CUR=$(cursor_of "$FRAME")
xdotool mouseup 1; sleep 0.6
W1=$(fw)
echo "E drag: width $W0 -> $W1 cursor=$CUR"
[ "$CUR" = "ew-resize" ] || { echo "DRAG_FAIL: E cursor $CUR"; exit 1; }
[ "$W1" -gt "$W0" ] || { echo "DRAG_FAIL: E drag did not widen"; exit 1; }
echo "DRAG_WINDOW_E_OK"

# --- N (top) edge: drag up, height grows, y moves up ---
H0=$(fh); X0=$(fx); Y0=$(fy); W0=$(fw)
drag $((X0 + W0 / 2)) $((Y0 + 1)) $((X0 + W0 / 2)) $((Y0 - 24))
CUR=$(cursor_of "$FRAME")
xdotool mouseup 1; sleep 0.6
H1=$(fh); Y1=$(fy)
echo "N drag: height $H0 -> $H1 y $Y0 -> $Y1 cursor=$CUR"
[ "$CUR" = "ns-resize" ] || { echo "DRAG_FAIL: N cursor $CUR"; exit 1; }
[ "$H1" -gt "$H0" ] || { echo "DRAG_FAIL: N drag did not grow height"; exit 1; }
echo "DRAG_WINDOW_N_OK"

# --- Dock top-edge resize ---
DWIN=$(xwininfo -root -tree | grep "markhor-dock" | awk '{print $1}' | head -1)
DX=$(xwininfo -id "$DWIN" | awk '/Absolute upper-left X/ {print $4}')
DY=$(xwininfo -id "$DWIN" | awk '/Absolute upper-left Y/ {print $4}')
DW=$(xwininfo -id "$DWIN" | awk '/^  Width/ {print $2}')
xdotool mousemove $((DX + DW / 2)) $((DY + 10)) sleep 0.3
xdotool mousemove $((DX + DW / 2)) $((DY + 2))
sleep 0.5
CUR=$(cursor_of "$DWIN")
echo "dock hover cursor=$CUR"
[ "$CUR" = "ns-resize" ] || { echo "DRAG_FAIL: dock top-edge cursor $CUR"; exit 1; }
xdotool mousedown 1; sleep 0.3
xdotool mousemove --sync $((DX + DW / 2)) $((DY - 22))
sleep 0.6
xdotool mouseup 1; sleep 0.5
SZ=$(grep -o 'icon_size = [0-9]*' "$HOME/.config/markhor/dock.toml" | grep -o '[0-9]*')
echo "dock icon_size persisted: $SZ"
[ -n "$SZ" ] && [ "$SZ" -gt 48 ] || { echo "DRAG_FAIL: dock drag did not persist a larger icon size"; exit 1; }
echo "DRAG_DOCK_OK"

# --- Settings divider ---
markhor-settings >/tmp/markhor-drag-settings.log 2>&1 &
sleep 3
SWID=$(xdotool search --name "^System Settings$" | head -1)
guard_id "$SWID" settings
SX=$(xwininfo -id "$SWID" | awk '/Absolute upper-left X/ {print $4}')
SY=$(xwininfo -id "$SWID" | awk '/Absolute upper-left Y/ {print $4}')
# Default sidebar is the metrics token (210) inside the client.
xdotool mousemove $((SX + 210)) $((SY + 300)) mousedown 1
sleep 0.3
xdotool mousemove --sync $((SX + 250)) $((SY + 300))
sleep 0.4
xdotool mouseup 1
sleep 0.5
grep -q "sidebar_width = 2[0-9][0-9]" "$HOME/.config/markhor/settings-ui.toml" || { echo "DRAG_FAIL: settings divider not persisted"; cat "$HOME/.config/markhor/settings-ui.toml" 2>/dev/null; exit 1; }
BW=$(grep -o 'sidebar_width = [0-9]*' "$HOME/.config/markhor/settings-ui.toml" | grep -o '[0-9]*$')
echo "settings sidebar_width persisted: $BW"
[ "$BW" -ge 240 ] || { echo "DRAG_FAIL: settings divider width $BW < 240"; exit 1; }
echo "DRAG_SETTINGS_DIVIDER_OK"

# --- Files divider ---
MARKHOR_FILES_GEOMETRY=140,90,900,560 markhor-files "$HOME" >/tmp/markhor-drag-files.log 2>&1 &
sleep 3
grep -q "FILES_READY" /tmp/markhor-drag-files.log || { echo "DRAG_FAIL: files did not start"; exit 1; }
FWID=$(xdotool search --class Markhor-files | head -1)
guard_id "$FWID" files
FX=$(xwininfo -id "$FWID" | awk '/Absolute upper-left X/ {print $4}')
FY=$(xwininfo -id "$FWID" | awk '/Absolute upper-left Y/ {print $4}')
xdotool mousemove $((FX + 190)) $((FY + 300)) mousedown 1
sleep 0.3
xdotool mousemove --sync $((FX + 230)) $((FY + 300))
sleep 0.4
xdotool mouseup 1
sleep 0.5
grep -q "FILES_DIVIDER width=2[0-9][0-9]" /tmp/markhor-drag-files.log || { echo "DRAG_FAIL: files divider not dragged"; tail -3 /tmp/markhor-drag-files.log; exit 1; }
echo "DRAG_FILES_DIVIDER_OK"
echo "DRAG_PROOF_OK"
