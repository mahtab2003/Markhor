#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# context-menu-proof.sh — item I1/I2/I5 proof.
#
# Part A (session on Xvfb :98, NO wm.toml): the I5 fallback —
# markhor-wm must log COMP_DECISION comp=off (software rendering)
# and the J2 HW lines; the desktop still renders (rootdump
# variance check). Then scripted right-clicks: desktop menu
# (Change Wallpaper really cycles), panel (item P7 context
# menu opens the Menu Bar settings page), Dock icon
# (Options ▸ Keep in Dock unpins Files and dock.toml
# persists it).
# Part B (standalone apps on :99, exact geometry): Files —
# entry/space menus, Ctrl+X cut, Paste moves the file on disk,
# New Folder via the space menu, inline Rename via the entry
# menu, Get Info window. Notes — editor menu: Select All,
# Copy (real selection), Paste (text lands in the note).
# Part C (standalone Files on :99): a click on a SUBMENU item
# dispatches the submenu item's own action (route_root fix) —
# space menu ▸ New File ▸ From Template: Letter.txt creates
# the file from the template; the parent-level row at that
# root y ("Create Launcher…") must NOT dispatch.
set -e
cd "$(dirname "$0")/.."
. "$(dirname "$0")/proof-common.sh"
export PATH="$HOME/.cargo/bin:$PATH"
export CARGO_BUILD_JOBS=2 LIBRARY_PATH="$PWD/tools/lib"
cargo build 2>/dev/null
cargo build --examples 2>/dev/null || true
export PATH="$PWD/target/debug:$PWD/assets/terminal:$PATH"
mkdir -p docs/screenshots/v0.0.11

export HOME=/tmp/markhor-ctx-home-$RUN_ID
rm -rf "$HOME"
mkdir -p "$HOME/.config/markhor" "$HOME/.local/share/applications" "$HOME/ctxfix/dest"
# Mirror an install: the Markhor .desktop entries in the per-user
# applications dir (the .deb puts them in /usr/share).
cp assets/applications/*.desktop "$HOME/.local/share/applications/" 2>/dev/null || true
printf 'hello markhor\n' > "$HOME/ctxfix/alpha.txt"
mkdir -p "$HOME/.local/share/markhor/notes"
printf '# Test\nHello world\n' > "$HOME/.local/share/markhor/notes/Test.md"

for p in markhor-session markhor-wm markhor-panel markhor-dock markhor-launcher markhor-notify markhor-theme markhor-widgets markhor-stickies markhor-files markhor-notes markhor-settings; do pkill -x "$(printf %.15s "$p")" 2>/dev/null || true; done
sleep 1

# ---------- Part A: session, comp OFF by decision ----------
Xvfb $DISP -screen 0 1280x800x24 >/dev/null 2>&1 &
_XV=$!
sleep 1
export DISPLAY=$DISP
export XDG_RUNTIME_DIR=/tmp/markhor-ctx-run-$RUN_ID
mkdir -p "$XDG_RUNTIME_DIR"
eval "$(dbus-daemon --session --fork --print-address=1 --print-pid=1 | awk 'NR==1{print "DBUS_SESSION_BUS_ADDRESS="$1} NR==2{print "DBUS_PID="$1}')"
export DBUS_SESSION_BUS_ADDRESS DBUS_PID
markhor-session >/tmp/markhor-ctx-$RUN_ID-session.log 2>&1 &
_i=0
while [ $_i -lt 20 ]; do grep -q "COMP_DECISION" /tmp/markhor-ctx-$RUN_ID-session.log 2>/dev/null && break; sleep 1; _i=$((_i+1)); done
# I5: the fallback decision was taken and logged.
grep -q "COMP_DECISION comp=off" /tmp/markhor-ctx-$RUN_ID-session.log || { echo "CTX_FAIL: no COMP_DECISION comp=off"; grep COMP /tmp/markhor-ctx-$RUN_ID-session.log; exit 1; }
echo "I5_COMP_OFF_OK"
# J2: one HW line per feature.
for f in battery backlight wifi bluetooth sound; do
    grep -q "HW $f:" /tmp/markhor-ctx-$RUN_ID-session.log || { echo "CTX_FAIL: missing HW line for $f"; exit 1; }
done
echo "J2_HW_LOG_OK"
grep "HW " /tmp/markhor-ctx-$RUN_ID-session.log | head -5 || true
# The desktop renders with compositing off (root capture).
DISPLAY=$DISP RD_OUT=/tmp/ctx-$RUN_ID-desktop.rgb target/debug/examples/rootdump >/dev/null 2>&1
python3 - <<'PYEOF'
from PIL import Image
import os as _os
d = open('/tmp/ctx-' + _os.environ['RUN_ID'] + '-desktop.rgb', 'rb').read()
img = Image.frombytes('RGB', (1280, 800), d, 'raw', 'BGRX')
img.save('docs/screenshots/v0.0.11/session-comp-off.png')
px = list(img.resize((64, 40)).getdata())
mean = tuple(sum(c[i] for c in px) / len(px) for i in range(3))
var = sum((c[0] - mean[0]) ** 2 for c in px) / len(px)
print(f"DESKTOP_RENDER mean={tuple(round(m) for m in mean)} var={var:.0f}")
assert var > 50, "desktop looks blank"
print("DESKTOP_RENDER_OK")
PYEOF
rm -f "/tmp/ctx-$RUN_ID-desktop.rgb"
# Desktop right-click menu + Change Wallpaper.
xdotool mousemove 300 500 click 3
sleep 1
grep -q "DESKTOP_MENU_OPEN" /tmp/markhor-ctx-$RUN_ID-session.log || { echo "CTX_FAIL: desktop menu did not open"; exit 1; }
DISPLAY=$DISP RD_OUT=/tmp/ctx-$RUN_ID-dmenu.rgb target/debug/examples/rootdump >/dev/null 2>&1
python3 -c "
from PIL import Image
import os as _os
d = open('/tmp/ctx-' + _os.environ['RUN_ID'] + '-dmenu.rgb', 'rb').read()
Image.frombytes('RGB', (1280, 800), d, 'raw', 'BGRX').save('docs/screenshots/v0.0.11/menu-desktop.png')
"
rm -f "/tmp/ctx-$RUN_ID-dmenu.rgb"
xdotool mousemove 340 579 click 1
sleep 1.5
grep -q "WALLPAPER_CYCLE" /tmp/markhor-ctx-$RUN_ID-session.log || { echo "CTX_FAIL: wallpaper did not cycle"; exit 1; }
echo "DESKTOP_MENU_OK"
# Panel right-click (item P7): a context menu opens; its first
# item opens the Menu Bar settings page.
xdotool mousemove 100 14 click 3
sleep 1
grep -q "PANEL_MENU_OPEN" /tmp/markhor-ctx-$RUN_ID-session.log || { echo "CTX_FAIL: panel menu did not open"; exit 1; }
xdotool mousemove 140 38 click 1
sleep 2
grep -q "PANEL_MENU_PAGE panel-items" /tmp/markhor-ctx-$RUN_ID-session.log || { echo "CTX_FAIL: panel menu did not dispatch"; exit 1; }
pgrep -x markhor-settings >/dev/null || { echo "CTX_FAIL: settings did not open from panel menu"; exit 1; }
DISPLAY=$DISP RD_OUT=/tmp/ctx-$RUN_ID-panel.rgb target/debug/examples/rootdump >/dev/null 2>&1
python3 -c "
from PIL import Image
import os as _os
d = open('/tmp/ctx-' + _os.environ['RUN_ID'] + '-panel.rgb', 'rb').read()
Image.frombytes('RGB', (1280, 800), d, 'raw', 'BGRX').save('docs/screenshots/v0.0.11/menu-panel-settings.png')
"
rm -f "/tmp/ctx-$RUN_ID-panel.rgb"
pkill -x markhor-setting 2>/dev/null || true
sleep 1
echo "PANEL_MENU_OK"
# Dock icon right-click: unpin Files via Options ▸ Keep in Dock.
DWIN=$(xwininfo -root -tree | grep "markhor-dock" | awk '{print $1}' | head -1)
DX=$(xwininfo -id "$DWIN" | awk '/Absolute upper-left X/ {print $4}')
DY=$(xwininfo -id "$DWIN" | awk '/Absolute upper-left Y/ {print $4}')
DMG=0; xprop -root _MARKHOR_COMPOSITOR 2>/dev/null | grep -q "= 1" && DMG=68
DIN=0; [ "$DMG" -gt 0 ] && DIN=4
RX=$((DX + 32 + DIN + DMG)); RY=$((DY + 32 + DIN + DMG))
xdotool mousemove $RX $RY click 3
sleep 1
grep -q "DOCK_MENU_OPEN" /tmp/markhor-ctx-$RUN_ID-session.log || { echo "CTX_FAIL: dock menu did not open"; exit 1; }
DISPLAY=$DISP RD_OUT=/tmp/ctx-$RUN_ID-dock.rgb target/debug/examples/rootdump >/dev/null 2>&1
python3 -c "
from PIL import Image
import os as _os
d = open('/tmp/ctx-' + _os.environ['RUN_ID'] + '-dock.rgb', 'rb').read()
Image.frombytes('RGB', (1280, 800), d, 'raw', 'BGRX').save('docs/screenshots/v0.0.11/menu-dock.png')
"
rm -f "/tmp/ctx-$RUN_ID-dock.rgb"
CARD_X=$((RX - 12)); CARD_Y=$((RY - 190))
# Options row (2nd item): centre y = card_y + 5 + 26 + 13.
xdotool mousemove $((CARD_X + 40)) $((CARD_Y + 44)) click 1
sleep 1
# Submenu Keep in Dock (checked): computed in the header notes
# of markhor-dock's menu wiring: x = card_x + 388, y = card_y + 49.
xdotool mousemove $((CARD_X + 388)) $((CARD_Y + 49)) click 1
sleep 1.5
grep -q "DOCK_UNPINNED id=files" /tmp/markhor-ctx-$RUN_ID-session.log || { echo "CTX_FAIL: Files was not unpinned"; grep DOCK /tmp/markhor-ctx-$RUN_ID-session.log | tail -5; exit 1; }
grep -q '"files"' "$HOME/.config/markhor/dock.toml" && { echo "CTX_FAIL: dock.toml still pins files"; exit 1; } || true
echo "DOCK_MENU_OK"
for p in markhor-session markhor-wm markhor-panel markhor-dock markhor-launcher markhor-notify markhor-theme markhor-widgets markhor-stickies; do pkill -x "$(printf %.15s "$p")" 2>/dev/null || true; done
kill $_XV 2>/dev/null || true
sleep 1

# ---------- Part B: standalone Files + Notes on :99 ----------
Xvfb $DISP2 -screen 0 1280x800x24 >/dev/null 2>&1 &
_XV=$!
sleep 1
export DISPLAY=$DISP2
setsid target/debug/markhor-files "$HOME/ctxfix" >/tmp/ctx-files.log 2>&1 &
sleep 3
grep -q "FILES_READY" /tmp/ctx-files.log || { echo "CTX_FAIL: files not ready"; cat /tmp/ctx-files.log; exit 1; }
cap99() {
    DISPLAY=$DISP2 RD_OUT="/tmp/ctx-$1.rgb" target/debug/examples/rootdump >/dev/null 2>&1
    python3 -c "
from PIL import Image
d = open('/tmp/ctx-$1.rgb', 'rb').read()
Image.frombytes('RGB', (1280, 800), d, 'raw', 'BGRX').save('docs/screenshots/v0.0.11/$1.png')
"
    rm -f "/tmp/ctx-$1.rgb"
}
# Entry menu on alpha.txt (cell 1: x 520, cell row y 244;
# +24 since v0.0.25 tab bar).
xdotool mousemove 520 244 click 3
sleep 1
grep -q "FILES_MENU_ENTRY" /tmp/ctx-files.log || { echo "CTX_FAIL: files entry menu missing"; exit 1; }
cap99 files-file-menu
xdotool key Escape
sleep 0.5
# Select alpha.txt and cut it with Ctrl+X.
xdotool mousemove 520 244 click 1
sleep 0.5
xdotool key ctrl+x
sleep 0.5
grep -q "FILES_CLIP cut" /tmp/ctx-files.log || { echo "CTX_FAIL: cut did not register"; exit 1; }
# Open dest/ and paste via the space menu (moves the file).
xdotool mousemove 404 244 click 1 click 1
sleep 1
xdotool mousemove 700 500 click 3
sleep 1
cap99 files-space-menu
# Menu order (v0.0.26): New Tab / Close Tab / New Smart Folder /
# New Folder / New File ▸ / Create Launcher… / Paste — 7th selectable.
xdotool key Down Down Down Down Down Down Return
sleep 1
[ -f "$HOME/ctxfix/dest/alpha.txt" ] && [ ! -f "$HOME/ctxfix/alpha.txt" ] || { echo "CTX_FAIL: cut/paste did not move alpha.txt"; ls -la "$HOME/ctxfix" "$HOME/ctxfix/dest"; exit 1; }
echo "FILES_CUT_PASTE_OK"
# New Folder via the space menu (4th selectable since v0.0.26:
# New Tab / Close Tab / New Smart Folder precede it).
xdotool mousemove 700 500 click 3
sleep 1
xdotool key Down Down Down Return
sleep 1
[ -d "$HOME/ctxfix/dest/Untitled Folder" ] || { echo "CTX_FAIL: New Folder via menu failed"; ls "$HOME/ctxfix/dest"; exit 1; }
echo "FILES_NEW_FOLDER_OK"
# Inline rename via the entry menu (folder is cell 0 in dest;
# v0.0.17 folder menu: Open/Get Info/Quick Peek/sep/Cut/Copy/
# Paste/Copy Path/Duplicate/Make Alias/Rename = 9 Downs).
xdotool mousemove 404 244 click 3
sleep 1
cap99 files-entry-menu
xdotool key Down Down Down Down Down Down Down Down Down Return
sleep 0.7
grep -q "FILES_RENAME_BEGIN" /tmp/ctx-files.log || { echo "CTX_FAIL: rename did not begin"; exit 1; }
xdotool type "Renamed"
xdotool key Return
sleep 1
[ -d "$HOME/ctxfix/dest/Renamed" ] || { echo "CTX_FAIL: rename did not land on disk"; ls "$HOME/ctxfix/dest"; exit 1; }
echo "FILES_RENAME_OK"
# Get Info via the entry menu (folder: Open/Open Terminal Here/Get Info).
xdotool mousemove 404 244 click 3
sleep 1
xdotool key Down Down Return
sleep 1
grep -q "FILES_INFO" /tmp/ctx-files.log || { echo "CTX_FAIL: Get Info did not open"; exit 1; }
cap99 files-info
xdotool mousemove 430 436 click 1
sleep 0.5
pkill -x markhor-files 2>/dev/null || true
sleep 1
# Notes editor menu: Select All -> Copy -> Paste, all real.
setsid env MARKHOR_NOTES_GEOMETRY=160,110,880,560 target/debug/markhor-notes >/tmp/ctx-notes.log 2>&1 &
sleep 3
grep -q "NOTES_READY" /tmp/ctx-notes.log || { echo "CTX_FAIL: notes not ready"; cat /tmp/ctx-notes.log; exit 1; }
xdotool mousemove 500 300 click 3
sleep 1
grep -q "NOTES_MENU_EDITOR" /tmp/ctx-notes.log || { echo "CTX_FAIL: notes editor menu missing"; exit 1; }
cap99 notes-editor-menu
# v0.0.17 editor menu rows: Undo/sep/Cut/Copy/Paste/Select All
# centres +18/+53/+79/+105/+131. Select All:
xdotool mousemove 520 431 click 1
sleep 0.7
xdotool mousemove 500 300 click 3
sleep 1
# Copy row centre: card + (20, 79).
xdotool mousemove 520 379 click 1
sleep 0.7
grep -q "NOTES_COPY" /tmp/ctx-notes.log || { echo "CTX_FAIL: notes copy did not happen"; exit 1; }
# Click into the editor (clears selection), then Paste.
xdotool mousemove 600 400 click 1
sleep 0.5
xdotool mousemove 500 300 click 3
sleep 1
# Paste row centre: card + (20, 105).
xdotool mousemove 520 405 click 1
sleep 0.7
grep -q "NOTES_PASTE" /tmp/ctx-notes.log || { echo "CTX_FAIL: notes paste did not happen"; exit 1; }
echo "NOTES_MENU_OK"
pkill -x markhor-notes 2>/dev/null || true
sleep 1

# ---------- Part C: submenu click dispatches the SUBMENU item ----------
# (v0.0.14 route_root fix.) While the P8 pointer grab is active,
# X delivers every press/motion to the grab window (level 0)
# with coordinates relative to it, so e.event-based routing sent
# a click on a submenu row to the PARENT level: the row at that
# root y is "Create Launcher…" and the template file was never
# created (found live in the 11:11 v014 run). route_root routes
# by root coordinates instead, so the click must land on the
# submenu item: "From Template: Letter.txt" copies the template
# onto disk (FILES_NEW_FILE_TEMPLATE) and the parent action
# (FILES_CREATE_LAUNCHER) must NOT appear.
mkdir -p "$HOME/Templates" "$HOME/ctxfix/sub"
printf 'template body\n' > "$HOME/Templates/Letter.txt"
setsid target/debug/markhor-files "$HOME/ctxfix/sub" >/tmp/ctx-files-sub.log 2>&1 &
sleep 3
grep -q "FILES_READY" /tmp/ctx-files-sub.log || { echo "CTX_FAIL: sub files not ready"; cat /tmp/ctx-files-sub.log; exit 1; }
# Space menu on bare space (Files is 900x560+120+80; the dir is
# empty, so (700,500) is bare). v0.0.17 space menu is taller
# (340px) and clamps up: card at (700,456), rows 26px, padding
# 5 — "New File" is row 1, centre y 500.
xdotool mousemove 700 500 click 3
sleep 1
grep -q "FILES_MENU_SPACE" /tmp/ctx-files-sub.log || { echo "CTX_FAIL: sub space menu missing"; exit 1; }
# Hover "New File" to open the submenu on hover.
xdotool mousemove 710 500
sleep 1
# The submenu window is the new root child 62px tall (2 rows x
# 26 + 2 x 5 padding; mg=0 standalone, no _MARKHOR_COMPOSITOR
# property, so window geometry IS card geometry). Poll briefly:
# the submenu opens on the hover motion event.
SUBGEO=""
for _ in 1 2 3 4 5 6; do
    SUBGEO=$(xwininfo -root -tree | grep "(has no name)" | grep "x62+" | head -1)
    [ -n "$SUBGEO" ] && break
    sleep 0.5
done
[ -n "$SUBGEO" ] || { echo "CTX_FAIL: submenu window did not appear"; xwininfo -root -tree | tail -6; exit 1; }
SUBW=$(echo "$SUBGEO" | grep -o "[0-9]*x62" | cut -dx -f1)
SUBX=$(echo "$SUBGEO" | grep -o "+[0-9]*+[0-9]*" | head -1 | cut -d+ -f2)
SUBY=$(echo "$SUBGEO" | grep -o "+[0-9]*+[0-9]*" | head -1 | cut -d+ -f3)
echo "SUBMENU_GEOM x=$SUBX y=$SUBY w=$SUBW h=62"
# "From Template: Letter.txt" is submenu row 1: centre
# (SUBX + SUBW/2, SUBY + 5 + 26 + 13).
xdotool mousemove $((SUBX + SUBW / 2)) $((SUBY + 44)) click 1
sleep 1
grep -q "FILES_NEW_FILE_TEMPLATE $HOME/ctxfix/sub/Letter.txt" /tmp/ctx-files-sub.log || { echo "CTX_FAIL: submenu template action did not dispatch"; tail -5 /tmp/ctx-files-sub.log; exit 1; }
[ -f "$HOME/ctxfix/sub/Letter.txt" ] || { echo "CTX_FAIL: template file not created on disk"; ls "$HOME/ctxfix/sub"; exit 1; }
grep -q "template body" "$HOME/ctxfix/sub/Letter.txt" || { echo "CTX_FAIL: template file content wrong"; exit 1; }
grep -q "FILES_CREATE_LAUNCHER" /tmp/ctx-files-sub.log && { echo "CTX_FAIL: parent action dispatched instead of submenu item"; exit 1; } || true
echo "SUBMENU_CLICK_OK"
pkill -x markhor-files 2>/dev/null || true
sleep 1
kill $_XV 2>/dev/null || true
echo "CONTEXT_MENU_PROOF_OK"
