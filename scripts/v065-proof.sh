#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# v065-proof.sh — v0.0.65 proof: scrollbar thumb drag in
# Files (icon + list) and Photos.
#
# Audit: Files icon view had a scrollbar track click
# (scrollbar_click page/position) but the thumb itself could
# not be grabbed; list view computed sb_max but drew no
# scrollbar at all; Photos drew a thumb with neither track
# click nor drag. Notice Center keeps its row-unit
# wheel scroll (popup grab, no pixel offset) — out of scope.
# v0.0.65: shared appkit scrollbar math; press on the thumb
# starts a drag (grab offset preserved, no jump, plain click
# changes nothing), motion scrolls live 1:1 (scroll + target
# together), release ends it; track click unchanged.
#
# Deterministic gate: GUI under Xvfb, xdotool real
# press-move-release drags on fixtures (60 files, 48 photos):
# Files icon drag to ~half, plain thumb click (no jump),
# motion after release (no scroll), track click pages back;
# Files list drag to ~half; Photos drag to ~half, plain
# click, track click pages on. Dark run repeats the Files
# icon + Photos drags. Captures docs/screenshots/v0.0.65/
# (light + dark). Cleanup is PID-scoped only.
set -e
cd "$(dirname "$0")/.."
export PATH="$HOME/.cargo/bin:$PATH"
export CARGO_BUILD_JOBS=2 LIBRARY_PATH="$PWD/tools/lib"
export TMPDIR="$PWD/target/tmp-build"; mkdir -p "$TMPDIR"
cargo build 2>/dev/null
cargo build --examples 2>/dev/null
export PATH="$PWD/target/debug:$PATH"
OUT=docs/screenshots/v0.0.65
mkdir -p "$OUT"; rm -f "$OUT"/*.png "$OUT"/exclusions.json
. "$(dirname "$0")/proof-common.sh"
export HOME="$PWD/target/v065-home-$RUN_ID"
export TMPDIR="$PWD/target/v065-tmp-$RUN_ID"
rm -rf "$HOME" "$TMPDIR"
mkdir -p "$HOME/.config/markhor" "$HOME/Desktop" "$HOME/Documents/scroll-fixture" \
  "$HOME/Downloads" "$HOME/Pictures" "$HOME/Music" \
  "$HOME/.local/share/markhor" "$TMPDIR"
printf 'comp_mode = "on"\n' > "$HOME/.config/markhor/wm.toml"
export XDG_RUNTIME_DIR="$TMPDIR/run"; mkdir -p "$XDG_RUNTIME_DIR"; chmod 700 "$XDG_RUNTIME_DIR"
fail() {
    echo "V065_FAIL: $1"
    tail -20 "$TMPDIR/session.log" 2>/dev/null || true
    tail -30 "$TMPDIR/files.log" 2>/dev/null || true
    tail -30 "$TMPDIR/photos.log" 2>/dev/null || true
    exit 1
}
kill_pid() { [ -n "${1:-}" ] && kill "$1" 2>/dev/null || true; }
kill_tree() {
    if [ -n "${1:-}" ]; then
        for c in $(pgrep -P "$1" 2>/dev/null || true); do kill_pid "$c"; done
        kill_pid "$1"
    fi
}
stop_session() {
    kill_tree "${FILES_PID:-}"; FILES_PID=""
    kill_tree "${PHOTOS_PID:-}"; PHOTOS_PID=""
    if [ -n "${SES_PID:-}" ]; then
        for c in $(pgrep -P "$SES_PID" 2>/dev/null || true); do kill_pid "$c"; done
        kill_pid "$SES_PID"; SES_PID=""
    fi
    sleep 1
}
cleanup() {
    stop_session
    kill_pid "${_XV:-}"; kill_pid "${DBUS_PID:-}"
    if [ -z "${V065_KEEP:-}" ]; then
        rm -rf "$LOCKDIR" "$HOME" "$TMPDIR" 2>/dev/null || true
    else
        echo "V065_KEEP tmp=$TMPDIR home=$HOME"
        rm -rf "$LOCKDIR" 2>/dev/null || true
    fi
}
trap cleanup EXIT

# --- Fixtures: 60 files (icon+list overflow), 48 photos. ---
python3 - "$HOME" <<'PYEOF' || fail "fixtures"
import os, sys
from PIL import Image
home = sys.argv[1]
for i in range(1, 61):
    with open(f"{home}/Documents/scroll-fixture/file-{i:02d}.txt", "w") as f:
        f.write(f"scroll fixture {i}\n")
for i in range(1, 49):
    img = Image.new("RGB", (320, 240), ((i * 37) % 256, (i * 91) % 256, (i * 53) % 256))
    img.save(f"{home}/Pictures/photo-{i:02d}.png")
print("FIXTURE_SCROLL_OK files=60 photos=48")
PYEOF

Xvfb $DISP -screen 0 1280x800x24 >/dev/null 2>&1 &
_XV=$!; sleep 1; export DISPLAY=$DISP
eval "$(dbus-daemon --session --fork --print-address=1 --print-pid=1 | awk 'NR==1{print "DBUS_SESSION_BUS_ADDRESS="$1} NR==2{print "DBUS_PID="$1}')"
export DBUS_SESSION_BUS_ADDRESS

click_rel() { xdotool mousemove $(($WX + $1)) $(($WY + $2)) click 1; sleep "${3:-1}"; }
# Real vertical drag: $1 rel x, $2.. rel y steps; ends held.
drag_y() {
    _x=$1; shift
    xdotool mousemove $(($WX + _x)) $(($WY + $1)) mousedown 1; sleep 0.5
    shift
    for _y in "$@"; do
        xdotool mousemove $(($WX + _x)) $(($WY + _y)); sleep 0.4
    done
}
release_y() { xdotool mousemove $(($WX + $1)) $(($WY + $2)) mouseup 1; sleep "${3:-1}"; }
# Last "scroll=N" of lines matching $2 in log $1.
last_scroll() {
    grep "$2" "$1" | tail -1 | sed -n 's/.*scroll=\([0-9]*\).*/\1/p'
}
# Assert $3 (scroll) is 45-55% of $2 (max): half-travel drag.
assert_half() {
    python3 -c "
import sys
scroll, mx = int(sys.argv[1]), int(sys.argv[2])
assert mx > 0 and 0.45 * mx <= scroll <= 0.55 * mx, (scroll, mx)
print(f'HALF_OK scroll={scroll} max={mx}')
" "$1" "$2" || fail "half-travel scroll ($1 of $2)"
}

start_session() { # $1 mode
    printf 'mode = "%s"\n' "$1" > "$HOME/.config/markhor/theme.toml"
    : > "$TMPDIR/session.log"
    markhor-session >"$TMPDIR/session.log" 2>&1 &
    SES_PID=$!
    sleep 5
    grep -q "SESSION_STARTED" "$TMPDIR/session.log" || fail "session did not start ($1)"
}
start_files() { # $1 view
    printf 'sidebar_width = 190\nview = "%s"\n' "$1" > "$HOME/.config/markhor/files-ui.toml"
    : > "$TMPDIR/files.log"
    MARKHOR_FILES_GEOMETRY=110,60,900,560 markhor-files "$HOME/Documents/scroll-fixture" \
      >"$TMPDIR/files.log" 2>&1 &
    FILES_PID=$!
    sleep 3
    grep -q "FILES_READY .* items=60" "$TMPDIR/files.log" || fail "files did not start ($1)"
    PWID=$(xdotool search --class Markhor-files | head -1)
    [ -n "$PWID" ] || fail "files window not found"
    WX=$(xwininfo -id "$PWID" | awk '/Absolute upper-left X/ {print $4}')
    WY=$(xwininfo -id "$PWID" | awk '/Absolute upper-left Y/ {print $4}')
    echo "FILES_WINDOW view=$1 x=$WX y=$WY"
}
# Files client coords (900x560): scrollbar x=888..896 (centre
# 892). Icon: track y=112 h=440, thumb h=126 centre y=175 at
# scroll 0; half travel (+157) ends y=332. List: track y=137
# h=387, thumb h=73 centre y=173; half travel ends y=330.
start_photos() {
    : > "$TMPDIR/photos.log"
    MARKHOR_PHOTOS_GEOMETRY=110,50,980,620 markhor-photos >"$TMPDIR/photos.log" 2>&1 &
    PHOTOS_PID=$!
    sleep 3
    grep -q "PHOTOS_READY photos=48" "$TMPDIR/photos.log" || fail "photos did not start"
    PWID=$(xdotool search --class Markhor-photos | head -1)
    [ -n "$PWID" ] || fail "photos window not found"
    WX=$(xwininfo -id "$PWID" | awk '/Absolute upper-left X/ {print $4}')
    WY=$(xwininfo -id "$PWID" | awk '/Absolute upper-left Y/ {print $4}')
    echo "PHOTOS_WINDOW x=$WX y=$WY"
}
# Photos client coords (980x620): scrollbar x=968..976
# (centre 972), track y=52 h=560, thumb h=176 centre y=140
# at scroll 0; half travel (+192) ends y=332.

run_light() {
    start_session light

    # --- Files icon: drag thumb to ~half. ---
    start_files icon
    drag_y 892 175 230 280 332
    sleep 0.4
    grep -q "FILES_SB_DRAG_BEGIN scroll=0 " "$TMPDIR/files.log" \
      || fail "files icon drag begin at 0 (no jump on grab)"
    STEPS=$(grep -c "^FILES_SB_DRAG scroll=" "$TMPDIR/files.log")
    [ "$STEPS" -ge 2 ] || fail "files icon drag steps ($STEPS)"
    MAX=$(grep "FILES_SB_DRAG_BEGIN" "$TMPDIR/files.log" | tail -1 | sed -n 's/.*max=\([0-9]*\).*/\1/p')
    MID=$(last_scroll "$TMPDIR/files.log" "^FILES_SB_DRAG scroll=")
    assert_half "$MID" "$MAX"
    sh scripts/ov-capture.sh "$OUT/light-files-dragging.png" || fail "capture files dragging"
    release_y 892 332 1
    grep -q "^FILES_SB_DRAG_END scroll=$MID " "$TMPDIR/files.log" \
      || fail "files icon drag end at $MID"
    echo "GUI_FILES_SB_DRAG_OK icon steps=$STEPS scroll=$MID max=$MAX"

    # --- Plain click on the thumb: no jump. Motion after
    # release: no scroll (drag really ended). ---
    click_rel 892 332 1
    grep -q "FILES_SB_DRAG_BEGIN scroll=$MID " "$TMPDIR/files.log" \
      || fail "files plain click begin at $MID"
    ENDS=$(grep -c "^FILES_SB_DRAG_END scroll=$MID " "$TMPDIR/files.log")
    [ "$ENDS" -eq 2 ] || fail "files plain click end at $MID (ends=$ENDS)"
    BEFORE=$(grep -c "^FILES_SB_DRAG scroll=" "$TMPDIR/files.log")
    xdotool mousemove $(($WX + 892)) $(($WY + 200)); sleep 0.6
    xdotool mousemove $(($WX + 500)) $(($WY + 300)); sleep 0.6
    AFTER=$(grep -c "^FILES_SB_DRAG scroll=" "$TMPDIR/files.log")
    [ "$BEFORE" = "$AFTER" ] || fail "scroll after release ($BEFORE -> $AFTER)"
    echo "GUI_FILES_SB_CLICK_OK no-jump release-ends-drag"

    # --- Track click above the thumb: page back (unchanged
    # scrollbar_click behaviour). ---
    click_rel 892 150 1
    TARGET=$(grep "^FILES_SB_TRACK" "$TMPDIR/files.log" | tail -1 | sed -n 's/.*scroll_target=\([0-9]*\).*/\1/p')
    [ -n "$TARGET" ] && [ "$TARGET" -lt "$MID" ] || fail "files track page back ($MID -> $TARGET)"
    echo "GUI_FILES_SB_TRACK_OK page-back $MID->$TARGET"
    kill_tree "$FILES_PID"; FILES_PID=""; sleep 0.5

    # --- Files list: scrollbar exists now; drag to ~half. ---
    start_files list
    drag_y 892 173 230 280 330
    sleep 0.4
    grep -q "FILES_SB_DRAG_BEGIN scroll=0 " "$TMPDIR/files.log" \
      || fail "files list drag begin at 0"
    MAX=$(grep "FILES_SB_DRAG_BEGIN" "$TMPDIR/files.log" | tail -1 | sed -n 's/.*max=\([0-9]*\).*/\1/p')
    MID=$(last_scroll "$TMPDIR/files.log" "^FILES_SB_DRAG scroll=")
    assert_half "$MID" "$MAX"
    sh scripts/ov-capture.sh "$OUT/light-files-list-dragging.png" || fail "capture files list dragging"
    release_y 892 330 1
    grep -q "^FILES_SB_DRAG_END scroll=$MID " "$TMPDIR/files.log" \
      || fail "files list drag end at $MID"
    echo "GUI_FILES_SB_DRAG_OK list scroll=$MID max=$MAX"
    kill_tree "$FILES_PID"; FILES_PID=""; sleep 0.5

    # --- Photos: drag thumb to ~half, plain click, track. ---
    start_photos
    drag_y 972 140 210 280 332
    sleep 0.4
    grep -q "PHOTOS_SB_DRAG_BEGIN scroll=0 " "$TMPDIR/photos.log" \
      || fail "photos drag begin at 0 (no jump on grab)"
    STEPS=$(grep -c "^PHOTOS_SB_DRAG scroll=" "$TMPDIR/photos.log")
    [ "$STEPS" -ge 2 ] || fail "photos drag steps ($STEPS)"
    MAX=$(grep "PHOTOS_SB_DRAG_BEGIN" "$TMPDIR/photos.log" | tail -1 | sed -n 's/.*max=\([0-9]*\).*/\1/p')
    MID=$(last_scroll "$TMPDIR/photos.log" "^PHOTOS_SB_DRAG scroll=")
    assert_half "$MID" "$MAX"
    sh scripts/ov-capture.sh "$OUT/light-photos-dragging.png" || fail "capture photos dragging"
    release_y 972 332 1
    grep -q "^PHOTOS_SB_DRAG_END scroll=$MID " "$TMPDIR/photos.log" \
      || fail "photos drag end at $MID"
    click_rel 972 332 1
    ENDS=$(grep -c "^PHOTOS_SB_DRAG_END scroll=$MID " "$TMPDIR/photos.log")
    [ "$ENDS" -eq 2 ] || fail "photos plain click no jump (ends=$ENDS)"
    click_rel 972 560 1
    TARGET=$(grep "^PHOTOS_SB_TRACK" "$TMPDIR/photos.log" | tail -1 | sed -n 's/.*scroll_target=\([0-9]*\).*/\1/p')
    [ -n "$TARGET" ] && [ "$TARGET" -gt "$MID" ] || fail "photos track page on ($MID -> $TARGET)"
    echo "GUI_PHOTOS_SB_DRAG_OK steps=$STEPS scroll=$MID max=$MAX track->$TARGET"
    kill_tree "$PHOTOS_PID"; PHOTOS_PID=""; sleep 0.5
    stop_session
}
run_light

run_dark() {
    start_session dark
    start_files icon
    drag_y 892 175 280 332
    sleep 0.4
    grep -q "FILES_SB_DRAG_BEGIN scroll=0 " "$TMPDIR/files.log" \
      || fail "files drag begin (dark)"
    sh scripts/ov-capture.sh "$OUT/dark-files-dragging.png" || fail "capture files dragging (dark)"
    release_y 892 332 1
    grep -q "^FILES_SB_DRAG_END scroll=" "$TMPDIR/files.log" \
      || fail "files drag end (dark)"
    echo "GUI_FILES_SB_DRAG_OK dark"
    kill_tree "$FILES_PID"; FILES_PID=""; sleep 0.5

    start_photos
    drag_y 972 140 280 332
    sleep 0.4
    grep -q "PHOTOS_SB_DRAG_BEGIN scroll=0 " "$TMPDIR/photos.log" \
      || fail "photos drag begin (dark)"
    sh scripts/ov-capture.sh "$OUT/dark-photos-dragging.png" || fail "capture photos dragging (dark)"
    release_y 972 332 1
    grep -q "^PHOTOS_SB_DRAG_END scroll=" "$TMPDIR/photos.log" \
      || fail "photos drag end (dark)"
    echo "GUI_PHOTOS_SB_DRAG_OK dark"
    kill_tree "$PHOTOS_PID"; PHOTOS_PID=""; sleep 0.5
    stop_session
}
run_dark

python3 - <<'PYEOF' || fail "screenshots missing/identical"
import glob, hashlib
files = sorted(glob.glob("docs/screenshots/v0.0.65/*.png"))
assert len(files) == 5, files
hashes = {hashlib.md5(open(f, "rb").read()).hexdigest() for f in files}
assert len(hashes) == 5, "duplicate screenshots"
print("V065_SHOTS_OK", len(files))
PYEOF
python3 scripts/audit-broken-spaces.py "$OUT" || fail "broken spaces audit"
echo "V065_PROOF_OK"
