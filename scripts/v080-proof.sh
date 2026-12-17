#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# v080-proof.sh — v0.0.80 proof: Store Browse category
# sidebar scrollbar.
#
# Audit: the category list (~142 apt sections) was
# painted from y=144 at a 31 px pitch and truncated at
# the fold — 15 rows reachable in a 620 px window, the
# rest unreachable by any means (no offset, no wheel,
# no thumb). v0.0.80 scrolls it in row units: painted
# thumb (scrollbar_visibility token), shared appkit
# scrollbar math, one cat_scrollbar geometry helper
# for paint + hit-test, press-on-thumb drag (grab
# offset preserved, no jump), track click pages/jumps
# per scrollbar_click checked before category row
# hits, wheel over the sidebar only, clamped at both
# ends.
#
# Deterministic gate: GUI under Xvfb over the machine's
# REAL apt catalogue (STORE_READY categories=N; the
# assertions are relative to N, max=N-15). 980x620
# window, sidebar 200 wide, category track x=190..196
# y=144 h=460, 15 visible rows, page = 15 rows.
# xdotool real press-move-release drags: drag thumb
# centre to half travel, plain thumb click (no jump),
# motion after release (no scroll), track clicks page
# back and on by 15, drag to the end (offset = max
# exactly), click the last category (previously
# unreachable) and see it select with a real count,
# drag back to the top (0), wheel over the sidebar
# scrolls 3 rows/notch and clamps at the top, wheel
# over the tabs scrolls no categories. (Wheel
# direction: scroll_direction defaults to natural, so
# button 4 scrolls on and button 5 back — the same
# scroll_factor formula the list uses.) Dark run
# repeats the half drag. Captures
# docs/screenshots/v0.0.80/ (light + dark).
# PID-scoped cleanup.
set -e
cd "$(dirname "$0")/.."
export PATH="$HOME/.cargo/bin:$PWD/target/apt-tools/root/usr/bin:$PATH"
export LD_LIBRARY_PATH="$PWD/target/apt-tools/root/usr/lib/x86_64-linux-gnu${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}"
export CARGO_BUILD_JOBS=2 LIBRARY_PATH="$PWD/tools/lib"
export TMPDIR="$PWD/target/tmp-build"; mkdir -p "$TMPDIR"
cargo build 2>/dev/null
cargo build --examples 2>/dev/null
export PATH="$PWD/target/debug:$PATH"
OUT=docs/screenshots/v0.0.80
mkdir -p "$OUT"; rm -f "$OUT"/*.png "$OUT"/exclusions.json
. "$(dirname "$0")/proof-common.sh"
export HOME="$PWD/target/v080-home-$RUN_ID"
export TMPDIR="$PWD/target/v080-tmp-$RUN_ID"
rm -rf "$HOME" "$TMPDIR"
mkdir -p "$HOME/.config/markhor" "$HOME/Desktop" "$HOME/Documents" \
  "$HOME/Downloads" "$HOME/Pictures" "$HOME/Music" "$TMPDIR"
printf 'comp_mode = "on"\n' > "$HOME/.config/markhor/wm.toml"
export XDG_RUNTIME_DIR="$TMPDIR/run"; mkdir -p "$XDG_RUNTIME_DIR"; chmod 700 "$XDG_RUNTIME_DIR"
export SDL_AUDIODRIVER=dummy

fail() {
    echo "V080_FAIL: $1"
    tail -20 "$TMPDIR/session.log" 2>/dev/null || true
    tail -30 "$TMPDIR/store.log" 2>/dev/null || true
    exit 1
}
kill_pid() { [ -n "${1:-}" ] && kill "$1" 2>/dev/null || true; }
stop_session() {
    if [ -n "${SES_PID:-}" ]; then
        for c in $(pgrep -P "$SES_PID" 2>/dev/null || true); do kill_pid "$c"; done
        kill_pid "$SES_PID"; SES_PID=""
    fi
    kill_pid "${ST_PID:-}"; ST_PID=""
    sleep 1
}
cleanup() {
    stop_session
    kill_pid "${_XV:-}"; kill_pid "${DBUS_PID:-}"
    if [ -z "${V080_KEEP:-}" ]; then
        rm -rf "$LOCKDIR" "$HOME" "$TMPDIR" 2>/dev/null || true
    else
        echo "V080_KEEP tmp=$TMPDIR home=$HOME"
        rm -rf "$LOCKDIR" 2>/dev/null || true
    fi
}
trap cleanup EXIT

Xvfb $DISP -screen 0 1280x800x24 >/dev/null 2>&1 &
_XV=$!; sleep 1; export DISPLAY=$DISP
eval "$(dbus-daemon --session --fork --print-address=1 --print-pid=1 | awk 'NR==1{print "DBUS_SESSION_BUS_ADDRESS="$1} NR==2{print "DBUS_PID="$1}')"
export DBUS_SESSION_BUS_ADDRESS

# Client coords (980x620): category track x=190..196
# (centre 193), track y=144 h=460, 15 visible rows.
# Thumb height/travel derive from the real category
# count N: thumb_h = clamp(460*15/N, 28, 460).
start_store() {
    : > "$TMPDIR/store.log"
    MARKHOR_STORE_GEOMETRY=110,70,980,620 markhor-store >"$TMPDIR/store.log" 2>&1 &
    ST_PID=$!
    i=0
    while [ $i -lt 60 ]; do
        grep -q "STORE_READY" "$TMPDIR/store.log" && break
        sleep 1; i=$((i + 1))
    done
    grep -q "STORE_READY" "$TMPDIR/store.log" \
      || fail "store catalogue did not load"
    CATS=$(sed -n 's/.*STORE_READY packages=[0-9]* categories=\([0-9]*\).*/\1/p' "$TMPDIR/store.log" | tail -1)
    [ -n "$CATS" ] && [ "$CATS" -gt 30 ] \
      || fail "too few categories for the proof (categories=$CATS)"
    MAX=$((CATS - 15))
    THUMB_H=$((460 * 15 / CATS))
    [ "$THUMB_H" -lt 28 ] && THUMB_H=28
    TRAVEL=$((460 - THUMB_H))
    CENTRE0=$((144 + THUMB_H / 2))
    HALF_Y=$((CENTRE0 + TRAVEL / 2))
    END_Y=$((CENTRE0 + TRAVEL))
    SWID=$(xdotool search --class markhor-store | head -1)
    [ -n "$SWID" ] || SWID=$(xdotool search --name "Markhor Store" | head -1)
    [ -n "$SWID" ] || fail "store window not found"
    WX=$(xwininfo -id "$SWID" | awk '/Absolute upper-left X/ {print $4}')
    WY=$(xwininfo -id "$SWID" | awk '/Absolute upper-left Y/ {print $4}')
    echo "STORE_WINDOW x=$WX y=$WY categories=$CATS max=$MAX thumb_h=$THUMB_H centre=$CENTRE0 half_y=$HALF_Y end_y=$END_Y"
    sleep 1
}
click_rel() { xdotool mousemove $(($WX + $1)) $(($WY + $2)) click 1; sleep "${3:-1}"; }
drag_y() {
    xdotool mousemove $(($WX + 193)) $(($WY + $1)) mousedown 1; sleep 0.5
    shift
    for _y in "$@"; do
        xdotool mousemove $(($WX + 193)) $(($WY + _y)); sleep 0.4
    done
}
release_y() { xdotool mousemove $(($WX + 193)) $(($WY + $1)) mouseup 1; sleep "${2:-1}"; }
last_offset() {
    grep "$2" "$1" | tail -1 | sed -n 's/.*offset=\([0-9]*\).*/\1/p'
}

start_session() { # $1 mode
    printf 'mode = "%s"\n' "$1" > "$HOME/.config/markhor/theme.toml"
    : > "$TMPDIR/session.log"
    markhor-session >"$TMPDIR/session.log" 2>&1 &
    SES_PID=$!
    sleep 5
    grep -q "SESSION_STARTED" "$TMPDIR/session.log" || fail "session did not start ($1)"
    start_store
}

run_light() {
    start_session light
    HALF=$((MAX / 2))

    # --- Drag thumb to ~half travel. ---
    drag_y "$CENTRE0" $((CENTRE0 + TRAVEL / 4)) "$HALF_Y"
    sleep 0.4
    grep -q "STORE_CAT_SB_DRAG_BEGIN offset=0 max=$MAX " "$TMPDIR/store.log" \
      || fail "drag begin at 0 (no jump on grab)"
    STEPS=$(grep -c "^STORE_CAT_SB_DRAG offset=" "$TMPDIR/store.log")
    [ "$STEPS" -ge 2 ] || fail "drag steps ($STEPS)"
    MID=$(last_offset "$TMPDIR/store.log" "^STORE_CAT_SB_DRAG offset=")
    [ "$MID" -ge $((HALF - 2)) ] && [ "$MID" -le $((HALF + 2)) ] \
      || fail "half offset ($MID of $MAX)"
    sh scripts/ov-capture.sh "$OUT/light-store-cat-dragging.png" || fail "capture dragging"
    release_y "$HALF_Y" 1
    grep -q "^STORE_CAT_SB_DRAG_END offset=$MID max=$MAX" "$TMPDIR/store.log" \
      || fail "drag end at $MID"
    echo "GUI_STORE_CAT_SB_DRAG_OK steps=$STEPS offset=$MID max=$MAX"

    # --- Plain click on the thumb: no jump. Motion after
    # release: no scroll (drag really ended). ---
    click_rel 193 "$HALF_Y" 1
    ENDS=$(grep -c "^STORE_CAT_SB_DRAG_END offset=$MID " "$TMPDIR/store.log")
    [ "$ENDS" -eq 2 ] || fail "plain click no jump (ends=$ENDS)"
    BEFORE=$(grep -c "^STORE_CAT_SB_DRAG offset=" "$TMPDIR/store.log")
    xdotool mousemove $(($WX + 193)) $(($WY + 200)); sleep 0.6
    xdotool mousemove $(($WX + 100)) $(($WY + 300)); sleep 0.6
    AFTER=$(grep -c "^STORE_CAT_SB_DRAG offset=" "$TMPDIR/store.log")
    [ "$BEFORE" = "$AFTER" ] || fail "scroll after release ($BEFORE -> $AFTER)"
    echo "GUI_STORE_CAT_SB_CLICK_OK no-jump release-ends-drag"

    # --- Track click above the thumb: page back one
    # screen (15 rows). Then below: page on again. ---
    click_rel 193 150 1
    TARGET=$(last_offset "$TMPDIR/store.log" "^STORE_CAT_SB_TRACK offset=")
    [ "$TARGET" = $((MID - 15)) ] || fail "track page back ($MID -> $TARGET)"
    sh scripts/ov-capture.sh "$OUT/light-store-cat-paged-back.png" || fail "capture paged back"
    echo "GUI_STORE_CAT_SB_TRACK_OK page-back $MID->$TARGET"
    click_rel 193 600 1
    TARGET2=$(last_offset "$TMPDIR/store.log" "^STORE_CAT_SB_TRACK offset=")
    [ "$TARGET2" = $((TARGET + 15)) ] || fail "track page on ($TARGET -> $TARGET2)"
    echo "GUI_STORE_CAT_SB_TRACK_OK page-on $TARGET->$TARGET2"

    # --- Drag to the very end: offset = max exactly, and
    # the last category (previously unreachable) is
    # clickable and selects with a real package count. ---
    drag_y "$HALF_Y" $((HALF_Y + TRAVEL / 4)) "$END_Y"
    sleep 0.4
    ENDOFF=$(last_offset "$TMPDIR/store.log" "^STORE_CAT_SB_DRAG offset=")
    [ "$ENDOFF" = "$MAX" ] || fail "drag to end (offset=$ENDOFF max=$MAX)"
    release_y "$END_Y" 1
    click_rel 100 591 1
    grep -q "^STORE_CATEGORY cat=.* count=[1-9]" "$TMPDIR/store.log" \
      || fail "last category did not select"
    LASTCAT=$(grep "^STORE_CATEGORY " "$TMPDIR/store.log" | tail -1)
    sh scripts/ov-capture.sh "$OUT/light-store-cat-end.png" || fail "capture end"
    echo "GUI_STORE_CAT_SB_END_OK offset=$MAX $LASTCAT"

    # --- Drag back to the top: offset 0. ---
    drag_y "$END_Y" "$HALF_Y" "$CENTRE0"
    sleep 0.4
    TOPOFF=$(last_offset "$TMPDIR/store.log" "^STORE_CAT_SB_DRAG offset=")
    [ "$TOPOFF" = "0" ] || fail "drag to top (offset=$TOPOFF)"
    release_y "$CENTRE0" 1
    echo "GUI_STORE_CAT_SB_TOP_OK offset=0"

    # --- Wheel over the tabs scrolls no categories;
    # wheel over the category list scrolls 3 rows/notch
    # and clamps at the top. ---
    BEFORE=$(grep -c "^STORE_CAT_SCROLL " "$TMPDIR/store.log" || true)
    xdotool mousemove $(($WX + 100)) $(($WY + 60))
    xdotool click --repeat 5 --delay 60 4; sleep 0.5
    AFTER=$(grep -c "^STORE_CAT_SCROLL " "$TMPDIR/store.log" || true)
    [ "$BEFORE" = "$AFTER" ] || fail "wheel over tabs scrolled categories ($BEFORE -> $AFTER)"
    xdotool mousemove $(($WX + 100)) $(($WY + 300))
    xdotool click --repeat 5 --delay 60 4; sleep 0.5
    WOFF=$(last_offset "$TMPDIR/store.log" "^STORE_CAT_SCROLL offset=")
    [ "$WOFF" = "15" ] || fail "wheel over categories (offset=$WOFF want 15)"
    xdotool click --repeat 10 --delay 60 5; sleep 0.5
    WTOP=$(last_offset "$TMPDIR/store.log" "^STORE_CAT_SCROLL offset=")
    [ "$WTOP" = "0" ] || fail "wheel clamps at top (offset=$WTOP)"
    echo "GUI_STORE_CAT_SB_WHEEL_OK sidebar-only top=0"

    kill_pid "$ST_PID"; ST_PID=""; sleep 0.5
    stop_session
}
run_light

run_dark() {
    start_session dark
    HALF=$((MAX / 2))
    drag_y "$CENTRE0" $((CENTRE0 + TRAVEL / 4)) "$HALF_Y"
    sleep 0.4
    grep -q "STORE_CAT_SB_DRAG_BEGIN offset=0 max=$MAX " "$TMPDIR/store.log" \
      || fail "drag begin (dark)"
    MID=$(last_offset "$TMPDIR/store.log" "^STORE_CAT_SB_DRAG offset=")
    [ "$MID" -ge $((HALF - 2)) ] && [ "$MID" -le $((HALF + 2)) ] \
      || fail "half offset dark ($MID of $MAX)"
    sh scripts/ov-capture.sh "$OUT/dark-store-cat-dragging.png" || fail "capture dragging (dark)"
    release_y "$HALF_Y" 1
    grep -q "^STORE_CAT_SB_DRAG_END offset=$MID max=$MAX" "$TMPDIR/store.log" \
      || fail "drag end (dark)"
    echo "GUI_STORE_CAT_SB_DRAG_OK dark offset=$MID max=$MAX"
    kill_pid "$ST_PID"; ST_PID=""; sleep 0.5
    stop_session
}
run_dark

python3 - <<'PYEOF' || fail "screenshots missing/identical"
import glob, hashlib
files = sorted(glob.glob("docs/screenshots/v0.0.80/*.png"))
assert len(files) == 4, files
hashes = {hashlib.md5(open(f, "rb").read()).hexdigest() for f in files}
assert len(hashes) == 4, "duplicate screenshots"
print("V080_SHOTS_OK", len(files))
PYEOF
python3 scripts/audit-broken-spaces.py "$OUT" || fail "broken spaces audit"
echo "V080_PROOF_OK"
