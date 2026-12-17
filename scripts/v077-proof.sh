#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# v077-proof.sh — v0.0.77 proof: Fonts family-list
# scrollbar.
#
# Audit: the family list offset (scroll) was wheel-only
# (ButtonPress detail 4/5, +-3 rows, clamped only at
# the top — wheeling down ran past the end, draw()
# clamped the painted start but the offset itself kept
# growing) with no painted thumb, no thumb drag and
# no track click, and the wheel scrolled the list
# from anywhere in the window, preview pane included.
# v0.0.77 paints the thumb (scrollbar_visibility
# token), shared appkit scrollbar math in row units,
# one list_scrollbar geometry helper for paint +
# hit-test, press-on-thumb drag (grab offset
# preserved, no jump), track click pages/jumps per
# scrollbar_click checked before family row hits,
# wheel over the sidebar only, clamped at both ends.
# (Voice Notes and Store remain wheel-only.)
#
# Deterministic gate: GUI under Xvfb over the machine's
# real fontconfig families (count read from the
# FONTS_READY log line; the geometry below is derived
# from it, not assumed), 940x600 window, sidebar 250
# (token), rows from y=178 at 30 px pitch, 13 visible,
# max offset = families - 13, track x=240..246
# y=174 h=410, xdotool real press-move-release drags:
# drag to half, plain thumb click (no jump), motion
# after release (no scroll), track clicks page back
# and on, wheel clamps at both ends, wheel over the
# preview pane scrolls nothing. Dark run repeats the
# drag. Captures docs/screenshots/v0.0.77/ (light +
# dark). PID-scoped cleanup.
set -e
cd "$(dirname "$0")/.."
export PATH="$HOME/.cargo/bin:$PWD/target/apt-tools/root/usr/bin:$PATH"
export CARGO_BUILD_JOBS=2 LIBRARY_PATH="$PWD/tools/lib"
export TMPDIR="$PWD/target/tmp-build"; mkdir -p "$TMPDIR"
cargo build 2>/dev/null
cargo build --examples 2>/dev/null
export PATH="$PWD/target/debug:$PATH"
OUT=docs/screenshots/v0.0.77
mkdir -p "$OUT"; rm -f "$OUT"/*.png "$OUT"/exclusions.json
. "$(dirname "$0")/proof-common.sh"
export HOME="$PWD/target/v077-home-$RUN_ID"
export TMPDIR="$PWD/target/v077-tmp-$RUN_ID"
rm -rf "$HOME" "$TMPDIR"
mkdir -p "$HOME/.config/markhor" "$HOME/Desktop" "$HOME/Documents" \
  "$HOME/Downloads" "$HOME/Pictures" "$HOME/Music" \
  "$HOME/.local/share/markhor" "$TMPDIR"
printf 'comp_mode = "on"\n' > "$HOME/.config/markhor/wm.toml"
export XDG_RUNTIME_DIR="$TMPDIR/run"; mkdir -p "$XDG_RUNTIME_DIR"; chmod 700 "$XDG_RUNTIME_DIR"
export SDL_AUDIODRIVER=dummy
fail() {
    echo "V077_FAIL: $1"
    tail -20 "$TMPDIR/session.log" 2>/dev/null || true
    tail -30 "$TMPDIR/fonts.log" 2>/dev/null || true
    exit 1
}
kill_pid() { [ -n "${1:-}" ] && kill "$1" 2>/dev/null || true; }
stop_session() {
    if [ -n "${SES_PID:-}" ]; then
        for c in $(pgrep -P "$SES_PID" 2>/dev/null || true); do kill_pid "$c"; done
        kill_pid "$SES_PID"; SES_PID=""
    fi
    kill_pid "${FONTS_PID:-}"; FONTS_PID=""
    sleep 1
}
cleanup() {
    stop_session
    kill_pid "${_XV:-}"; kill_pid "${DBUS_PID:-}"
    if [ -z "${V077_KEEP:-}" ]; then
        rm -rf "$LOCKDIR" "$HOME" "$TMPDIR" 2>/dev/null || true
    else
        echo "V077_KEEP tmp=$TMPDIR home=$HOME"
        rm -rf "$LOCKDIR" 2>/dev/null || true
    fi
}
trap cleanup EXIT

Xvfb $DISP -screen 0 1280x800x24 >/dev/null 2>&1 &
_XV=$!; sleep 1; export DISPLAY=$DISP
eval "$(dbus-daemon --session --fork --print-address=1 --print-pid=1 | awk 'NR==1{print "DBUS_SESSION_BUS_ADDRESS="$1} NR==2{print "DBUS_PID="$1}')"
export DBUS_SESSION_BUS_ADDRESS

start_fonts() {
    : > "$TMPDIR/fonts.log"
    MARKHOR_FONTS_GEOMETRY=110,60,940,600 markhor-fonts >"$TMPDIR/fonts.log" 2>&1 &
    FONTS_PID=$!
    sleep 3
    grep -q "FONTS_READY families=" "$TMPDIR/fonts.log" \
      || fail "fonts did not start"
    FAMS=$(sed -n 's/.*FONTS_READY families=\([0-9]*\).*/\1/p' "$TMPDIR/fonts.log" | tail -1)
    [ -n "$FAMS" ] && [ "$FAMS" -gt 40 ] || fail "too few families for the gate ($FAMS)"
    MAX=$((FAMS - 13))
    THUMB_H=$((410 * 13 / FAMS)); [ "$THUMB_H" -lt 28 ] && THUMB_H=28
    CENTRE=$((174 + THUMB_H / 2))
    HALF_Y=$((CENTRE + (410 - THUMB_H) / 2))
    FWID=$(xdotool search --class markhor-fonts | head -1)
    [ -n "$FWID" ] || FWID=$(xdotool search --name Fonts | head -1)
    [ -n "$FWID" ] || fail "fonts window not found"
    WX=$(xwininfo -id "$FWID" | awk '/Absolute upper-left X/ {print $4}')
    WY=$(xwininfo -id "$FWID" | awk '/Absolute upper-left Y/ {print $4}')
    echo "FONTS_WINDOW x=$WX y=$WY families=$FAMS max=$MAX thumb_h=$THUMB_H centre=$CENTRE half_y=$HALF_Y"
}
# Client coords (940x600): family-list scrollbar track
# x=240..246 (centre 243), track y=174 h=410, 13 rows
# visible, max offset = families - 13 (from the log).
click_rel() { xdotool mousemove $(($WX + $1)) $(($WY + $2)) click 1; sleep "${3:-1}"; }
drag_y() {
    xdotool mousemove $(($WX + 243)) $(($WY + $1)) mousedown 1; sleep 0.5
    shift
    for _y in "$@"; do
        xdotool mousemove $(($WX + 243)) $(($WY + _y)); sleep 0.4
    done
}
release_y() { xdotool mousemove $(($WX + 243)) $(($WY + $1)) mouseup 1; sleep "${2:-1}"; }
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
    start_fonts
}

run_light() {
    start_session light
    HALF=$((MAX / 2))

    # --- Drag thumb to ~half. ---
    drag_y "$CENTRE" $((CENTRE + (HALF_Y - CENTRE) / 3)) \
      $((CENTRE + 2 * (HALF_Y - CENTRE) / 3)) "$HALF_Y"
    sleep 0.4
    grep -q "FONTS_SB_DRAG_BEGIN offset=0 max=$MAX " "$TMPDIR/fonts.log" \
      || fail "drag begin at 0 (no jump on grab)"
    STEPS=$(grep -c "^FONTS_SB_DRAG offset=" "$TMPDIR/fonts.log")
    [ "$STEPS" -ge 2 ] || fail "drag steps ($STEPS)"
    MID=$(last_offset "$TMPDIR/fonts.log" "^FONTS_SB_DRAG offset=")
    [ "$MID" -ge $((HALF - 3)) ] && [ "$MID" -le $((HALF + 3)) ] \
      || fail "half offset ($MID of $MAX)"
    sh scripts/ov-capture.sh "$OUT/light-fonts-dragging.png" || fail "capture dragging"
    release_y "$HALF_Y" 1
    grep -q "^FONTS_SB_DRAG_END offset=$MID max=$MAX" "$TMPDIR/fonts.log" \
      || fail "drag end at $MID"
    echo "GUI_FONTS_SB_DRAG_OK steps=$STEPS offset=$MID max=$MAX"

    # --- Plain click on the thumb: no jump. Motion after
    # release: no scroll (drag really ended). ---
    click_rel 243 "$HALF_Y" 1
    ENDS=$(grep -c "^FONTS_SB_DRAG_END offset=$MID " "$TMPDIR/fonts.log")
    [ "$ENDS" -eq 2 ] || fail "plain click no jump (ends=$ENDS)"
    BEFORE=$(grep -c "^FONTS_SB_DRAG offset=" "$TMPDIR/fonts.log")
    xdotool mousemove $(($WX + 243)) $(($WY + 220)); sleep 0.6
    xdotool mousemove $(($WX + 500)) $(($WY + 200)); sleep 0.6
    AFTER=$(grep -c "^FONTS_SB_DRAG offset=" "$TMPDIR/fonts.log")
    [ "$BEFORE" = "$AFTER" ] || fail "scroll after release ($BEFORE -> $AFTER)"
    echo "GUI_FONTS_SB_CLICK_OK no-jump release-ends-drag"

    # --- Track click above the thumb: page back one
    # viewport of rows. Then below: page on again. ---
    click_rel 243 184 1
    TARGET=$(last_offset "$TMPDIR/fonts.log" "^FONTS_SB_TRACK offset=")
    [ "$TARGET" = $((MID - 13)) ] || fail "track page back ($MID -> $TARGET)"
    sh scripts/ov-capture.sh "$OUT/light-fonts-paged-back.png" || fail "capture paged back"
    echo "GUI_FONTS_SB_TRACK_OK page-back $MID->$TARGET"
    click_rel 243 574 1
    TARGET2=$(last_offset "$TMPDIR/fonts.log" "^FONTS_SB_TRACK offset=")
    [ "$TARGET2" = $((TARGET + 13)) ] || fail "track page on ($TARGET -> $TARGET2)"
    echo "GUI_FONTS_SB_TRACK_OK page-on $TARGET->$TARGET2"

    # --- Wheel over the preview pane scrolls nothing
    # (was: scrolled the family list from anywhere). ---
    xdotool mousemove $(($WX + 600)) $(($WY + 300))
    xdotool click --repeat 5 --delay 60 5; sleep 0.5
    if grep -q "^FONTS_SCROLL " "$TMPDIR/fonts.log"; then
        fail "wheel over preview scrolled the list"
    fi
    echo "GUI_FONTS_WHEEL_PREVIEW_OK no-scroll"

    # --- Wheel clamps at both ends (was clamped only at
    # the top, offset ran past the end). ---
    NOTCHES=$((MAX / 3 + 10))
    xdotool mousemove $(($WX + 120)) $(($WY + 300))
    xdotool click --repeat "$NOTCHES" --delay 25 5; sleep 0.8
    WEND=$(last_offset "$TMPDIR/fonts.log" "^FONTS_SCROLL offset=")
    [ "$WEND" = "$MAX" ] || fail "wheel clamps at end (offset=$WEND max=$MAX)"
    OVER=$(grep "^FONTS_SCROLL offset=" "$TMPDIR/fonts.log" \
      | sed -n 's/.*offset=\([0-9]*\).*/\1/p' | sort -n | tail -1)
    [ "$OVER" -le "$MAX" ] || fail "wheel offset past end ($OVER)"
    xdotool click --repeat "$NOTCHES" --delay 25 4; sleep 0.8
    WTOP=$(last_offset "$TMPDIR/fonts.log" "^FONTS_SCROLL offset=")
    [ "$WTOP" = "0" ] || fail "wheel clamps at top (offset=$WTOP)"
    echo "GUI_FONTS_SB_WHEEL_CLAMP_OK end=$MAX top=0"

    kill_pid "$FONTS_PID"; FONTS_PID=""; sleep 0.5
    stop_session
}
run_light

run_dark() {
    start_session dark
    HALF=$((MAX / 2))
    drag_y "$CENTRE" $((CENTRE + (HALF_Y - CENTRE) / 2)) "$HALF_Y"
    sleep 0.4
    grep -q "FONTS_SB_DRAG_BEGIN offset=0 max=$MAX " "$TMPDIR/fonts.log" \
      || fail "drag begin (dark)"
    MID=$(last_offset "$TMPDIR/fonts.log" "^FONTS_SB_DRAG offset=")
    [ "$MID" -ge $((HALF - 3)) ] && [ "$MID" -le $((HALF + 3)) ] \
      || fail "half offset dark ($MID of $MAX)"
    sh scripts/ov-capture.sh "$OUT/dark-fonts-dragging.png" || fail "capture dragging (dark)"
    release_y "$HALF_Y" 1
    grep -q "^FONTS_SB_DRAG_END offset=$MID max=$MAX" "$TMPDIR/fonts.log" \
      || fail "drag end (dark)"
    echo "GUI_FONTS_SB_DRAG_OK dark offset=$MID max=$MAX"
    kill_pid "$FONTS_PID"; FONTS_PID=""; sleep 0.5
    stop_session
}
run_dark

python3 - <<'PYEOF' || fail "screenshots missing/identical"
import glob, hashlib
files = sorted(glob.glob("docs/screenshots/v0.0.77/*.png"))
assert len(files) == 3, files
hashes = {hashlib.md5(open(f, "rb").read()).hexdigest() for f in files}
assert len(hashes) == 3, "duplicate screenshots"
print("V077_SHOTS_OK", len(files))
PYEOF
python3 scripts/audit-broken-spaces.py "$OUT" || fail "broken spaces audit"
echo "V077_PROOF_OK"
