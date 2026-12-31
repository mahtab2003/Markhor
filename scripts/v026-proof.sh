#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# v026-proof.sh — v0.0.26 proof, real XTest input, comp-on:
#  (1) Files smart folders (create from search, live results,
#      edit, delete, CLI), tab overflow menu, drag-onto-tab.
#  (2) Screenshot annotate completion: Highlight tool, undo/
#      redo buttons, colour, text, Done-saves, large-image
#      scaling (1600x1000 fits window, saved full-res).
#      (Pen/rect/arrow/text/undo/save already existed; the
#      matrix row claiming no interactive UI was stale.)
#  (3) Photos free-form crop (drag handle), brightness slider
#      drag, per-photo edit history + Undo Edit, Revert.
# Captures docs/screenshots/v0.0.26/ (light + dark).
set -e
cd "$(dirname "$0")/.."
export PATH="$HOME/.cargo/bin:$PATH"
export CARGO_BUILD_JOBS=2 LIBRARY_PATH="$PWD/tools/lib"
cargo build 2>/dev/null
cargo build --examples 2>/dev/null || true
export PATH="$PWD/target/debug:$PWD/assets/terminal:$PATH"
OUT=docs/screenshots/v0.0.26
mkdir -p "$OUT"
. "$(dirname "$0")/proof-common.sh"

fail() { echo "V026_FAIL: $1"; exit 1; }
W=1920; H=1080
export HOME="$PWD/target/v026-home-$RUN_ID"
export TMPDIR="$PWD/target/v026-tmp-$RUN_ID"
rm -rf "$HOME" "$TMPDIR"
mkdir -p "$HOME/.config/markhor" "$HOME/.local/share/applications" \
  "$HOME/.cache/markhor" "$HOME/Pictures" "$HOME/Documents" \
  "$HOME/Desktop" "$HOME/Downloads" "$HOME/Music" "$TMPDIR"
cp assets/applications/*.desktop "$HOME/.local/share/applications/" 2>/dev/null || true
printf 'comp_mode = "on"\n' > "$HOME/.config/markhor/wm.toml"
printf 'mode = "light"\n' > "$HOME/.config/markhor/theme.toml"
printf 'alpha report\n' > "$HOME/Documents/alpha-report.txt"
printf 'beta report\n' > "$HOME/Documents/beta-report.txt"
printf 'gamma notes\n' > "$HOME/Documents/gamma-notes.txt"
printf 'beach\n' > "$HOME/Pictures/beach.txt"
python3 - "$HOME" <<'PYEOF'
import os, sys
from PIL import Image, ImageDraw
home = sys.argv[1]
img = Image.new("RGB", (800, 600), (200, 60, 60))
d = ImageDraw.Draw(img)
d.rectangle([200, 0, 600, 600], fill=(60, 160, 220))
d.rectangle([0, 400, 800, 600], fill=(250, 200, 40))
d.ellipse([320, 180, 480, 340], fill=(255, 255, 255))
img.save(os.path.join(home, "Pictures/a-photo.png"))
shot = Image.new("RGB", (1600, 1000), (240, 240, 245))
d = ImageDraw.Draw(shot)
d.rectangle([100, 100, 900, 300], fill=(180, 200, 230))
d.rectangle([100, 400, 700, 450], fill=(120, 120, 130))
d.rectangle([100, 500, 700, 550], fill=(120, 120, 130))
shot.save(os.path.join(home, "Pictures/shot.png"))
PYEOF
cp "$HOME/Pictures/a-photo.png" "$TMPDIR/photo-orig.png"

export XDG_RUNTIME_DIR="$TMPDIR/run"
mkdir -p "$XDG_RUNTIME_DIR"; chmod 700 "$XDG_RUNTIME_DIR"
eval "$(dbus-daemon --session --fork --print-address=1 --print-pid=1 | awk 'NR==1{print "DBUS_SESSION_BUS_ADDRESS="$1} NR==2{print "DBUS_PID="$1}')"
export DBUS_SESSION_BUS_ADDRESS DBUS_PID
SLOG="$TMPDIR/session.log"
cleanup() {
    for p in markhor-session markhor-wm markhor-panel markhor-dock markhor-launcher markhor-notify markhor-theme \
             markhor-widgets markhor-files markhor-photos markhor-screenshot; do
        pkill -x "$(printf %.15s "$p")" 2>/dev/null || true
    done
    [ -n "${DBUS_PID:-}" ] && kill $DBUS_PID 2>/dev/null || true
    [ -n "${_XV:-}" ] && kill $_XV 2>/dev/null || true
    rm -rf "$LOCKDIR" "$HOME" "$TMPDIR" 2>/dev/null || true
}
trap cleanup EXIT
cap() {
    _ov=$(xprop -root _MARKHOR_COMPOSITOR_OVERLAY 2>/dev/null | grep -o "0x[0-9a-f]*" | head -1)
    OV_ID="$_ov" OV_W=$W OV_H=$H OV_OUT="$TMPDIR/cap.rgb" \
        target/debug/examples/ovdump >/dev/null 2>&1 || fail "capture $1"
    python3 -c "
from PIL import Image
d = open('$TMPDIR/cap.rgb','rb').read()
Image.frombytes('RGB', ($W,$H), d, 'raw', 'BGRX').save('$OUT/$1.png')
"
    rm -f "$TMPDIR/cap.rgb"
    echo "CAP_OK $1"
}
wait_log() {
    i=0; _max=$((${4:-30} * 2))
    while [ $i -lt $_max ]; do
        grep -q "$2" "$1" 2>/dev/null && return 0
        sleep 0.5; i=$((i + 1))
    done
    echo "--- tail $1"; tail -20 "$1" 2>/dev/null || true
    fail "timeout waiting for $3 ($2)"
}
drag() { # x1 y1 x2 y2
    xdotool mousemove "$1" "$2"; sleep 0.3
    xdotool mousedown 1; sleep 0.3
    xdotool mousemove $(( ($1 + $3) / 2 )) $(( ($2 + $4) / 2 )); sleep 0.3
    xdotool mousemove "$3" "$4"; sleep 0.3
    xdotool mouseup 1; sleep 0.8
}

Xvfb $DISP -screen 0 ${W}x${H}x24 >/dev/null 2>&1 &
_XV=$!
sleep 1
export DISPLAY=$DISP
markhor-session >"$SLOG" 2>&1 &
i=0
while [ $i -lt 40 ]; do grep -q SESSION_STARTED "$SLOG" 2>/dev/null && break; sleep 0.5; i=$((i+1)); done
grep -q SESSION_STARTED "$SLOG" || { tail -20 "$SLOG"; fail "session did not start"; }

# --- (1) Files smart folders + overflow + drag-onto-tab ---
# Window 80,60 900x560. Sidebar smart header local y~212,
# first row centre local (95,245) -> root (175,305).
setsid env MARKHOR_FILES_GEOMETRY=80,60,900,560 markhor-files "$HOME/Documents" \
    >"$TMPDIR/files.log" 2>&1 &
sleep 2.5
FWID=$(xdotool search --class Markhor-files | head -1)
[ -n "$FWID" ] || fail "files window missing"
xdotool windowactivate "$FWID" 2>/dev/null || true; sleep 0.5
wait_log "$TMPDIR/files.log" "FILES_SMART_LOADED count=0" "no smart folders at launch" 10
cap light-files-smart-empty
# Search field local (809,61) -> root (889,121); type query.
xdotool mousemove 889 121 click 1; sleep 0.5
xdotool type --delay 40 "report"; sleep 1.2
wait_log "$TMPDIR/files.log" "FILES_SEARCH_RECURSIVE .*q=report results=2" "search report finds 2" 10
cap light-files-search-report
# Cmd+Shift+S (Cmd = Super+Ctrl) -> create dialog, name selected.
xdotool key super+ctrl+shift+s; sleep 0.8
wait_log "$TMPDIR/files.log" "FILES_SMART_DIALOG mode=create" "smart create dialog" 10
cap light-files-smart-dialog
xdotool type --delay 40 "Reports"; sleep 0.4
xdotool key Return; sleep 1
wait_log "$TMPDIR/files.log" "FILES_SMART_CREATED name=Reports" "smart folder created" 10
wait_log "$TMPDIR/files.log" "FILES_SMART_OPEN name=Reports .*results=2" "smart folder opens with 2 live results" 10
cap light-files-smart-reports
grep -q "Reports" "$HOME/.config/markhor/files-smart-folders.toml" \
    || fail "smart folder not persisted: $(cat "$HOME/.config/markhor/files-smart-folders.toml" 2>/dev/null)"
echo "FILES_SMART_GUI_OK"
# Live: a new matching file appears on revisit.
printf 'delta report\n' > "$HOME/Documents/delta-report.txt"
# Click Documents in sidebar (local ~(95,105) -> root (175,165)),
# then the Reports smart row root (175,305).
xdotool mousemove 175 165 click 1; sleep 0.8
xdotool mousemove 175 337 click 1; sleep 1
wait_log "$TMPDIR/files.log" "FILES_SMART_RESULTS name=Reports results=3" "smart results live-update to 3" 10
cap light-files-smart-live
# Edit via right-click on smart row -> menu; Edit... ~+85 below top.
xdotool mousemove 175 337 click 3; sleep 0.8
wait_log "$TMPDIR/files.log" "FILES_MENU_SMART" "smart row context menu" 10
cap light-files-smart-menu
xdotool mousemove 215 422 click 1; sleep 0.8
wait_log "$TMPDIR/files.log" "FILES_SMART_DIALOG mode=edit" "smart edit dialog" 10
cap light-files-smart-edit
xdotool type --delay 40 "My Reports"; sleep 0.4
xdotool key Return; sleep 1
wait_log "$TMPDIR/files.log" "FILES_SMART_EDITED name=My Reports" "smart folder renamed via edit" 10
# CLI surface.
markhor-files --smart-list >"$TMPDIR/s1.log" 2>&1 || fail "smart-list: $(cat "$TMPDIR/s1.log")"
grep -q "My Reports" "$TMPDIR/s1.log" || fail "smart-list missing My Reports: $(cat "$TMPDIR/s1.log")"
markhor-files --smart-show "My Reports" >"$TMPDIR/s2.log" 2>&1 || fail "smart-show: $(cat "$TMPDIR/s2.log")"
grep -q "delta-report" "$TMPDIR/s2.log" || fail "smart-show live results missing delta: $(cat "$TMPDIR/s2.log")"
echo "FILES_SMART_CLI_OK"
# Tab overflow: open tabs until 6+ (overflow at 6 in 900px).
n=0
while [ $n -lt 6 ]; do xdotool key ctrl+t; sleep 0.5; n=$((n+1)); done
sleep 0.8
wait_log "$TMPDIR/files.log" "FILES_TAB_OVERFLOW visible=5 hidden=" "tab overflow appears" 10
cap light-files-tab-overflow
# Overflow button local (873,94) -> root (953,154).
xdotool mousemove 953 154 click 1; sleep 0.8
wait_log "$TMPDIR/files.log" "FILES_TAB_OVERFLOW_MENU hidden=" "overflow menu lists hidden tabs" 10
cap light-files-tab-overflow-menu
xdotool key Escape; sleep 0.5
echo "FILES_TAB_OVERFLOW_OK"
pkill -x markhor-files 2>/dev/null || true; sleep 0.7

# Drag-onto-tab in a fresh 2-tab window: tab1 Documents,
# tab2 Pictures; drag a Documents file onto tab2 -> moved.
rm -f "$HOME/.config/markhor/files-ui.toml"
setsid env MARKHOR_FILES_GEOMETRY=80,60,900,560 markhor-files "$HOME/Documents" \
    >"$TMPDIR/files2.log" 2>&1 &
sleep 2.5
FWID=$(xdotool search --class Markhor-files | head -1)
xdotool windowactivate "$FWID" 2>/dev/null || true; sleep 0.5
xdotool key ctrl+t; sleep 0.7
# Sidebar Pictures: find via v025 coords scaled: local (95,161)
# in 1100-wide window was Pictures; sidebar rows unchanged.
xdotool mousemove 175 243 click 1; sleep 0.8
wait_log "$TMPDIR/files2.log" "FILES_NAV path=$HOME/Pictures" "tab2 Pictures" 10
# Back to tab1 (first pill local ~(300,94) -> root (380,154)).
xdotool mousemove 380 154 click 1; sleep 0.8
wait_log "$TMPDIR/files2.log" "FILES_TAB_SWITCH index=0 .*Documents" "tab1 Documents" 10
cap light-files-drag-tab-before
# First grid cell local ~(264,152) -> root (344,212); second
# pill centre local ~(540,94) -> root (620,154). Plain = move.
drag 350 270 620 154
wait_log "$TMPDIR/files2.log" "FILES_DROP_TAB index=1 copy=false" "drop onto tab moves" 10
cap light-files-drag-tab-after
# Exactly one Documents file must now be in Pictures.
moved=$(ls "$HOME/Pictures" | grep -c "report\|notes" || true)
[ "$moved" = "1" ] || fail "expected 1 file moved to Pictures, got $moved: $(ls "$HOME/Pictures")"
echo "FILES_DRAG_TAB_OK moved=$moved"
pkill -x markhor-files 2>/dev/null || true; sleep 0.7

# --- (2) Screenshot annotate: highlight/undo/redo/text/save ---
setsid markhor-screenshot --annotate "$HOME/Pictures/shot.png" \
    >"$TMPDIR/shot.log" 2>&1 &
sleep 2
wait_log "$TMPDIR/shot.log" "SCREENSHOT_ANNOTATE_READY .*image=1600x1000" "annotate ready, large image" 10
grep -q "width=1200" "$TMPDIR/shot.log" || fail "annotate window not fit-scaled: $(grep READY "$TMPDIR/shot.log")"
cap light-annotate-open
# Window at 90,60. Highlight button local centre (107,25)
# -> root (197,85). Drag across the title block on canvas:
# canvas local (16,50) 1168x657; drag local (120,110)->(560,110)
# -> root (210,170)->(650,170).
xdotool mousemove 218 85 click 1; sleep 0.5
wait_log "$TMPDIR/shot.log" "SCREENSHOT_ANNOTATE_TOOL tool=highlight" "highlight tool selected" 10
drag 210 170 650 170
wait_log "$TMPDIR/shot.log" "SCREENSHOT_ANNOTATE_OP tool=highlight count=1" "highlight stroke recorded" 10
cap light-annotate-highlight
# Arrow tool local (281,25) -> root (371,85); drag on canvas.
xdotool mousemove 426 85 click 1; sleep 0.5
drag 250 300 520 420
wait_log "$TMPDIR/shot.log" "SCREENSHOT_ANNOTATE_OP tool=arrow count=2" "arrow recorded" 10
# Undo button local (405,25) -> root (495,85); Redo (461,25)->(551,85).
xdotool mousemove 575 85 click 1; sleep 0.6
wait_log "$TMPDIR/shot.log" "SCREENSHOT_ANNOTATE_UNDO count=1" "undo button" 10
xdotool mousemove 644 85 click 1; sleep 0.6
wait_log "$TMPDIR/shot.log" "SCREENSHOT_ANNOTATE_REDO count=2" "redo button" 10
# Text tool local (341,25) -> root (431,85); click canvas, type.
xdotool mousemove 498 85 click 1; sleep 0.5
xdotool mousemove 300 520 click 1; sleep 0.5
xdotool type --delay 40 "Look here"; sleep 0.4
xdotool key Return; sleep 0.6
wait_log "$TMPDIR/shot.log" "SCREENSHOT_ANNOTATE_OP tool=text count=3" "text recorded" 10
cap light-annotate-marks
# Done (local centre (1160,25) -> root (1250,85)) saves.
xdotool mousemove 1250 85 click 1; sleep 1
wait_log "$TMPDIR/shot.log" "SCREENSHOT_ANNOTATE_DONE saved=true" "done saves" 10
python3 - "$HOME/Pictures/shot.png" <<'PYEOF' || fail "annotated file checks"
import sys
from PIL import Image
img = Image.open(sys.argv[1]).convert("RGB")
assert img.size == (1600, 1000), img.size  # full resolution kept
# Highlight: image coords of drag start ((120-16)/0.73, (110-50)/0.73)
# ~ (142, 82)... sample a band for yellowish pixels.
found = 0
for y in range(60, 200):
    for x in range(150, 800, 7):
        r, g, b = img.getpixel((x, y))
        if r > 200 and g > 180 and b < 170:
            found += 1
assert found > 20, f"highlight pixels not found ({found})"
print("ANNOTATE_PIXELS_OK highlight_samples=", found)
PYEOF
echo "SCREENSHOT_ANNOTATE_OK"
pkill -x markhor-screens 2>/dev/null || true; sleep 0.5

# --- (3) Photos free crop + slider + history/undo ---
setsid env MARKHOR_PHOTOS_GEOMETRY=80,60,980,620 markhor-photos \
    >"$TMPDIR/photos.log" 2>&1 &
sleep 2.5
HWID=$(xdotool search --name '^Photos$' | head -1)
[ -n "$HWID" ] || fail "photos window missing"
xdotool windowactivate "$HWID" 2>/dev/null || true; sleep 0.5
# First grid cell root (386,186) (v024); a-photo sorts first.
xdotool mousemove 386 186 click 1; sleep 1
# Edit button root (674,87).
xdotool mousemove 852 90 click 1; sleep 1
cap light-photos-edit-panel
# Free crop button local (849,181) -> root (929,241).
xdotool mousemove 929 241 click 1; sleep 0.8
wait_log "$TMPDIR/photos.log" "PHOTOS_EDIT_CROP label=Free" "free crop overlay" 10
cap light-photos-free-crop
# Drag SE handle: v0.0.30 the preview IS the cropped image
# (disp local (60,87,600x450)), so the SE handle is the
# preview corner local (660,537) -> root (740,597). Dragging
# +75/+56px is +0.125 preview fractions = +0.1 original
# (sub-rect 0.8): rect .1,.1,.9,.9.
drag 740 597 815 653
wait_log "$TMPDIR/photos.log" "PHOTOS_EDIT_CROP label=Free rect=0.100,0.100,0.900,0.900" "crop handle drag resizes rect" 10
cap light-photos-crop-dragged
# Brightness slider: track local x 790..910, row y254+13=267
# -> root y 327; drag knob from centre root (930,327) to
# x=880 local -> root (960,327) = +50.
drag 930 327 960 327
wait_log "$TMPDIR/photos.log" "PHOTOS_EDIT_SLIDER which=brightness value=50" "brightness slider drag to +50" 10
cap light-photos-slider
# Apply local (850,389) -> root (930,449).
xdotool mousemove 930 449 click 1; sleep 1.5
wait_log "$TMPDIR/photos.log" "PHOTOS_EDIT_APPLIED .*crop=Free brightness=50" "apply free crop + brightness" 10
wait_log "$TMPDIR/photos.log" "PHOTOS_HISTORY_RECORDED" "history recorded" 10
python3 - "$HOME/Pictures/a-photo.png" <<'PYEOF' || fail "applied photo size"
import sys
from PIL import Image
img = Image.open(sys.argv[1])
assert img.size == (720, 540), img.size
print("PHOTOS_CROP_SIZE_OK", img.size)
PYEOF
cap light-photos-history
markhor-photos --history "$HOME/Pictures/a-photo.png" >"$TMPDIR/h1.log" 2>&1 \
    || fail "history CLI: $(cat "$TMPDIR/h1.log")"
grep -q "entries=1" "$TMPDIR/h1.log" || fail "history entries!=1: $(cat "$TMPDIR/h1.log")"
grep -q "Crop 720x540" "$TMPDIR/h1.log" || fail "history summary: $(cat "$TMPDIR/h1.log")"
echo "PHOTOS_HISTORY_OK"
# Undo Edit local (791,421) -> root (871,481): restores 800x600.
xdotool mousemove 871 481 click 1; sleep 1.2
wait_log "$TMPDIR/photos.log" "PHOTOS_HISTORY_UNDO" "undo edit" 10
python3 - "$HOME/Pictures/a-photo.png" "$TMPDIR/photo-orig.png" <<'PYEOF' || fail "undo restores original bytes"
import sys
a = open(sys.argv[1], "rb").read(); b = open(sys.argv[2], "rb").read()
assert a == b, "undo did not restore byte-identical original"
print("PHOTOS_UNDO_BYTES_OK")
PYEOF
cap light-photos-undone
pkill -x markhor-photos 2>/dev/null || true; sleep 0.7

# --- Dark captures ---
printf 'mode = "dark"\n' > "$HOME/.config/markhor/theme.toml"
sleep 2
setsid env MARKHOR_FILES_GEOMETRY=80,60,900,560 markhor-files "$HOME/Documents" \
    >"$TMPDIR/files-dark.log" 2>&1 &
sleep 2.5
xdotool mousemove 175 337 click 1; sleep 1
cap dark-files-smart
pkill -x markhor-files 2>/dev/null || true; sleep 0.7
setsid markhor-screenshot --annotate "$HOME/Pictures/shot.png" \
    >"$TMPDIR/shot-dark.log" 2>&1 &
sleep 2
cap dark-annotate
pkill -x markhor-screens 2>/dev/null || true; sleep 0.5
setsid env MARKHOR_PHOTOS_GEOMETRY=80,60,980,620 markhor-photos \
    >"$TMPDIR/photos-dark.log" 2>&1 &
sleep 2.5
xdotool mousemove 386 186 click 1; sleep 1
xdotool mousemove 852 90 click 1; sleep 1
xdotool mousemove 929 241 click 1; sleep 0.8
cap dark-photos-edit
pkill -x markhor-photos 2>/dev/null || true; sleep 0.5
printf 'mode = "light"\n' > "$HOME/.config/markhor/theme.toml"

python3 - <<'PYEOF'
import hashlib, os
OUT = "docs/screenshots/v0.0.26"
names = sorted(f for f in os.listdir(OUT) if f.endswith(".png"))
assert len(names) >= 12, names
hashes = {}
for n in names:
    h = hashlib.md5(open(os.path.join(OUT, n), "rb").read()).hexdigest()
    assert h not in hashes, f"byte-identical duplicates: {n} == {hashes[h]}"
    hashes[h] = n
print(f"SHOTS_OK count={len(names)} duplicates=0")
PYEOF
python3 scripts/audit-broken-spaces.py "$OUT" || fail "broken spaces audit failed"
echo "V026_PROOF_OK"
