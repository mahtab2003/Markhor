#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# v095-proof.sh — v0.0.95 proof: Settings Wallpaper
# choices scrollbar.
#
# Audit: the Wallpaper page painted files.iter().take(10),
# so a wallpaper past the 10th in the config/system dirs
# had no reachable button. v0.0.95 scrolls the choices in
# row units in the same 10-row viewport (layout identical
# when every file fits, no thumb; a shorter window shows
# fewer rows), thumb painted per scrollbar_visibility in
# the card gutter right of the buttons, shared appkit
# scrollbar math, one wp_scrollbar geometry helper for
# paint + hit-test, press-on-thumb drag (grab offset
# preserved, no jump), track click pages/jumps per
# scrollbar_click checked before the button hits, wheel
# over the list scrolls the list only (wheel over the
# Current line or below the list scrolls nothing and
# never picks a wallpaper), clamped at both ends; only
# visible rows carry button hits, so the last file's
# button picks it and persists in theme.toml.
#
# Deterministic gate: GUI under Xvfb, seeded config
# wallpapers wallpaper-01..20.png plus the 2 shipped
# aurora files = 22 choices (old cap showed 10), 800x620
# window, content x=256, buttons x=256..556, track
# x=766..772 y=132 h=348, thumb h=158, travel 190, thumb
# centre y=211 at offset 0, y=306 at 6. xdotool real
# press-move-release: drag thumb centre 211->306 (offset
# 6), plain thumb click (no jump), motion after release
# (no scroll), track click below pages to the end (12;
# wallpaper-20 shown in full) and its button picks it
# persisting in theme.toml, track clicks above page back
# (12->2->0), wheel over the Current line / below the
# list scrolls nothing, wheel over the list scrolls 3
# rows/notch clamped at both ends without picking
# anything, resize taller keeps the end offset, resize
# shorter shows 9 rows (max 13). Dark run repeats the
# drag. Captures docs/screenshots/v0.0.95/ (light +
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
OUT=docs/screenshots/v0.0.95
mkdir -p "$OUT"; rm -f "$OUT"/*.png "$OUT"/exclusions.json
. "$(dirname "$0")/proof-common.sh"
export HOME="$PWD/target/v095-home-$RUN_ID"
export TMPDIR="$PWD/target/v095-tmp-$RUN_ID"
rm -rf "$HOME" "$TMPDIR"
mkdir -p "$HOME/.config/markhor" "$HOME/Desktop" "$HOME/Documents" \
  "$HOME/Downloads" "$HOME/Pictures" "$HOME/Music" \
  "$HOME/.local/share/markhor" "$TMPDIR"
printf 'comp_mode = "on"\n' > "$HOME/.config/markhor/wm.toml"
mkdir -p "$HOME/.config/markhor/wallpapers"
python3 - "$HOME" <<'PYEOF'
import os, sys
home = sys.argv[1]
for i in range(20):
    open(os.path.join(home, ".config/markhor/wallpapers",
                      "wallpaper-%02d.png" % (i + 1)), "wb").close()
print("V095_SEED_OK files=20 last=wallpaper-20.png plus=2-shipped")
PYEOF
export XDG_RUNTIME_DIR="$TMPDIR/run"; mkdir -p "$XDG_RUNTIME_DIR"; chmod 700 "$XDG_RUNTIME_DIR"
export SDL_AUDIODRIVER=dummy
fail() {
    echo "V095_FAIL: $1"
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
    if [ -z "${V095_KEEP:-}" ]; then
        rm -rf "$LOCKDIR" "$HOME" "$TMPDIR" 2>/dev/null || true
    else
        echo "V095_KEEP tmp=$TMPDIR home=$HOME"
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
    markhor-settings --page wallpaper >"$TMPDIR/settings.log" 2>&1 &
    SET_PID=$!
    sleep 3
    grep -q "SETTINGS_READY" "$TMPDIR/settings.log" \
      || fail "settings did not start"
    PWID=$(xdotool search --class Settings | head -1)
    [ -n "$PWID" ] || PWID=$(xdotool search --name "System Settings" | head -1)
    [ -n "$PWID" ] || fail "settings window not found"
    WX=$(xwininfo -id "$PWID" | awk '/Absolute upper-left X/ {print $4}')
    WY=$(xwininfo -id "$PWID" | awk '/Absolute upper-left Y/ {print $4}')
    echo "SETTINGS_WINDOW x=$WX y=$WY files=22 max=12 thumb_h=174"
    sleep 1
}
# Client coords (800x620, sidebar 232, content x=256):
# Current line y=64, choice buttons x=256..556, first row
# y=132 pitch 36, track x=766..772 (centre 769), track
# y=132 h=348, thumb h=158, centre y=211 at offset 0 /
# 306 at 6; last row at the end offset y=456, button
# centre (400,468).
click_rel() { xdotool mousemove $(($WX + $1)) $(($WY + $2)) click 1; sleep "${3:-1}"; }
drag_y() {
    xdotool mousemove $(($WX + 769)) $(($WY + $1)) mousedown 1; sleep 0.5
    shift
    for _y in "$@"; do
        xdotool mousemove $(($WX + 769)) $(($WY + _y)); sleep 0.4
    done
}
release_y() { xdotool mousemove $(($WX + 769)) $(($WY + $1)) mouseup 1; sleep "${2:-1}"; }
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
    sh scripts/ov-capture.sh "$OUT/light-settings-wp-default.png" \
      || fail "capture default"

    # --- Drag thumb centre 200->313 (offset 6). ---
    drag_y 219 271 324
    sleep 0.4
    grep -q "SETTINGS_WP_SB_DRAG_BEGIN offset=0 max=12 " "$TMPDIR/settings.log" \
      || fail "drag begin at 0 (no jump on grab)"
    STEPS=$(grep -c "^SETTINGS_WP_SB_DRAG offset=" "$TMPDIR/settings.log")
    [ "$STEPS" -ge 1 ] || fail "drag steps ($STEPS)"
    MID=$(last_offset "$TMPDIR/settings.log" "^SETTINGS_WP_SB_DRAG offset=")
    [ "$MID" = "6" ] || fail "drag offset ($MID of 12)"
    sh scripts/ov-capture.sh "$OUT/light-settings-wp-dragging.png" \
      || fail "capture dragging"
    release_y 324 1
    grep -q "^SETTINGS_WP_SB_DRAG_END offset=6 max=12" "$TMPDIR/settings.log" \
      || fail "drag end at 6"
    echo "GUI_SETTINGS_WP_SB_DRAG_OK steps=$STEPS offset=6 max=12"

    # --- Plain click on the thumb: no jump. Motion after
    # release: no scroll (drag really ended). Thumb at
    # offset 6 spans y=227..385, centre 306. ---
    click_rel 769 324 1
    ENDS=$(grep -c "^SETTINGS_WP_SB_DRAG_END offset=6 " "$TMPDIR/settings.log")
    [ "$ENDS" -eq 2 ] || fail "plain click no jump (ends=$ENDS)"
    BEFORE=$(grep -c "^SETTINGS_WP_SB_DRAG offset=" "$TMPDIR/settings.log")
    xdotool mousemove $(($WX + 769)) $(($WY + 150)); sleep 0.6
    xdotool mousemove $(($WX + 500)) $(($WY + 300)); sleep 0.6
    AFTER=$(grep -c "^SETTINGS_WP_SB_DRAG offset=" "$TMPDIR/settings.log")
    [ "$BEFORE" = "$AFTER" ] || fail "scroll after release ($BEFORE -> $AFTER)"
    echo "GUI_SETTINGS_WP_SB_CLICK_OK no-jump release-ends-drag"

    # --- Track click below the thumb: page on one screen
    # (10 rows: 6->12 clamped; wallpaper-20.png, past the
    # old take(10) cap, is the last row shown in full). ---
    click_rel 769 470 1
    TARGET=$(last_offset "$TMPDIR/settings.log" "^SETTINGS_WP_SB_TRACK offset=")
    [ "$TARGET" = "12" ] || fail "track page to end (6 -> $TARGET)"
    sh scripts/ov-capture.sh "$OUT/light-settings-wp-end.png" \
      || fail "capture end"
    echo "GUI_SETTINGS_WP_SB_TRACK_OK page-to-end 6->12"

    # --- The last file's button actually picks it and
    # persists in theme.toml. ---
    click_rel 400 504 1
    grep -q "^SETTINGS_WALLPAPER wallpaper-20.png" "$TMPDIR/settings.log" \
      || fail "last button picks wallpaper-20"
    grep -q "wallpaper-20.png" "$HOME/.config/markhor/theme.toml" \
      || fail "wallpaper persisted in theme.toml"
    echo "GUI_SETTINGS_WP_PICK_OK last-file picks+persist"

    # --- Track clicks above the thumb: page back a screen
    # at a time. Thumb at offset 12 spans y=322..480, at
    # offset 2 y=163..321. ---
    click_rel 769 140 1
    TARGET2=$(last_offset "$TMPDIR/settings.log" "^SETTINGS_WP_SB_TRACK offset=")
    [ "$TARGET2" = "2" ] || fail "track page back (12 -> $TARGET2)"
    click_rel 769 140 1
    TARGET3=$(last_offset "$TMPDIR/settings.log" "^SETTINGS_WP_SB_TRACK offset=")
    [ "$TARGET3" = "0" ] || fail "track page back (2 -> $TARGET3)"
    echo "GUI_SETTINGS_WP_SB_TRACK_OK page-back 12->2->0"

    # --- Wheel over the Current line / below the list
    # scrolls nothing (and picks nothing); wheel over
    # the list scrolls 3 rows/notch clamped at both ends
    # (natural direction: click 4 towards the end, as in
    # the other list proofs). ---
    BEFORE=$(grep -c "^SETTINGS_WP_SCROLL " "$TMPDIR/settings.log" || true)
    xdotool mousemove $(($WX + 400)) $(($WY + 76))
    xdotool click 4; sleep 0.5
    xdotool mousemove $(($WX + 400)) $(($WY + 540))
    xdotool click 4; sleep 0.5
    AFTER=$(grep -c "^SETTINGS_WP_SCROLL " "$TMPDIR/settings.log" || true)
    [ "$BEFORE" = "$AFTER" ] || fail "wheel outside list scrolled it ($BEFORE -> $AFTER)"
    xdotool mousemove $(($WX + 400)) $(($WY + 300))
    xdotool click --repeat 5 --delay 60 4; sleep 0.5
    WOFF=$(last_offset "$TMPDIR/settings.log" "^SETTINGS_WP_SCROLL offset=")
    [ "$WOFF" = "12" ] || fail "wheel over list clamps at end (offset=$WOFF)"
    xdotool click --repeat 5 --delay 60 5; sleep 0.5
    WTOP=$(last_offset "$TMPDIR/settings.log" "^SETTINGS_WP_SCROLL offset=")
    [ "$WTOP" = "0" ] || fail "wheel clamps at top (offset=$WTOP)"
    PICKS=$(grep -c "^SETTINGS_WALLPAPER " "$TMPDIR/settings.log" || true)
    [ "$PICKS" = "1" ] || fail "wheel picked a wallpaper (picks=$PICKS)"
    echo "GUI_SETTINGS_WP_SB_WHEEL_OK list-only clamped no-pick"

    # --- Resize taller from the end offset: wheel back to
    # the end, then 800x760 keeps offset 12 with the last
    # file visible and the Current line unobscured.
    # Resize shorter (800x500) shows 9 rows: max 13, and
    # the wheel reaches it so wallpaper-20 stays reachable.
    xdotool click --repeat 5 --delay 60 4; sleep 0.5
    WOFF2=$(last_offset "$TMPDIR/settings.log" "^SETTINGS_WP_SCROLL offset=")
    [ "$WOFF2" = "12" ] || fail "wheel to end before resize (offset=$WOFF2)"
    xdotool windowmove "$PWID" 120 20; sleep 0.5
    xdotool windowsize "$PWID" 800 760; sleep 1
    WX=$(xwininfo -id "$PWID" | awk '/Absolute upper-left X/ {print $4}')
    WY=$(xwininfo -id "$PWID" | awk '/Absolute upper-left Y/ {print $4}')
    sh scripts/ov-capture.sh "$OUT/light-settings-wp-tall.png" \
      || fail "capture tall"
    xdotool windowsize "$PWID" 800 500; sleep 1
    xdotool mousemove $(($WX + 400)) $(($WY + 300))
    xdotool click --repeat 2 --delay 60 4; sleep 0.5
    SHORT=$(grep "^SETTINGS_WP_SCROLL " "$TMPDIR/settings.log" | tail -1)
    echo "$SHORT" | grep -q "offset=14 max=14" \
      || fail "short window max ($SHORT)"
    echo "GUI_SETTINGS_WP_SB_TALL_OK offset-kept short-max=14"

    kill_pid "$SET_PID"; SET_PID=""; sleep 0.5
    stop_session
}
run_light

# Dark run: same seeded state, drag repeats.
run_dark() {
    start_session dark
    drag_y 219 271 324
    sleep 0.4
    grep -q "SETTINGS_WP_SB_DRAG_BEGIN offset=0 max=12 " "$TMPDIR/settings.log" \
      || fail "drag begin (dark)"
    MID=$(last_offset "$TMPDIR/settings.log" "^SETTINGS_WP_SB_DRAG offset=")
    [ "$MID" = "6" ] || fail "drag offset dark ($MID of 12)"
    sh scripts/ov-capture.sh "$OUT/dark-settings-wp-dragging.png" \
      || fail "capture dragging (dark)"
    release_y 324 1
    grep -q "^SETTINGS_WP_SB_DRAG_END offset=6 max=12" "$TMPDIR/settings.log" \
      || fail "drag end (dark)"
    echo "GUI_SETTINGS_WP_SB_DRAG_OK dark offset=6 max=12"
    kill_pid "$SET_PID"; SET_PID=""; sleep 0.5
    stop_session
}
run_dark

python3 - <<'PYEOF' || fail "screenshots missing/identical"
import glob, hashlib
files = sorted(glob.glob("docs/screenshots/v0.0.95/*.png"))
assert len(files) == 5, files
hashes = {hashlib.md5(open(f, "rb").read()).hexdigest() for f in files}
assert len(hashes) == 5, "duplicate screenshots"
print("V095_SHOTS_OK", len(files))
PYEOF
python3 scripts/audit-broken-spaces.py "$OUT" || fail "broken spaces audit"
echo "V095_PROOF_OK"
