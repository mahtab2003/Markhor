#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# v078-proof.sh — v0.0.78 proof: Voice Notes memo-list
# scrollbar.
#
# Audit: Voice Notes has no sidebar — the wheel handler
# split on x<250 into a scroll_sub offset that nothing
# ever painted, so wheeling over the left part of the
# window scrolled nothing (dead zone), while the real
# memo-list offset (scroll) was wheel-only (+-3 rows,
# clamped only at the top — wheeling down ran past the
# end) with no painted thumb, no thumb drag and no
# track click. v0.0.78 paints the thumb
# (scrollbar_visibility token), shared appkit
# scrollbar math in row units, one list_scrollbar
# geometry helper for paint + hit-test, press-on-thumb
# drag (grab offset preserved, no jump), track click
# pages/jumps per scrollbar_click checked before memo
# row / Play / Delete hits, wheel anywhere over the
# list (dead zone removed), clamped at both ends.
# (Store remains wheel-only.)
#
# Deterministic gate: GUI under Xvfb over a fixture of
# 29 real .wav memos (Memo 01..29, python wave module)
# in $HOME/.local/share/markhor/memos; list_memos sorts
# name descending, so Memo 29 is selected first.
# 760x540 window, selected memo => list_y=162
# (128 + button_height 26 + spacing_sm 8), rows 44 px
# at 52 px pitch above the 116 px waveform node =>
# 5 visible rows, max offset 24, track x=744..750
# y=162 h=262, thumb h=45, page = 5 rows. xdotool real
# press-move-release drags: drag thumb centre
# (y=184) to y=292 = offset 12 (half), plain thumb
# click (no jump), motion after release (no scroll),
# track clicks page back (12 -> 7) and on (7 -> 12),
# wheel over the header scrolls nothing, wheel over
# the left side (x=100 < 250, previously dead) clamps
# at both ends (24, then 0). Dark run repeats the
# drag. Captures docs/screenshots/v0.0.78/ (light +
# dark). PID-scoped cleanup.
set -e
cd "$(dirname "$0")/.."
export PATH="$HOME/.cargo/bin:$PWD/target/apt-tools/root/usr/bin:$PATH"
export LD_LIBRARY_PATH="$PWD/target/apt-tools/root/usr/lib/x86_64-linux-gnu${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}"
export CARGO_BUILD_JOBS=2 LIBRARY_PATH="$PWD/tools/lib"
export TMPDIR="$PWD/target/tmp-build"; mkdir -p "$TMPDIR"
cargo build 2>/dev/null
cargo build --examples 2>/dev/null
export PATH="$PWD/target/debug:$PATH"
OUT=docs/screenshots/v0.0.78
mkdir -p "$OUT"; rm -f "$OUT"/*.png "$OUT"/exclusions.json
. "$(dirname "$0")/proof-common.sh"
export HOME="$PWD/target/v078-home-$RUN_ID"
export TMPDIR="$PWD/target/v078-tmp-$RUN_ID"
rm -rf "$HOME" "$TMPDIR"
mkdir -p "$HOME/.config/markhor" "$HOME/Desktop" "$HOME/Documents" \
  "$HOME/Downloads" "$HOME/Pictures" "$HOME/Music" \
  "$HOME/.local/share/markhor/memos" "$TMPDIR"
printf 'comp_mode = "on"\n' > "$HOME/.config/markhor/wm.toml"
export XDG_RUNTIME_DIR="$TMPDIR/run"; mkdir -p "$XDG_RUNTIME_DIR"; chmod 700 "$XDG_RUNTIME_DIR"
export SDL_AUDIODRIVER=dummy
# Fixture: 29 real 1 s PCM WAV memos, Memo 01..29.
python3 - <<'PYEOF'
import math, os, struct, wave
d = os.path.join(os.environ["HOME"], ".local/share/markhor/memos")
for n in range(1, 30):
    w = wave.open(os.path.join(d, "Memo %02d.wav" % n), "wb")
    w.setnchannels(1); w.setsampwidth(2); w.setframerate(8000)
    frames = b"".join(
        struct.pack("<h", int(12000 * math.sin(2 * math.pi * (200 + 20 * n) * i / 8000)))
        for i in range(8000))
    w.writeframes(frames); w.close()
print("V078_FIXTURE_OK memos=29")
PYEOF
fail() {
    echo "V078_FAIL: $1"
    tail -20 "$TMPDIR/session.log" 2>/dev/null || true
    tail -30 "$TMPDIR/voicememos.log" 2>/dev/null || true
    exit 1
}
kill_pid() { [ -n "${1:-}" ] && kill "$1" 2>/dev/null || true; }
stop_session() {
    if [ -n "${SES_PID:-}" ]; then
        for c in $(pgrep -P "$SES_PID" 2>/dev/null || true); do kill_pid "$c"; done
        kill_pid "$SES_PID"; SES_PID=""
    fi
    kill_pid "${VM_PID:-}"; VM_PID=""
    sleep 1
}
cleanup() {
    stop_session
    kill_pid "${_XV:-}"; kill_pid "${DBUS_PID:-}"
    if [ -z "${V078_KEEP:-}" ]; then
        rm -rf "$LOCKDIR" "$HOME" "$TMPDIR" 2>/dev/null || true
    else
        echo "V078_KEEP tmp=$TMPDIR home=$HOME"
        rm -rf "$LOCKDIR" 2>/dev/null || true
    fi
}
trap cleanup EXIT

Xvfb $DISP -screen 0 1280x800x24 >/dev/null 2>&1 &
_XV=$!; sleep 1; export DISPLAY=$DISP
eval "$(dbus-daemon --session --fork --print-address=1 --print-pid=1 | awk 'NR==1{print "DBUS_SESSION_BUS_ADDRESS="$1} NR==2{print "DBUS_PID="$1}')"
export DBUS_SESSION_BUS_ADDRESS

# Client coords (760x540): memo-list scrollbar track
# x=744..750 (centre 747), track y=162 h=262, thumb
# h=45, 5 rows visible, max offset 24, page 5 rows.
MAX=24
CENTRE=184
HALF_Y=292
start_voicememos() {
    : > "$TMPDIR/voicememos.log"
    MARKHOR_VOICEMEMOS_GEOMETRY=170,110,760,540 markhor-voicememos >"$TMPDIR/voicememos.log" 2>&1 &
    VM_PID=$!
    sleep 3
    grep -q "VOICEMEMOS_READY" "$TMPDIR/voicememos.log" \
      || fail "voicememos did not start"
    VWID=$(xdotool search --class markhor-voicememos | head -1)
    [ -n "$VWID" ] || VWID=$(xdotool search --name "Voice Notes" | head -1)
    [ -n "$VWID" ] || fail "voicememos window not found"
    WX=$(xwininfo -id "$VWID" | awk '/Absolute upper-left X/ {print $4}')
    WY=$(xwininfo -id "$VWID" | awk '/Absolute upper-left Y/ {print $4}')
    echo "VOICEMEMOS_WINDOW x=$WX y=$WY memos=29 max=$MAX thumb_h=45 centre=$CENTRE half_y=$HALF_Y"
}
click_rel() { xdotool mousemove $(($WX + $1)) $(($WY + $2)) click 1; sleep "${3:-1}"; }
drag_y() {
    xdotool mousemove $(($WX + 747)) $(($WY + $1)) mousedown 1; sleep 0.5
    shift
    for _y in "$@"; do
        xdotool mousemove $(($WX + 747)) $(($WY + _y)); sleep 0.4
    done
}
release_y() { xdotool mousemove $(($WX + 747)) $(($WY + $1)) mouseup 1; sleep "${2:-1}"; }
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
    start_voicememos
}

run_light() {
    start_session light
    HALF=$((MAX / 2))

    # --- Drag thumb to ~half. ---
    drag_y "$CENTRE" $((CENTRE + (HALF_Y - CENTRE) / 3)) \
      $((CENTRE + 2 * (HALF_Y - CENTRE) / 3)) "$HALF_Y"
    sleep 0.4
    grep -q "VOICEMEMOS_SB_DRAG_BEGIN offset=0 max=$MAX " "$TMPDIR/voicememos.log" \
      || fail "drag begin at 0 (no jump on grab)"
    STEPS=$(grep -c "^VOICEMEMOS_SB_DRAG offset=" "$TMPDIR/voicememos.log")
    [ "$STEPS" -ge 2 ] || fail "drag steps ($STEPS)"
    MID=$(last_offset "$TMPDIR/voicememos.log" "^VOICEMEMOS_SB_DRAG offset=")
    [ "$MID" -ge $((HALF - 3)) ] && [ "$MID" -le $((HALF + 3)) ] \
      || fail "half offset ($MID of $MAX)"
    sh scripts/ov-capture.sh "$OUT/light-voicememos-dragging.png" || fail "capture dragging"
    release_y "$HALF_Y" 1
    grep -q "^VOICEMEMOS_SB_DRAG_END offset=$MID max=$MAX" "$TMPDIR/voicememos.log" \
      || fail "drag end at $MID"
    echo "GUI_VOICEMEMOS_SB_DRAG_OK steps=$STEPS offset=$MID max=$MAX"

    # --- Plain click on the thumb: no jump. Motion after
    # release: no scroll (drag really ended). ---
    click_rel 747 "$HALF_Y" 1
    ENDS=$(grep -c "^VOICEMEMOS_SB_DRAG_END offset=$MID " "$TMPDIR/voicememos.log")
    [ "$ENDS" -eq 2 ] || fail "plain click no jump (ends=$ENDS)"
    BEFORE=$(grep -c "^VOICEMEMOS_SB_DRAG offset=" "$TMPDIR/voicememos.log")
    xdotool mousemove $(($WX + 747)) $(($WY + 220)); sleep 0.6
    xdotool mousemove $(($WX + 400)) $(($WY + 200)); sleep 0.6
    AFTER=$(grep -c "^VOICEMEMOS_SB_DRAG offset=" "$TMPDIR/voicememos.log")
    [ "$BEFORE" = "$AFTER" ] || fail "scroll after release ($BEFORE -> $AFTER)"
    echo "GUI_VOICEMEMOS_SB_CLICK_OK no-jump release-ends-drag"

    # --- Track click above the thumb: page back one
    # viewport of rows. Then below: page on again. ---
    click_rel 747 170 1
    TARGET=$(last_offset "$TMPDIR/voicememos.log" "^VOICEMEMOS_SB_TRACK offset=")
    [ "$TARGET" = $((MID - 5)) ] || fail "track page back ($MID -> $TARGET)"
    sh scripts/ov-capture.sh "$OUT/light-voicememos-paged-back.png" || fail "capture paged back"
    echo "GUI_VOICEMEMOS_SB_TRACK_OK page-back $MID->$TARGET"
    click_rel 747 410 1
    TARGET2=$(last_offset "$TMPDIR/voicememos.log" "^VOICEMEMOS_SB_TRACK offset=")
    [ "$TARGET2" = $((TARGET + 5)) ] || fail "track page on ($TARGET -> $TARGET2)"
    echo "GUI_VOICEMEMOS_SB_TRACK_OK page-on $TARGET->$TARGET2"

    # --- Wheel over the header scrolls nothing. ---
    xdotool mousemove $(($WX + 100)) $(($WY + 60))
    xdotool click --repeat 5 --delay 60 5; sleep 0.5
    if grep -q "^VOICEMEMOS_SCROLL " "$TMPDIR/voicememos.log"; then
        fail "wheel over header scrolled the list"
    fi
    echo "GUI_VOICEMEMOS_WHEEL_HEADER_OK no-scroll"

    # --- Wheel over the left side of the list (x=100,
    # previously the dead scroll_sub zone) scrolls and
    # clamps at both ends (was clamped only at top). ---
    NOTCHES=$((MAX / 3 + 10))
    xdotool mousemove $(($WX + 100)) $(($WY + 300))
    xdotool click --repeat "$NOTCHES" --delay 25 5; sleep 0.8
    WEND=$(last_offset "$TMPDIR/voicememos.log" "^VOICEMEMOS_SCROLL offset=")
    [ "$WEND" = "$MAX" ] || fail "wheel clamps at end (offset=$WEND max=$MAX)"
    OVER=$(grep "^VOICEMEMOS_SCROLL offset=" "$TMPDIR/voicememos.log" \
      | sed -n 's/.*offset=\([0-9]*\).*/\1/p' | sort -n | tail -1)
    [ "$OVER" -le "$MAX" ] || fail "wheel offset past end ($OVER)"
    xdotool click --repeat "$NOTCHES" --delay 25 4; sleep 0.8
    WTOP=$(last_offset "$TMPDIR/voicememos.log" "^VOICEMEMOS_SCROLL offset=")
    [ "$WTOP" = "0" ] || fail "wheel clamps at top (offset=$WTOP)"
    echo "GUI_VOICEMEMOS_SB_WHEEL_CLAMP_OK left-side end=$MAX top=0"

    kill_pid "$VM_PID"; VM_PID=""; sleep 0.5
    stop_session
}
run_light

run_dark() {
    start_session dark
    HALF=$((MAX / 2))
    drag_y "$CENTRE" $((CENTRE + (HALF_Y - CENTRE) / 2)) "$HALF_Y"
    sleep 0.4
    grep -q "VOICEMEMOS_SB_DRAG_BEGIN offset=0 max=$MAX " "$TMPDIR/voicememos.log" \
      || fail "drag begin (dark)"
    MID=$(last_offset "$TMPDIR/voicememos.log" "^VOICEMEMOS_SB_DRAG offset=")
    [ "$MID" -ge $((HALF - 3)) ] && [ "$MID" -le $((HALF + 3)) ] \
      || fail "half offset dark ($MID of $MAX)"
    sh scripts/ov-capture.sh "$OUT/dark-voicememos-dragging.png" || fail "capture dragging (dark)"
    release_y "$HALF_Y" 1
    grep -q "^VOICEMEMOS_SB_DRAG_END offset=$MID max=$MAX" "$TMPDIR/voicememos.log" \
      || fail "drag end (dark)"
    echo "GUI_VOICEMEMOS_SB_DRAG_OK dark offset=$MID max=$MAX"
    kill_pid "$VM_PID"; VM_PID=""; sleep 0.5
    stop_session
}
run_dark

python3 - <<'PYEOF' || fail "screenshots missing/identical"
import glob, hashlib
files = sorted(glob.glob("docs/screenshots/v0.0.78/*.png"))
assert len(files) == 3, files
hashes = {hashlib.md5(open(f, "rb").read()).hexdigest() for f in files}
assert len(hashes) == 3, "duplicate screenshots"
print("V078_SHOTS_OK", len(files))
PYEOF
python3 scripts/audit-broken-spaces.py "$OUT" || fail "broken spaces audit"
echo "V078_PROOF_OK"
