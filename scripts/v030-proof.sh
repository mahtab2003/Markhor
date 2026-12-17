#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# v030-proof.sh — v0.0.30 proof:
#  (1) Moonlight typing region-limited repaint: perf-suite
#      comp-off 1920x1080 ceilings — spotlight-type (2.46 Mpx
#      before, full-card present per keystroke) and
#      control-center, plus the v0.0.28/v0.0.29 ceilings held.
#  (2) Photos rotate/crop LIVE preview (real XTest input,
#      comp-on): Rotate Right shows the rotated image before
#      Apply with the file byte-identical; Done reverts the
#      display; 1:1 crop shows the centre-cropped image
#      before Apply; Apply writes exactly that (600x600,
#      quadrant pixels), then rotate+Apply rotates the file.
# Captures docs/screenshots/v0.0.30/ (light + dark).
# Cleanup is PID-scoped only (no name-based pkill).
set -e
cd "$(dirname "$0")/.."
export PATH="$HOME/.cargo/bin:$PATH"
export CARGO_BUILD_JOBS=2 LIBRARY_PATH="$PWD/tools/lib"
export TMPDIR="$PWD/target/tmp-build"
mkdir -p "$TMPDIR"
cargo build 2>/dev/null
cargo build --examples 2>/dev/null || true
export PATH="$PWD/target/debug:$PWD/assets/terminal:$PATH"
OUT=docs/screenshots/v0.0.30
mkdir -p "$OUT"
rm -f "$OUT"/*.png
. "$(dirname "$0")/proof-common.sh"

fail() { echo "V030_FAIL: $1"; exit 1; }

python3 scripts/perf-suite.py v030 > target/perf-v030.log 2>&1 \
    || { tail -20 target/perf-v030.log; fail "perf suite"; }
tail -14 target/perf-v030.log
python3 - <<'PYEOF' || fail "perf ceilings"
import json
rows = {r["interaction"]: r for r in json.load(open("target/perf-v030.json"))["rows"]}
def chk(name, key, ceiling):
    v = rows[name][key]
    print(f"PERF {name} {key}={v} ceiling={ceiling}")
    assert v <= ceiling, (name, key, v, ceiling)
# v0.0.30 fixes (before: spotlight-type 2.46, control-center 0.47).
chk("spotlight-type", "repaint_mpx", 1.9)
chk("control-center", "repaint_mpx", 0.8)
# v0.0.29 ceilings held.
chk("launchpad+search", "repaint_mpx", 5)
chk("mission-control", "repaint_mpx", 3)
chk("files-scroll", "repaint_mpx", 13)
# v0.0.28 ceilings held.
chk("window-drag", "repaint_mpx", 10)
chk("window-resize", "repaint_mpx", 40)
chk("dock-hover-mag", "repaint_mpx", 4)
chk("idle-3s", "cpu_total_ms", 170)
print("PERF_CEILINGS_OK")
PYEOF

W=1920; H=1080
export HOME="$PWD/target/v030-home-$RUN_ID"
export TMPDIR="$PWD/target/v030-tmp-$RUN_ID"
rm -rf "$HOME" "$TMPDIR"
mkdir -p "$HOME/.config/markhor" "$HOME/.local/share/applications" \
  "$HOME/.cache/markhor" "$HOME/Pictures" "$HOME/Documents" \
  "$HOME/Desktop" "$HOME/Downloads" "$HOME/Music" "$TMPDIR"
cp assets/applications/*.desktop "$HOME/.local/share/applications/" 2>/dev/null || true
printf 'comp_mode = "on"\n' > "$HOME/.config/markhor/wm.toml"
printf 'mode = "light"\n' > "$HOME/.config/markhor/theme.toml"
printf 'quarterly report\n' > "$HOME/Documents/quarterly-report.txt"
python3 - "$HOME" <<'PYEOF'
import os, sys
from PIL import Image, ImageDraw
home = sys.argv[1]
# Quadrant fixture 800x600 with a black frame: TL red,
# TR green, BL blue, BR yellow.
img = Image.new("RGB", (800, 600), (40, 40, 48))
d = ImageDraw.Draw(img)
d.rectangle([60, 60, 399, 299], fill=(200, 60, 60))
d.rectangle([400, 60, 739, 299], fill=(60, 180, 60))
d.rectangle([60, 300, 399, 539], fill=(60, 60, 200))
d.rectangle([400, 300, 739, 539], fill=(240, 200, 40))
img.save(os.path.join(home, "Pictures/a-photo.png"))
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

open_spotlight() {
    # Toggle until SPOTLIGHT_SHOWN lands (a just-killed app
    # can leave the first keystroke unfocused).
    _before=$(grep -c "SPOTLIGHT_SHOWN" "$SLOG" 2>/dev/null || true)
    _try=0
    while [ $_try -lt 3 ]; do
        xdotool key ctrl+space; sleep 1
        _now=$(grep -c "SPOTLIGHT_SHOWN" "$SLOG" 2>/dev/null || true)
        [ "$_now" -gt "$_before" ] && return 0
        xdotool key Escape; sleep 0.5
        # Fallback: the IPC toggle (a stale keyboard grab can
        # swallow the keybinding after an app is killed).
        markhorctl launcher spotlight >/dev/null 2>&1 || true
        sleep 1
        _now=$(grep -c "SPOTLIGHT_SHOWN" "$SLOG" 2>/dev/null || true)
        [ "$_now" -gt "$_before" ] && return 0
        _try=$((_try + 1))
    done
    tail -30 "$SLOG" || true
    fail "spotlight did not open"
}

Xvfb $DISP -screen 0 ${W}x${H}x24 >/dev/null 2>&1 &
_XV=$!
sleep 1
export DISPLAY=$DISP
markhor-session >"$SLOG" 2>&1 &
SESSION_PID=$!
i=0
while [ $i -lt 40 ]; do grep -q SESSION_STARTED "$SLOG" 2>/dev/null && break; sleep 0.5; i=$((i+1)); done
grep -q SESSION_STARTED "$SLOG" || { tail -20 "$SLOG"; fail "session did not start"; }
sleep 2

# --- Moonlight typing (screenshot; perf asserted above) ---
open_spotlight
xdotool type --delay 80 report; sleep 1
cap light-spotlight-type
xdotool key Escape; sleep 0.8
echo "SPOTLIGHT_SHOT_OK"

# --- Photos rotate/crop live preview ---
# Window 80,60 980x620; viewer disp root (140,147) 600x450
# with Edit open; panel buttons root: Rotate Right (989,189),
# 1:1 (1008,241), Apply (930,449), Done (1012,139).
MARKHOR_PHOTOS_GEOMETRY=80,60,980,620 markhor-photos >"$TMPDIR/photos.log" 2>&1 &
PHOTOS_PID=$!; APP_PIDS="$APP_PIDS $PHOTOS_PID"
sleep 2.5
HWID=$(xdotool search --name '^Photos$' | head -1)
[ -n "$HWID" ] || fail "photos window missing"
xdotool windowactivate "$HWID" 2>/dev/null || true; sleep 0.5
xdotool mousemove 386 186 click 1; sleep 1
xdotool mousemove 852 90 click 1; sleep 1
cap light-photos-before
# Rotate Right: preview must show the rotated image.
xdotool mousemove 989 189 click 1; sleep 1
wait_log "$TMPDIR/photos.log" "PHOTOS_PREVIEW .*rotate=90" "rotate preview rendered" 10
cap light-photos-rotate-preview
python3 - "$OUT/light-photos-before.png" "$OUT/light-photos-rotate-preview.png" <<'PYEOF' || fail "rotate preview pixels"
import sys
from PIL import Image
before = Image.open(sys.argv[1]).convert("RGB")
after = Image.open(sys.argv[2]).convert("RGB")
# Before: TL quadrant red at root (215,200).
tl = before.getpixel((215, 200))
# Rotated CW preview disp root (248,116) 384x512: TL is the
# old BL (blue) at (300,180), TR is old TL (red) at (580,180).
rtl = after.getpixel((300, 180))
rtr = after.getpixel((580, 180))
print("ROTATE_PIXELS before_tl=", tl, "preview_tl=", rtl, "preview_tr=", rtr)
assert tl[0] > 150 and tl[2] < 110, tl
assert rtl[2] > 150 and rtl[0] < 110, rtl
assert rtr[0] > 150 and rtr[2] < 110, rtr
PYEOF
cmp -s "$HOME/Pictures/a-photo.png" "$TMPDIR/photo-orig.png" \
    || fail "file on disk changed before Apply (rotate)"
echo "PHOTOS_ROTATE_PREVIEW_OK disk_unchanged=1"
# Done closes the panel without applying: display reverts.
xdotool mousemove 1012 139 click 1; sleep 1
cap light-photos-rotate-reverted
python3 - "$OUT/light-photos-rotate-reverted.png" <<'PYEOF' || fail "rotate revert pixels"
import sys
from PIL import Image
img = Image.open(sys.argv[1]).convert("RGB")
# Panel closed: disp root (229,116) 682x512; TL red again.
tl = img.getpixel((300, 180))
print("ROTATE_REVERT_PIXEL tl=", tl)
assert tl[0] > 150 and tl[2] < 110, tl
PYEOF
cmp -s "$HOME/Pictures/a-photo.png" "$TMPDIR/photo-orig.png" \
    || fail "closing panel changed the file (rotate)"
echo "PHOTOS_ROTATE_REVERT_OK"
# Reopen Edit, 1:1 crop: preview is the centre square.
xdotool mousemove 852 90 click 1; sleep 1
xdotool mousemove 1008 241 click 1; sleep 1
wait_log "$TMPDIR/photos.log" "PHOTOS_PREVIEW .*crop=1:1" "crop preview rendered" 10
cap light-photos-crop-preview
python3 - "$OUT/light-photos-crop-preview.png" <<'PYEOF' || fail "crop preview pixels"
import sys
from PIL import Image
img = Image.open(sys.argv[1]).convert("RGB")
# Preview disp root (184,116) 512x512 (centre 600x600 of
# 800x600): left edge is source x~100 (red, black frame
# cropped away) at (210,180); right side green at (660,180).
left = img.getpixel((210, 180))
right = img.getpixel((660, 180))
print("CROP_PIXELS left=", left, "right=", right)
assert left[0] > 150 and left[1] < 110, left
assert right[1] > 130 and right[0] < 110, right
PYEOF
cmp -s "$HOME/Pictures/a-photo.png" "$TMPDIR/photo-orig.png" \
    || fail "file on disk changed before Apply (crop)"
echo "PHOTOS_CROP_PREVIEW_OK disk_unchanged=1"
# Apply the crop: file becomes the previewed 600x600.
xdotool mousemove 930 449 click 1; sleep 1.5
wait_log "$TMPDIR/photos.log" "PHOTOS_EDIT_APPLIED .*crop=1:1" "apply crop" 10
python3 - "$HOME/Pictures/a-photo.png" <<'PYEOF' || fail "applied crop file"
import sys
from PIL import Image
img = Image.open(sys.argv[1]).convert("RGB")
print("CROP_APPLIED size=", img.size, "tl=", img.getpixel((50, 100)), "tr=", img.getpixel((550, 100)))
assert img.size == (600, 600), img.size
assert img.getpixel((50, 100))[0] > 150
assert img.getpixel((550, 100))[1] > 130
PYEOF
echo "PHOTOS_CROP_APPLY_OK"
# Rotate the cropped photo and Apply: file pixels rotate.
xdotool mousemove 989 189 click 1; sleep 1
wait_log "$TMPDIR/photos.log" "PHOTOS_PREVIEW .*rotate=90" "rotate preview after crop" 10
cap light-photos-rotate-after-crop
xdotool mousemove 930 449 click 1; sleep 1.5
wait_log "$TMPDIR/photos.log" "PHOTOS_EDIT_APPLIED .*rotate=90" "apply rotate" 10
python3 - "$HOME/Pictures/a-photo.png" <<'PYEOF' || fail "applied rotate file"
import sys
from PIL import Image
img = Image.open(sys.argv[1]).convert("RGB")
print("ROTATE_APPLIED size=", img.size, "tl=", img.getpixel((50, 100)))
assert img.size == (600, 600), img.size
# TL is now the old BL quadrant (blue).
assert img.getpixel((100, 100))[2] > 150, img.getpixel((100, 100))
PYEOF
echo "PHOTOS_ROTATE_APPLY_OK"
kill_pid "$PHOTOS_PID"; sleep 0.7

# --- Dark captures ---
printf 'mode = "dark"\n' > "$HOME/.config/markhor/theme.toml"
sleep 2
open_spotlight
xdotool type --delay 80 report; sleep 1
cap dark-spotlight-type
xdotool key Escape; sleep 0.8
MARKHOR_PHOTOS_GEOMETRY=80,60,980,620 markhor-photos >"$TMPDIR/photos-dark.log" 2>&1 &
PHOTOS_PID=$!; APP_PIDS="$APP_PIDS $PHOTOS_PID"
sleep 2.5
xdotool mousemove 386 186 click 1; sleep 1
xdotool mousemove 852 90 click 1; sleep 1
xdotool mousemove 989 189 click 1; sleep 1
wait_log "$TMPDIR/photos-dark.log" "PHOTOS_PREVIEW .*rotate=-90\|PHOTOS_PREVIEW .*rotate=90" "dark rotate preview" 10
cap dark-photos-rotate-preview
# 1:1 crop on top of the rotation (rotate-then-centre-crop).
xdotool mousemove 1008 241 click 1; sleep 1
cap dark-photos-crop-preview
kill_pid "$PHOTOS_PID"; sleep 0.7
printf 'mode = "light"\n' > "$HOME/.config/markhor/theme.toml"

python3 - <<'PYEOF'
import hashlib, os
OUT = "docs/screenshots/v0.0.30"
names = sorted(f for f in os.listdir(OUT) if f.endswith(".png"))
assert len(names) >= 8, names
hashes = {}
for n in names:
    h = hashlib.md5(open(os.path.join(OUT, n), "rb").read()).hexdigest()
    assert h not in hashes, f"byte-identical duplicates: {n} == {hashes[h]}"
    hashes[h] = n
print(f"SHOTS_OK count={len(names)} duplicates=0")
PYEOF
python3 scripts/audit-broken-spaces.py "$OUT" || fail "broken spaces audit failed"
echo "V030_PROOF_OK"
