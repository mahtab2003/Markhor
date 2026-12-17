#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# v070-proof.sh — v0.0.70 proof: Settings sidebar scrollbar.
#
# Audit: the Settings sidebar offset was wheel-only
# (ButtonPress detail 4/5, +-60, clamped only in draw)
# with no painted thumb, no thumb drag and no track
# click — even though Settings itself exposes the
# scrollbar_visibility / scrollbar_click tokens. v0.0.70
# paints the thumb (scrollbar_visibility token), shared
# appkit scrollbar math in pixel units, one
# sidebar_scrollbar geometry helper for paint + hit-test,
# press-on-thumb drag (grab offset preserved, no jump),
# track click pages/jumps per scrollbar_click checked
# before sidebar row hits and before the divider drag,
# wheel clamped at both ends.
#
# Deterministic gate: GUI under Xvfb, 27 pages at 30 px
# pitch in the 800x620 window (viewport 536, max offset
# 274), xdotool real press-move-release drags: drag to
# ~half, plain thumb click (no jump), motion after
# release (no scroll), track clicks page back and on,
# wheel clamps at both ends, divider drag still works.
# Dark run repeats the drag. Captures
# docs/screenshots/v0.0.70/ (light + dark). PID-scoped
# cleanup.
set -e
cd "$(dirname "$0")/.."
export PATH="$HOME/.cargo/bin:$PWD/target/apt-tools/root/usr/bin:$PATH"
export CARGO_BUILD_JOBS=2 LIBRARY_PATH="$PWD/tools/lib"
export TMPDIR="$PWD/target/tmp-build"; mkdir -p "$TMPDIR"
cargo build 2>/dev/null
cargo build --examples 2>/dev/null
export PATH="$PWD/target/debug:$PATH"
OUT=docs/screenshots/v0.0.70
mkdir -p "$OUT"; rm -f "$OUT"/*.png "$OUT"/exclusions.json
. "$(dirname "$0")/proof-common.sh"
export HOME="$PWD/target/v070-home-$RUN_ID"
export TMPDIR="$PWD/target/v070-tmp-$RUN_ID"
rm -rf "$HOME" "$TMPDIR"
mkdir -p "$HOME/.config/markhor" "$HOME/Desktop" "$HOME/Documents" \
  "$HOME/Downloads" "$HOME/Pictures" "$HOME/Music" \
  "$HOME/.local/share/markhor" "$TMPDIR"
printf 'comp_mode = "on"\n' > "$HOME/.config/markhor/wm.toml"
export XDG_RUNTIME_DIR="$TMPDIR/run"; mkdir -p "$XDG_RUNTIME_DIR"; chmod 700 "$XDG_RUNTIME_DIR"
export SDL_AUDIODRIVER=dummy
fail() {
    echo "V070_FAIL: $1"
    tail -20 "$TMPDIR/session.log" 2>/dev/null || true
    tail -30 "$TMPDIR/settings.log" 2>/dev/null || true
    exit 1
}
kill_pid() { [ -n "${1:-}" ] && kill "$1" 2>/dev/null || true; }
stop_session() {
    if [ -n "${SES_PID:-}" ]; then
        for c in $(pgrep -P "$SES_PID" 2>/dev/null || true); do kill_pid "$c"; done
        kill_pid "$SES_PID"; SES_PID=""
    fi
    kill_pid "${SET_PID:-}"; SET_PID=""
    sleep 1
}
cleanup() {
    stop_session
    kill_pid "${_XV:-}"; kill_pid "${DBUS_PID:-}"
    if [ -z "${V070_KEEP:-}" ]; then
        rm -rf "$LOCKDIR" "$HOME" "$TMPDIR" 2>/dev/null || true
    else
        echo "V070_KEEP tmp=$TMPDIR home=$HOME"
        rm -rf "$LOCKDIR" 2>/dev/null || true
    fi
}
trap cleanup EXIT

Xvfb $DISP -screen 0 1280x800x24 >/dev/null 2>&1 &
_XV=$!; sleep 1; export DISPLAY=$DISP
eval "$(dbus-daemon --session --fork --print-address=1 --print-pid=1 | awk 'NR==1{print "DBUS_SESSION_BUS_ADDRESS="$1} NR==2{print "DBUS_PID="$1}')"
export DBUS_SESSION_BUS_ADDRESS

start_settings() {
    : > "$TMPDIR/settings.log"
    markhor-settings >"$TMPDIR/settings.log" 2>&1 &
    SET_PID=$!
    sleep 3
    grep -q "SETTINGS_READY" "$TMPDIR/settings.log" \
      || fail "settings did not start"
    PWID=$(xdotool search --class Settings | head -1)
    [ -n "$PWID" ] || PWID=$(xdotool search --name "System Settings" | head -1)
    [ -n "$PWID" ] || fail "settings window not found"
    WX=$(xwininfo -id "$PWID" | awk '/Absolute upper-left X/ {print $4}')
    WY=$(xwininfo -id "$PWID" | awk '/Absolute upper-left Y/ {print $4}')
    echo "SETTINGS_WINDOW x=$WX y=$WY"
}
# Client coords (800x620, sidebar 232): sidebar scrollbar
# track x=222..228 (centre 225, clear of the divider grab
# zone 228..236), track y=80 h=536; 27 pages, max offset
# 328, thumb h=332, centre y=246 at offset 0; half travel
# (+102) ends y=348 at offset 164 (v0.0.153 pitch 32).
click_rel() { xdotool mousemove $(($WX + $1)) $(($WY + $2)) click 1; sleep "${3:-1}"; }
drag_y() {
    xdotool mousemove $(($WX + 225)) $(($WY + $1)) mousedown 1; sleep 0.5
    shift
    for _y in "$@"; do
        xdotool mousemove $(($WX + 225)) $(($WY + _y)); sleep 0.4
    done
}
release_y() { xdotool mousemove $(($WX + 225)) $(($WY + $1)) mouseup 1; sleep "${2:-1}"; }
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
    start_settings
}

run_light() {
    start_session light

    # --- Drag thumb to ~half. ---
    drag_y 246 280 314 348
    sleep 0.4
    grep -q "SETTINGS_SB_DRAG_BEGIN offset=0 max=328 " "$TMPDIR/settings.log" \
      || fail "drag begin at 0 (no jump on grab)"
    STEPS=$(grep -c "^SETTINGS_SB_DRAG offset=" "$TMPDIR/settings.log")
    [ "$STEPS" -ge 2 ] || fail "drag steps ($STEPS)"
    MID=$(last_offset "$TMPDIR/settings.log" "^SETTINGS_SB_DRAG offset=")
    [ "$MID" -ge 157 ] && [ "$MID" -le 171 ] || fail "half offset ($MID of 328)"
    sh scripts/ov-capture.sh "$OUT/light-settings-dragging.png" || fail "capture dragging"
    release_y 348 1
    grep -q "^SETTINGS_SB_DRAG_END offset=$MID max=328" "$TMPDIR/settings.log" \
      || fail "drag end at $MID"
    echo "GUI_SETTINGS_SB_DRAG_OK steps=$STEPS offset=$MID max=328"

    # --- Plain click on the thumb: no jump. Motion after
    # release: no scroll (drag really ended). ---
    click_rel 225 348 1
    ENDS=$(grep -c "^SETTINGS_SB_DRAG_END offset=$MID " "$TMPDIR/settings.log")
    [ "$ENDS" -eq 2 ] || fail "plain click no jump (ends=$ENDS)"
    BEFORE=$(grep -c "^SETTINGS_SB_DRAG offset=" "$TMPDIR/settings.log")
    xdotool mousemove $(($WX + 225)) $(($WY + 200)); sleep 0.6
    xdotool mousemove $(($WX + 500)) $(($WY + 300)); sleep 0.6
    AFTER=$(grep -c "^SETTINGS_SB_DRAG offset=" "$TMPDIR/settings.log")
    [ "$BEFORE" = "$AFTER" ] || fail "scroll after release ($BEFORE -> $AFTER)"
    echo "GUI_SETTINGS_SB_CLICK_OK no-jump release-ends-drag"

    # --- Track click above the thumb: page back one
    # viewport. Then below: page on again. ---
    click_rel 225 100 1
    TARGET=$(last_offset "$TMPDIR/settings.log" "^SETTINGS_SB_TRACK offset=")
    [ -n "$TARGET" ] && [ "$TARGET" -lt "$MID" ] || fail "track page back ($MID -> $TARGET)"
    sh scripts/ov-capture.sh "$OUT/light-settings-paged-back.png" || fail "capture paged back"
    echo "GUI_SETTINGS_SB_TRACK_OK page-back $MID->$TARGET"
    click_rel 225 600 1
    TARGET2=$(last_offset "$TMPDIR/settings.log" "^SETTINGS_SB_TRACK offset=")
    [ -n "$TARGET2" ] && [ "$TARGET2" -gt "$TARGET" ] || fail "track page on ($TARGET -> $TARGET2)"
    echo "GUI_SETTINGS_SB_TRACK_OK page-on $TARGET->$TARGET2"

    # --- Wheel clamps at both ends (was clamped only in
    # draw, offset itself unbounded). ---
    xdotool mousemove $(($WX + 100)) $(($WY + 300))
    i=0; while [ "$i" -lt 10 ]; do xdotool click 5; sleep 0.15; i=$((i + 1)); done
    sleep 0.5
    WEND=$(last_offset "$TMPDIR/settings.log" "^SETTINGS_SCROLL offset=")
    [ "$WEND" = "328" ] || fail "wheel clamps at end (offset=$WEND)"
    OVER=$(grep "^SETTINGS_SCROLL offset=" "$TMPDIR/settings.log" \
      | sed -n 's/.*offset=\([0-9]*\).*/\1/p' | sort -n | tail -1)
    [ "$OVER" -le 328 ] || fail "wheel offset past end ($OVER)"
    i=0; while [ "$i" -lt 10 ]; do xdotool click 4; sleep 0.15; i=$((i + 1)); done
    sleep 0.5
    WTOP=$(last_offset "$TMPDIR/settings.log" "^SETTINGS_SCROLL offset=")
    [ "$WTOP" = "0" ] || fail "wheel clamps at top (offset=$WTOP)"
    echo "GUI_SETTINGS_SB_WHEEL_CLAMP_OK end=328 top=0"

    # --- Divider drag still works (thumb strip does not
    # steal it, and vice versa): widen then restore. ---
    xdotool mousemove $(($WX + 232)) $(($WY + 300)) mousedown 1; sleep 0.5
    xdotool mousemove $(($WX + 262)) $(($WY + 300)); sleep 0.5
    xdotool mousemove $(($WX + 262)) $(($WY + 300)) mouseup 1; sleep 1
    grep -q "sidebar_width = 262" "$HOME/.config/markhor/settings-ui.toml" \
      || fail "divider widen persisted"
    xdotool mousemove $(($WX + 262)) $(($WY + 300)) mousedown 1; sleep 0.5
    xdotool mousemove $(($WX + 232)) $(($WY + 300)); sleep 0.5
    xdotool mousemove $(($WX + 232)) $(($WY + 300)) mouseup 1; sleep 1
    grep -q "sidebar_width = 232" "$HOME/.config/markhor/settings-ui.toml" \
      || fail "divider restore persisted"
    echo "GUI_SETTINGS_DIVIDER_OK widen+restore persisted"

    kill_pid "$SET_PID"; SET_PID=""; sleep 0.5
    stop_session
}
run_light

run_dark() {
    start_session dark
    drag_y 246 297 348
    sleep 0.4
    grep -q "SETTINGS_SB_DRAG_BEGIN offset=0 max=328 " "$TMPDIR/settings.log" \
      || fail "drag begin (dark)"
    MID=$(last_offset "$TMPDIR/settings.log" "^SETTINGS_SB_DRAG offset=")
    [ "$MID" -ge 157 ] && [ "$MID" -le 171 ] || fail "half offset dark ($MID of 328)"
    sh scripts/ov-capture.sh "$OUT/dark-settings-dragging.png" || fail "capture dragging (dark)"
    release_y 348 1
    grep -q "^SETTINGS_SB_DRAG_END offset=$MID max=328" "$TMPDIR/settings.log" \
      || fail "drag end (dark)"
    echo "GUI_SETTINGS_SB_DRAG_OK dark offset=$MID max=328"
    kill_pid "$SET_PID"; SET_PID=""; sleep 0.5
    stop_session
}
run_dark

python3 - <<'PYEOF' || fail "screenshots missing/identical"
import glob, hashlib
files = sorted(glob.glob("docs/screenshots/v0.0.70/*.png"))
assert len(files) == 3, files
hashes = {hashlib.md5(open(f, "rb").read()).hexdigest() for f in files}
assert len(hashes) == 3, "duplicate screenshots"
print("V070_SHOTS_OK", len(files))
PYEOF
python3 scripts/audit-broken-spaces.py "$OUT" || fail "broken spaces audit"
echo "V070_PROOF_OK"
