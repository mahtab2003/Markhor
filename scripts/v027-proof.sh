#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# v027-proof.sh — v0.0.27 proof, real XTest input, comp-on:
#  (1) Files hover-spring tab switching: dragging a file over
#      an inactive tab for spring_tab_delay_ms (600) switches
#      to it; the drop then lands in that tab's folder (disk
#      asserted). A quick drag onto a tab still drops onto it
#      without springing (v0.0.26 behaviour preserved).
#  (2) Photos live adjustment preview: brightness slider
#      changes the displayed pixels BEFORE Apply while the
#      file on disk stays byte-identical; Apply writes +
#      records history; closing the panel reverts the display.
#  (3) Screenshot annotate toolbar below 809px: wraps to two
#      rows at 700px (no overlap; Done hit-tested at its
#      wrapped position and saves), one row at 1280px.
# Captures docs/screenshots/v0.0.27/ (light + dark).
# Cleanup is PID-scoped only (no name-based pkill).
set -e
cd "$(dirname "$0")/.."
export PATH="$HOME/.cargo/bin:$PATH"
export CARGO_BUILD_JOBS=2 LIBRARY_PATH="$PWD/tools/lib"
cargo build 2>/dev/null
cargo build --examples 2>/dev/null || true
export PATH="$PWD/target/debug:$PWD/assets/terminal:$PATH"
OUT=docs/screenshots/v0.0.27
mkdir -p "$OUT"
. "$(dirname "$0")/proof-common.sh"

fail() { echo "V027_FAIL: $1"; exit 1; }
W=1920; H=1080
export HOME="$PWD/target/v027-home-$RUN_ID"
export TMPDIR="$PWD/target/v027-tmp-$RUN_ID"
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
shot.save(os.path.join(home, "Pictures/shot.png"))
PYEOF
cp "$HOME/Pictures/a-photo.png" "$TMPDIR/photo-orig.png"

export XDG_RUNTIME_DIR="$TMPDIR/run"
mkdir -p "$XDG_RUNTIME_DIR"; chmod 700 "$XDG_RUNTIME_DIR"
eval "$(dbus-daemon --session --fork --print-address=1 --print-pid=1 | awk 'NR==1{print "DBUS_SESSION_BUS_ADDRESS="$1} NR==2{print "DBUS_PID="$1}')"
export DBUS_SESSION_BUS_ADDRESS DBUS_PID
SLOG="$TMPDIR/session.log"
APP_PIDS=""
kill_pid() { [ -n "${1:-}" ] && kill "$1" 2>/dev/null || true; }
cleanup() {
    for p in $APP_PIDS; do kill_pid "$p"; done
    # Session components are children of markhor-session: kill by
    # recorded parentage, never by name.
    if [ -n "${SESSION_PID:-}" ]; then
        for p in $(pgrep -P "$SESSION_PID" 2>/dev/null || true); do kill_pid "$p"; done
        kill_pid "$SESSION_PID"
    fi
    kill_pid "${DBUS_PID:-}"
    kill_pid "${_XV:-}"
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
stop_app() { kill_pid "$1"; sleep 0.7; }

Xvfb $DISP -screen 0 ${W}x${H}x24 >/dev/null 2>&1 &
_XV=$!
sleep 1
export DISPLAY=$DISP
markhor-session >"$SLOG" 2>&1 &
SESSION_PID=$!
i=0
while [ $i -lt 40 ]; do grep -q SESSION_STARTED "$SLOG" 2>/dev/null && break; sleep 0.5; i=$((i+1)); done
grep -q SESSION_STARTED "$SLOG" || { tail -20 "$SLOG"; fail "session did not start"; }

# --- (1) Files hover-spring tab switching ---
# Window 80,60 900x560 (v026 geometry): tab pills local
# x 202..422 / 426..646, y 83..105 -> centres root
# (392,154) / (616,154); first grid cell root (344,212).
MARKHOR_FILES_GEOMETRY=80,60,900,560 markhor-files "$HOME/Documents" \
    >"$TMPDIR/files.log" 2>&1 &
FILES_PID=$!; APP_PIDS="$APP_PIDS $FILES_PID"
sleep 2.5
FWID=$(xdotool search --class Markhor-files | head -1)
[ -n "$FWID" ] || fail "files window missing"
xdotool windowactivate "$FWID" 2>/dev/null || true; sleep 0.5
xdotool key ctrl+t; sleep 0.7
xdotool mousemove 175 243 click 1; sleep 0.8
wait_log "$TMPDIR/files.log" "FILES_NAV path=$HOME/Pictures" "tab2 Pictures" 10
xdotool mousemove 392 154 click 1; sleep 0.8
wait_log "$TMPDIR/files.log" "FILES_TAB_SWITCH index=0 .*Documents" "tab1 Documents (plain click)" 10
cap light-files-spring-before
# Drag alpha-report (first cell) onto the Pictures tab and
# HOLD past the 600ms spring delay: the tab must switch
# mid-drag, then releasing over the content drops into
# Pictures.
xdotool mousemove 350 270; sleep 0.3
xdotool mousedown 1; sleep 0.3
xdotool mousemove 480 180; sleep 0.3
xdotool mousemove 616 154; sleep 1.4
wait_log "$TMPDIR/files.log" "FILES_TAB_SPRING index=1 delay_ms=600" "hover-spring switches tab" 10
wait_log "$TMPDIR/files.log" "FILES_TAB_SWITCH index=1 .*Pictures" "sprung tab is Pictures" 10
cap light-files-spring-switched
xdotool mousemove 780 510; sleep 0.4
xdotool mouseup 1; sleep 1
wait_log "$TMPDIR/files.log" "FILES_DROP copy=false into=$HOME/Pictures items=1" "spring drop lands in Pictures" 10
[ -f "$HOME/Pictures/alpha-report.txt" ] || fail "alpha-report not in Pictures: $(ls "$HOME/Pictures")"
[ ! -e "$HOME/Documents/alpha-report.txt" ] || fail "alpha-report still in Documents"
cap light-files-spring-dropped
echo "FILES_SPRING_OK"
# Quick drag onto a tab (release before the delay) still
# drops onto it without springing: back to Documents tab,
# drag beta-report onto Pictures tab fast.
xdotool mousemove 392 154 click 1; sleep 0.8
wait_log "$TMPDIR/files.log" "FILES_TAB_SWITCH index=0 .*Documents" "back to Documents" 10
springs_before=$(grep -c "FILES_TAB_SPRING index=" "$TMPDIR/files.log" || true)
drag 350 270 616 154
wait_log "$TMPDIR/files.log" "FILES_DROP_TAB index=1 copy=false" "quick drag-onto-tab still moves" 10
[ -f "$HOME/Pictures/beta-report.txt" ] || fail "beta-report not moved to Pictures"
springs_after=$(grep -c "FILES_TAB_SPRING index=" "$TMPDIR/files.log" || true)
[ "$springs_before" = "$springs_after" ] || fail "quick drag must not spring ($springs_before -> $springs_after)"
cap light-files-quicktab-after
echo "FILES_QUICK_TAB_OK springs=$springs_after"
stop_app "$FILES_PID"

# --- (2) Photos live adjustment preview ---
MARKHOR_PHOTOS_GEOMETRY=80,60,980,620 markhor-photos >"$TMPDIR/photos.log" 2>&1 &
PHOTOS_PID=$!; APP_PIDS="$APP_PIDS $PHOTOS_PID"
sleep 2.5
HWID=$(xdotool search --name '^Photos$' | head -1)
[ -n "$HWID" ] || fail "photos window missing"
xdotool windowactivate "$HWID" 2>/dev/null || true; sleep 0.5
xdotool mousemove 386 186 click 1; sleep 1
xdotool mousemove 852 90 click 1; sleep 1
cap light-photos-preview-before
# Brightness slider drag to +50 (v026 coords).
drag 930 327 960 327
wait_log "$TMPDIR/photos.log" "PHOTOS_EDIT_SLIDER which=brightness value=50" "brightness slider to +50" 10
wait_log "$TMPDIR/photos.log" "PHOTOS_PREVIEW brightness=50" "live preview rendered" 10
cap light-photos-preview-bright
# Preview pixels changed, disk bytes did not.
python3 - "$OUT/light-photos-preview-before.png" "$OUT/light-photos-preview-bright.png" <<'PYEOF' || fail "preview pixel check"
import sys
from PIL import Image
# Displayed image root (140,147) 600x450; sample image
# (100,100) -> root (215,222): source red (200,60,60),
# +50 brightness -> (255,188,188).
before = Image.open(sys.argv[1]).convert("RGB").getpixel((215, 222))
after = Image.open(sys.argv[2]).convert("RGB").getpixel((215, 222))
print("PREVIEW_PIXELS before=", before, "after=", after)
assert abs(before[0] - 200) < 12 and abs(before[1] - 60) < 12, before
assert after[0] > 240 and after[1] > 160, after
PYEOF
cmp -s "$HOME/Pictures/a-photo.png" "$TMPDIR/photo-orig.png" \
    || fail "file on disk changed before Apply"
echo "PHOTOS_PREVIEW_LIVE_OK disk_unchanged=1"
# Apply writes + history.
xdotool mousemove 930 449 click 1; sleep 1.5
wait_log "$TMPDIR/photos.log" "PHOTOS_EDIT_APPLIED .*brightness=50" "apply brightness" 10
wait_log "$TMPDIR/photos.log" "PHOTOS_HISTORY_RECORDED" "history recorded" 10
cmp -s "$HOME/Pictures/a-photo.png" "$TMPDIR/photo-orig.png" \
    && fail "file on disk unchanged after Apply"
markhor-photos --history "$HOME/Pictures/a-photo.png" >"$TMPDIR/h1.log" 2>&1 \
    || fail "history CLI: $(cat "$TMPDIR/h1.log")"
grep -q "entries=1" "$TMPDIR/h1.log" || fail "history entries!=1: $(cat "$TMPDIR/h1.log")"
cap light-photos-preview-applied
echo "PHOTOS_APPLY_OK"
# Revert display: drag brightness again, then Done closes
# the panel without applying; pixels return to applied
# state and the disk file keeps the applied bytes.
cp "$HOME/Pictures/a-photo.png" "$TMPDIR/photo-applied.png"
drag 930 327 960 327
wait_log "$TMPDIR/photos.log" "PHOTOS_PREVIEW brightness=50" "second preview" 10
# Done button local (900,66) 64x26 -> root (1012,139).
xdotool mousemove 1012 139 click 1; sleep 1
cap light-photos-preview-reverted
python3 - "$OUT/light-photos-preview-applied.png" "$OUT/light-photos-preview-reverted.png" <<'PYEOF' || fail "revert pixel check"
import sys
from PIL import Image
applied = Image.open(sys.argv[1]).convert("RGB").getpixel((215, 222))
# Panel closed: image recentres (area 980 wide), so image
# (100,100) is now at root (345,222).
reverted = Image.open(sys.argv[2]).convert("RGB").getpixel((345, 222))
print("REVERT_PIXELS applied=", applied, "reverted=", reverted)
assert abs(applied[0] - reverted[0]) < 12 and abs(applied[1] - reverted[1]) < 12
PYEOF
cmp -s "$HOME/Pictures/a-photo.png" "$TMPDIR/photo-applied.png" \
    || fail "closing panel changed the file"
echo "PHOTOS_PREVIEW_REVERT_OK"
stop_app "$PHOTOS_PID"

# --- (3) Screenshot annotate toolbar wrap ---
markhor-screenshot --annotate "$HOME/Pictures/shot.png" >"$TMPDIR/shot.log" 2>&1 &
SHOT_PID=$!; APP_PIDS="$APP_PIDS $SHOT_PID"
sleep 2
wait_log "$TMPDIR/shot.log" "SCREENSHOT_ANNOTATE_READY .*image=1600x1000" "annotate ready" 10
wait_log "$TMPDIR/shot.log" "SCREENSHOT_ANNOTATE_LAYOUT width=1200 rows=1" "one row at 1200" 10
cap light-annotate-wide
SWID=$(xdotool search --name '^Annotate Screenshot$' | head -1)
[ -n "$SWID" ] || fail "annotate window missing"
xdotool windowsize "$SWID" 1280 749; sleep 1
wait_log "$TMPDIR/shot.log" "SCREENSHOT_ANNOTATE_LAYOUT width=1280 rows=1" "one row at 1280" 10
cap light-annotate-1280
xdotool windowsize "$SWID" 700 600; sleep 1
wait_log "$TMPDIR/shot.log" "SCREENSHOT_ANNOTATE_LAYOUT width=700 rows=2" "two rows at 700" 10
cap light-annotate-narrow
# Pen stroke on the (pushed-down) canvas, then Done at its
# wrapped row-2 position local (71,46) -> root (185,119):
# hit geometry must match the wrapped drawing.
drag 200 250 500 320
wait_log "$TMPDIR/shot.log" "SCREENSHOT_ANNOTATE_OP tool=pen count=1" "pen stroke at narrow width" 10
cap light-annotate-narrow-marked
xdotool mousemove 312 119 click 1; sleep 1
wait_log "$TMPDIR/shot.log" "SCREENSHOT_ANNOTATE_DONE saved=true" "wrapped Done saves" 10
python3 - "$HOME/Pictures/shot.png" <<'PYEOF' || fail "annotated narrow save checks"
import sys
from PIL import Image
img = Image.open(sys.argv[1]).convert("RGB")
assert img.size == (1600, 1000), img.size
found = 0
for y in range(0, 1000, 3):
    for x in range(0, 1600, 3):
        r, g, b = img.getpixel((x, y))
        if r > 180 and g < 110 and b < 110:
            found += 1
assert found > 10, f"pen pixels not found ({found})"
print("ANNOTATE_NARROW_PIXELS_OK red_samples=", found)
PYEOF
echo "SCREENSHOT_NARROW_OK"
stop_app "$SHOT_PID"

# --- Dark captures ---
printf 'mode = "dark"\n' > "$HOME/.config/markhor/theme.toml"
sleep 2
MARKHOR_FILES_GEOMETRY=80,60,900,560 markhor-files "$HOME/Documents" \
    >"$TMPDIR/files-dark.log" 2>&1 &
FILES_PID=$!; APP_PIDS="$APP_PIDS $FILES_PID"
sleep 2.5
cap dark-files-tabs
stop_app "$FILES_PID"
MARKHOR_PHOTOS_GEOMETRY=80,60,980,620 markhor-photos >"$TMPDIR/photos-dark.log" 2>&1 &
PHOTOS_PID=$!; APP_PIDS="$APP_PIDS $PHOTOS_PID"
sleep 2.5
xdotool mousemove 386 186 click 1; sleep 1
xdotool mousemove 852 90 click 1; sleep 1
# Darken instead: the file already carries +50 from the
# light run, so +50 more would blow the preview to white.
drag 930 327 900 327
sleep 0.8
cap dark-photos-preview
stop_app "$PHOTOS_PID"
markhor-screenshot --annotate "$HOME/Pictures/shot.png" >"$TMPDIR/shot-dark.log" 2>&1 &
SHOT_PID=$!; APP_PIDS="$APP_PIDS $SHOT_PID"
sleep 2
SWID=$(xdotool search --name '^Annotate Screenshot$' | head -1)
xdotool windowsize "$SWID" 700 600; sleep 1
wait_log "$TMPDIR/shot-dark.log" "SCREENSHOT_ANNOTATE_LAYOUT width=700 rows=2" "dark two rows at 700" 10
cap dark-annotate-narrow
stop_app "$SHOT_PID"
printf 'mode = "light"\n' > "$HOME/.config/markhor/theme.toml"

python3 - <<'PYEOF'
import hashlib, os
OUT = "docs/screenshots/v0.0.27"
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
echo "V027_PROOF_OK"
