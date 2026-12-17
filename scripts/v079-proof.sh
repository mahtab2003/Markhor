#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# v079-proof.sh — v0.0.79 proof: Store list scrollbar.
#
# Audit: the shared pixel scroll offset (Browse
# catalogue / Installed / Updates) was wheel-only —
# wheel anywhere in the window (toolbar, sidebar and
# detail page included), clamped only at the top in
# the handler (the offset accumulated past the end),
# no painted thumb, no thumb drag, no track click.
# Worse, the row painters used the ABSOLUTE row index
# for the row's y after enumerate().skip(scroll/52),
# so scrolling down pushed rows DOWN the window,
# leaving a growing blank gap at the list top.
# v0.0.79 paints the thumb (scrollbar_visibility
# token), shared appkit scrollbar math in pixel units,
# one list_scrollbar geometry helper for paint +
# hit-test, press-on-thumb drag (grab offset
# preserved, no jump), track click pages/jumps per
# scrollbar_click checked before row/button hits,
# wheel over the list only, clamped at both ends, row
# y from the viewport position. (Browse category
# sidebar still truncates at the fold — named.)
#
# Deterministic gate: GUI under Xvfb over the machine's
# REAL apt catalogue (STORE_READY packages=N; the
# assertions are relative to N, max=(N-7)*52).
# 980x620 window, Browse list_y=58, 7 whole rows,
# track x=966..972 y=58 h=364, thumb h=28 (floor at
# catalogue scale), page = 364 px. xdotool real
# press-move-release drags: drag thumb centre (y=72)
# to y=240 = half the offset, plain thumb click (no
# jump), motion after release (no scroll), track
# clicks page back and on by 364, drag to the end
# (offset = max exactly), wheel-on there stays at
# max, drag back to the top (0), wheel over the
# toolbar and the category sidebar scrolls nothing,
# wheel over the list scrolls 78/notch and clamps at
# the top. (Wheel direction: the scroll_direction
# token defaults to natural, so button 4 scrolls the
# list on and button 5 back — the same scroll_factor
# formula Files/Photos use.) Dark run repeats the half drag. Captures
# docs/screenshots/v0.0.79/ (light + dark).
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
OUT=docs/screenshots/v0.0.79
mkdir -p "$OUT"; rm -f "$OUT"/*.png "$OUT"/exclusions.json
. "$(dirname "$0")/proof-common.sh"
export HOME="$PWD/target/v079-home-$RUN_ID"
export TMPDIR="$PWD/target/v079-tmp-$RUN_ID"
rm -rf "$HOME" "$TMPDIR"
mkdir -p "$HOME/.config/markhor" "$HOME/Desktop" "$HOME/Documents" \
  "$HOME/Downloads" "$HOME/Pictures" "$HOME/Music" "$TMPDIR"
printf 'comp_mode = "on"\n' > "$HOME/.config/markhor/wm.toml"
export XDG_RUNTIME_DIR="$TMPDIR/run"; mkdir -p "$XDG_RUNTIME_DIR"; chmod 700 "$XDG_RUNTIME_DIR"
export SDL_AUDIODRIVER=dummy

fail() {
    echo "V079_FAIL: $1"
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
    if [ -z "${V079_KEEP:-}" ]; then
        rm -rf "$LOCKDIR" "$HOME" "$TMPDIR" 2>/dev/null || true
    else
        echo "V079_KEEP tmp=$TMPDIR home=$HOME"
        rm -rf "$LOCKDIR" 2>/dev/null || true
    fi
}
trap cleanup EXIT

Xvfb $DISP -screen 0 1280x800x24 >/dev/null 2>&1 &
_XV=$!; sleep 1; export DISPLAY=$DISP
eval "$(dbus-daemon --session --fork --print-address=1 --print-pid=1 | awk 'NR==1{print "DBUS_SESSION_BUS_ADDRESS="$1} NR==2{print "DBUS_PID="$1}')"
export DBUS_SESSION_BUS_ADDRESS

# Client coords (980x620): Browse scrollbar track
# x=966..972 (centre 969), track y=58 h=364, thumb
# h=28, centre y=72 at offset 0, y=240 at half,
# y=408 at max. Page = 364 px.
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
    PKGS=$(sed -n 's/.*STORE_READY packages=\([0-9]*\).*/\1/p' "$TMPDIR/store.log" | tail -1)
    [ -n "$PKGS" ] && [ "$PKGS" -gt 1000 ] \
      || fail "catalogue too small for the proof (packages=$PKGS)"
    MAX=$(( (PKGS - 7) * 52 ))
    SWID=$(xdotool search --class markhor-store | head -1)
    [ -n "$SWID" ] || SWID=$(xdotool search --name "Markhor Store" | head -1)
    [ -n "$SWID" ] || fail "store window not found"
    WX=$(xwininfo -id "$SWID" | awk '/Absolute upper-left X/ {print $4}')
    WY=$(xwininfo -id "$SWID" | awk '/Absolute upper-left Y/ {print $4}')
    echo "STORE_WINDOW x=$WX y=$WY packages=$PKGS max=$MAX thumb_h=28 centre=72 half_y=240 end_y=408"
    sleep 1
}
click_rel() { xdotool mousemove $(($WX + $1)) $(($WY + $2)) click 1; sleep "${3:-1}"; }
drag_y() {
    xdotool mousemove $(($WX + 969)) $(($WY + $1)) mousedown 1; sleep 0.5
    shift
    for _y in "$@"; do
        xdotool mousemove $(($WX + 969)) $(($WY + _y)); sleep 0.4
    done
}
release_y() { xdotool mousemove $(($WX + 969)) $(($WY + $1)) mouseup 1; sleep "${2:-1}"; }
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

    # --- Drag thumb to ~half. Rows must start at the
    # list top in the capture (the absolute-index bug
    # left a blank gap here). ---
    drag_y 72 128 184 240
    sleep 0.4
    grep -q "STORE_SB_DRAG_BEGIN offset=0 max=$MAX " "$TMPDIR/store.log" \
      || fail "drag begin at 0 (no jump on grab)"
    STEPS=$(grep -c "^STORE_SB_DRAG offset=" "$TMPDIR/store.log")
    [ "$STEPS" -ge 2 ] || fail "drag steps ($STEPS)"
    MID=$(last_offset "$TMPDIR/store.log" "^STORE_SB_DRAG offset=")
    [ "$MID" -ge $((HALF - 52)) ] && [ "$MID" -le $((HALF + 52)) ] \
      || fail "half offset ($MID of $MAX)"
    sh scripts/ov-capture.sh "$OUT/light-store-dragging.png" || fail "capture dragging"
    release_y 240 1
    grep -q "^STORE_SB_DRAG_END offset=$MID max=$MAX" "$TMPDIR/store.log" \
      || fail "drag end at $MID"
    echo "GUI_STORE_SB_DRAG_OK steps=$STEPS offset=$MID max=$MAX"

    # --- Plain click on the thumb: no jump. Motion after
    # release: no scroll (drag really ended). ---
    click_rel 969 240 1
    ENDS=$(grep -c "^STORE_SB_DRAG_END offset=$MID " "$TMPDIR/store.log")
    [ "$ENDS" -eq 2 ] || fail "plain click no jump (ends=$ENDS)"
    BEFORE=$(grep -c "^STORE_SB_DRAG offset=" "$TMPDIR/store.log")
    xdotool mousemove $(($WX + 969)) $(($WY + 120)); sleep 0.6
    xdotool mousemove $(($WX + 500)) $(($WY + 200)); sleep 0.6
    AFTER=$(grep -c "^STORE_SB_DRAG offset=" "$TMPDIR/store.log")
    [ "$BEFORE" = "$AFTER" ] || fail "scroll after release ($BEFORE -> $AFTER)"
    echo "GUI_STORE_SB_CLICK_OK no-jump release-ends-drag"

    # --- Track click above the thumb: page back one
    # viewport. Then below: page on again. ---
    click_rel 969 66 1
    TARGET=$(last_offset "$TMPDIR/store.log" "^STORE_SB_TRACK offset=")
    [ "$TARGET" = $((MID - 364)) ] || fail "track page back ($MID -> $TARGET)"
    sh scripts/ov-capture.sh "$OUT/light-store-paged-back.png" || fail "capture paged back"
    echo "GUI_STORE_SB_TRACK_OK page-back $MID->$TARGET"
    click_rel 969 410 1
    TARGET2=$(last_offset "$TMPDIR/store.log" "^STORE_SB_TRACK offset=")
    [ "$TARGET2" = $((TARGET + 364)) ] || fail "track page on ($TARGET -> $TARGET2)"
    echo "GUI_STORE_SB_TRACK_OK page-on $TARGET->$TARGET2"

    # --- Drag to the very end: offset = max exactly.
    # Wheel-on (button 4, natural) there stays at max. ---
    drag_y 240 324 408
    sleep 0.4
    ENDOFF=$(last_offset "$TMPDIR/store.log" "^STORE_SB_DRAG offset=")
    [ "$ENDOFF" = "$MAX" ] || fail "drag to end (offset=$ENDOFF max=$MAX)"
    release_y 408 1
    xdotool mousemove $(($WX + 500)) $(($WY + 200))
    xdotool click --repeat 3 --delay 60 4; sleep 0.5
    WEND=$(last_offset "$TMPDIR/store.log" "^STORE_SCROLL offset=")
    [ "$WEND" = "$MAX" ] || fail "wheel at end stays (offset=$WEND max=$MAX)"
    echo "GUI_STORE_SB_END_OK offset=$MAX wheel-clamped"

    # --- Drag back to the top: offset 0. ---
    drag_y 408 240 72
    sleep 0.4
    TOPOFF=$(last_offset "$TMPDIR/store.log" "^STORE_SB_DRAG offset=")
    [ "$TOPOFF" = "0" ] || fail "drag to top (offset=$TOPOFF)"
    release_y 72 1
    echo "GUI_STORE_SB_TOP_OK offset=0"

    # --- Wheel over the toolbar and over the category
    # sidebar scrolls nothing (was: anywhere). ---
    BEFORE=$(grep -c "^STORE_SCROLL " "$TMPDIR/store.log" || true)
    xdotool mousemove $(($WX + 500)) $(($WY + 30))
    xdotool click --repeat 5 --delay 60 5; sleep 0.5
    xdotool mousemove $(($WX + 100)) $(($WY + 300))
    xdotool click --repeat 5 --delay 60 5; sleep 0.5
    AFTER=$(grep -c "^STORE_SCROLL " "$TMPDIR/store.log" || true)
    [ "$BEFORE" = "$AFTER" ] || fail "wheel outside list scrolled ($BEFORE -> $AFTER)"
    echo "GUI_STORE_WHEEL_OUTSIDE_OK no-scroll"

    # --- Wheel over the list: 78 px/notch, clamps at
    # the top. ---
    xdotool mousemove $(($WX + 500)) $(($WY + 200))
    xdotool click --repeat 5 --delay 60 4; sleep 0.5
    WOFF=$(last_offset "$TMPDIR/store.log" "^STORE_SCROLL offset=")
    [ "$WOFF" = "390" ] || fail "wheel over list (offset=$WOFF want 390)"
    xdotool click --repeat 10 --delay 60 5; sleep 0.5
    WTOP=$(last_offset "$TMPDIR/store.log" "^STORE_SCROLL offset=")
    [ "$WTOP" = "0" ] || fail "wheel clamps at top (offset=$WTOP)"
    echo "GUI_STORE_SB_WHEEL_OK list-only end-clamp top=0"

    kill_pid "$ST_PID"; ST_PID=""; sleep 0.5
    stop_session
}
run_light

run_dark() {
    start_session dark
    HALF=$((MAX / 2))
    drag_y 72 156 240
    sleep 0.4
    grep -q "STORE_SB_DRAG_BEGIN offset=0 max=$MAX " "$TMPDIR/store.log" \
      || fail "drag begin (dark)"
    MID=$(last_offset "$TMPDIR/store.log" "^STORE_SB_DRAG offset=")
    [ "$MID" -ge $((HALF - 52)) ] && [ "$MID" -le $((HALF + 52)) ] \
      || fail "half offset dark ($MID of $MAX)"
    sh scripts/ov-capture.sh "$OUT/dark-store-dragging.png" || fail "capture dragging (dark)"
    release_y 240 1
    grep -q "^STORE_SB_DRAG_END offset=$MID max=$MAX" "$TMPDIR/store.log" \
      || fail "drag end (dark)"
    echo "GUI_STORE_SB_DRAG_OK dark offset=$MID max=$MAX"
    kill_pid "$ST_PID"; ST_PID=""; sleep 0.5
    stop_session
}
run_dark

python3 - <<'PYEOF' || fail "screenshots missing/identical"
import glob, hashlib
files = sorted(glob.glob("docs/screenshots/v0.0.79/*.png"))
assert len(files) == 3, files
hashes = {hashlib.md5(open(f, "rb").read()).hexdigest() for f in files}
assert len(hashes) == 3, "duplicate screenshots"
print("V079_SHOTS_OK", len(files))
PYEOF
python3 scripts/audit-broken-spaces.py "$OUT" || fail "broken spaces audit"
echo "V079_PROOF_OK"
