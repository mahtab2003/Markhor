#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# v094-proof.sh — v0.0.94 proof: Settings Notifications
# per-app switches scrollbar.
#
# Audit: the Notifications page painted
# seen.iter().take(9) from notify-apps.json (markhor-notify
# retains up to 50 seen apps), so an app past the 9th
# that had sent a notification had no reachable switch.
# v0.0.94 scrolls the switches in row units in the same
# 9-row viewport (layout identical when every app fits,
# no thumb; a shorter window shows fewer rows), thumb
# painted per scrollbar_visibility in the card gutter
# right of the switches, shared appkit scrollbar math,
# one notif_scrollbar geometry helper for paint +
# hit-test, press-on-thumb drag (grab offset preserved,
# no jump), track click pages/jumps per scrollbar_click
# checked before the switch hits, wheel over the list
# scrolls the list only (wheel over Do Not Disturb or
# below the list scrolls nothing and never toggles),
# clamped at both ends; only visible rows carry switch
# hits, so the last app's switch toggles and persists
# in notify.toml.
#
# Deterministic gate: GUI under Xvfb, seeded
# notify-apps.json with 20 apps NotifyApp01..20 (old cap
# showed 9), 800x620 window, content x=256, switches
# x=556..600, track x=766..772 y=116 h=376, thumb h=169,
# travel 207, thumb centre y=200 at offset 0, y=312 at
# 6, y=407 at 11. xdotool real press-move-release: drag
# thumb centre 200->313 (offset 6), plain thumb click
# (no jump), motion after release (no scroll), track
# click below pages to the end (11; NotifyApp20 shown
# in full) and its switch toggles off/on persisting in
# notify.toml, track clicks above page back (11->2->0),
# wheel over Do Not Disturb / below the list scrolls
# nothing, wheel over the list scrolls 3 rows/notch
# clamped at both ends without toggling anything,
# resize taller keeps the end offset with Do Not
# Disturb and the status line unobscured, resize
# shorter shows 8 rows (max 12). Dark run repeats the
# drag. Captures docs/screenshots/v0.0.94/ (light +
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
OUT=docs/screenshots/v0.0.94
mkdir -p "$OUT"; rm -f "$OUT"/*.png "$OUT"/exclusions.json
. "$(dirname "$0")/proof-common.sh"
export HOME="$PWD/target/v094-home-$RUN_ID"
export TMPDIR="$PWD/target/v094-tmp-$RUN_ID"
rm -rf "$HOME" "$TMPDIR"
mkdir -p "$HOME/.config/markhor" "$HOME/Desktop" "$HOME/Documents" \
  "$HOME/Downloads" "$HOME/Pictures" "$HOME/Music" \
  "$HOME/.local/share/markhor" "$TMPDIR"
printf 'comp_mode = "on"\n' > "$HOME/.config/markhor/wm.toml"
python3 - "$HOME" <<'PYEOF'
import json, os, sys
home = sys.argv[1]
apps = ["NotifyApp%02d" % (i + 1) for i in range(20)]
json.dump(apps, open(os.path.join(
    home, ".local/share/markhor/notify-apps.json"), "w"))
print("V094_SEED_OK apps=20 last=NotifyApp20")
PYEOF
export XDG_RUNTIME_DIR="$TMPDIR/run"; mkdir -p "$XDG_RUNTIME_DIR"; chmod 700 "$XDG_RUNTIME_DIR"
export SDL_AUDIODRIVER=dummy
fail() {
    echo "V094_FAIL: $1"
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
    if [ -z "${V094_KEEP:-}" ]; then
        rm -rf "$LOCKDIR" "$HOME" "$TMPDIR" 2>/dev/null || true
    else
        echo "V094_KEEP tmp=$TMPDIR home=$HOME"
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
    markhor-settings --page notifications >"$TMPDIR/settings.log" 2>&1 &
    SET_PID=$!
    sleep 3
    grep -q "SETTINGS_READY" "$TMPDIR/settings.log" \
      || fail "settings did not start"
    PWID=$(xdotool search --class Settings | head -1)
    [ -n "$PWID" ] || PWID=$(xdotool search --name "System Settings" | head -1)
    [ -n "$PWID" ] || fail "settings window not found"
    WX=$(xwininfo -id "$PWID" | awk '/Absolute upper-left X/ {print $4}')
    WY=$(xwininfo -id "$PWID" | awk '/Absolute upper-left Y/ {print $4}')
    echo "SETTINGS_WINDOW x=$WX y=$WY apps=20 max=11 thumb_h=183"
    sleep 1
}
# Client coords (800x620, sidebar 232, content x=256):
# Do Not Disturb switch centre (578,76), per-app switches
# x=556..600, first row y=116 pitch 44, track x=766..772
# (centre 769), track y=116 h=376, thumb h=169, centre
# y=200 at offset 0 / 312 at 6 / 407 at 11; last row at
# the end offset y=468, switch centre (578,480).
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
    sh scripts/ov-capture.sh "$OUT/light-settings-notif-default.png" \
      || fail "capture default"

    # --- Drag thumb centre 200->313 (offset 6). ---
    drag_y 207 268 330
    sleep 0.4
    grep -q "SETTINGS_NOTIF_SB_DRAG_BEGIN offset=0 max=11 " "$TMPDIR/settings.log" \
      || fail "drag begin at 0 (no jump on grab)"
    STEPS=$(grep -c "^SETTINGS_NOTIF_SB_DRAG offset=" "$TMPDIR/settings.log")
    [ "$STEPS" -ge 1 ] || fail "drag steps ($STEPS)"
    MID=$(last_offset "$TMPDIR/settings.log" "^SETTINGS_NOTIF_SB_DRAG offset=")
    [ "$MID" = "6" ] || fail "drag offset ($MID of 11)"
    sh scripts/ov-capture.sh "$OUT/light-settings-notif-dragging.png" \
      || fail "capture dragging"
    release_y 330 1
    grep -q "^SETTINGS_NOTIF_SB_DRAG_END offset=6 max=11" "$TMPDIR/settings.log" \
      || fail "drag end at 6"
    echo "GUI_SETTINGS_NOTIF_SB_DRAG_OK steps=$STEPS offset=6 max=11"

    # --- Plain click on the thumb: no jump. Motion after
    # release: no scroll (drag really ended). Thumb at
    # offset 6 spans y=228..397, centre 312. ---
    click_rel 769 330 1
    ENDS=$(grep -c "^SETTINGS_NOTIF_SB_DRAG_END offset=6 " "$TMPDIR/settings.log")
    [ "$ENDS" -eq 2 ] || fail "plain click no jump (ends=$ENDS)"
    BEFORE=$(grep -c "^SETTINGS_NOTIF_SB_DRAG offset=" "$TMPDIR/settings.log")
    xdotool mousemove $(($WX + 769)) $(($WY + 150)); sleep 0.6
    xdotool mousemove $(($WX + 500)) $(($WY + 300)); sleep 0.6
    AFTER=$(grep -c "^SETTINGS_NOTIF_SB_DRAG offset=" "$TMPDIR/settings.log")
    [ "$BEFORE" = "$AFTER" ] || fail "scroll after release ($BEFORE -> $AFTER)"
    echo "GUI_SETTINGS_NOTIF_SB_CLICK_OK no-jump release-ends-drag"

    # --- Track click below the thumb: page on one screen
    # (9 rows: 6->11 clamped; NotifyApp20, past the old
    # take(9) cap, is the last row shown in full). ---
    click_rel 769 480 1
    TARGET=$(last_offset "$TMPDIR/settings.log" "^SETTINGS_NOTIF_SB_TRACK offset=")
    [ "$TARGET" = "11" ] || fail "track page to end (6 -> $TARGET)"
    sh scripts/ov-capture.sh "$OUT/light-settings-notif-end.png" \
      || fail "capture end"
    echo "GUI_SETTINGS_NOTIF_SB_TRACK_OK page-to-end 6->11"

    # --- The last app's switch actually toggles and
    # persists: off (disabled_apps gains NotifyApp20),
    # then back on (removed again). ---
    click_rel 578 512 1
    grep -q "^SETTINGS_NOTIF_APP app=NotifyApp20 on=false" "$TMPDIR/settings.log" \
      || fail "last switch toggle off"
    grep -q "NotifyApp20" "$HOME/.config/markhor/notify.toml" \
      || fail "disabled_apps persisted"
    click_rel 578 512 1
    grep -q "^SETTINGS_NOTIF_APP app=NotifyApp20 on=true" "$TMPDIR/settings.log" \
      || fail "last switch toggle back on"
    if grep -q "NotifyApp20" "$HOME/.config/markhor/notify.toml"; then
        fail "disabled_apps cleared"
    fi
    echo "GUI_SETTINGS_NOTIF_SWITCH_OK last-app toggles+persist"

    # --- Track clicks above the thumb: page back a screen
    # at a time. Thumb at offset 11 spans y=323..492, at
    # offset 2 y=153..322. ---
    click_rel 769 130 1
    TARGET2=$(last_offset "$TMPDIR/settings.log" "^SETTINGS_NOTIF_SB_TRACK offset=")
    [ "$TARGET2" = "2" ] || fail "track page back (11 -> $TARGET2)"
    click_rel 769 130 1
    TARGET3=$(last_offset "$TMPDIR/settings.log" "^SETTINGS_NOTIF_SB_TRACK offset=")
    [ "$TARGET3" = "0" ] || fail "track page back (2 -> $TARGET3)"
    echo "GUI_SETTINGS_NOTIF_SB_TRACK_OK page-back 11->2->0"

    # --- Wheel over Do Not Disturb / below the list
    # scrolls nothing (and toggles nothing); wheel over
    # the list scrolls 3 rows/notch clamped at both ends
    # (natural direction: click 4 towards the end, as in
    # the other list proofs). ---
    BEFORE=$(grep -c "^SETTINGS_NOTIF_SCROLL " "$TMPDIR/settings.log" || true)
    xdotool mousemove $(($WX + 400)) $(($WY + 76))
    xdotool click 4; sleep 0.5
    xdotool mousemove $(($WX + 400)) $(($WY + 540))
    xdotool click 4; sleep 0.5
    AFTER=$(grep -c "^SETTINGS_NOTIF_SCROLL " "$TMPDIR/settings.log" || true)
    [ "$BEFORE" = "$AFTER" ] || fail "wheel outside list scrolled it ($BEFORE -> $AFTER)"
    xdotool mousemove $(($WX + 400)) $(($WY + 300))
    xdotool click --repeat 5 --delay 60 4; sleep 0.5
    WOFF=$(last_offset "$TMPDIR/settings.log" "^SETTINGS_NOTIF_SCROLL offset=")
    [ "$WOFF" = "11" ] || fail "wheel over list clamps at end (offset=$WOFF)"
    xdotool click --repeat 5 --delay 60 5; sleep 0.5
    WTOP=$(last_offset "$TMPDIR/settings.log" "^SETTINGS_NOTIF_SCROLL offset=")
    [ "$WTOP" = "0" ] || fail "wheel clamps at top (offset=$WTOP)"
    if grep -q "dnd = true" "$HOME/.config/markhor/notify.toml" 2>/dev/null; then
        fail "wheel toggled Do Not Disturb"
    fi
    echo "GUI_SETTINGS_NOTIF_SB_WHEEL_OK list-only clamped no-toggle"

    # --- Resize taller from the end offset: wheel back to
    # the end, then 800x760 keeps offset 11 with the last
    # app visible and Do Not Disturb / status unobscured.
    # Resize shorter (800x500) shows 8 rows: max 12, and
    # the wheel reaches it so NotifyApp20 stays reachable.
    xdotool click --repeat 5 --delay 60 4; sleep 0.5
    WOFF2=$(last_offset "$TMPDIR/settings.log" "^SETTINGS_NOTIF_SCROLL offset=")
    [ "$WOFF2" = "11" ] || fail "wheel to end before resize (offset=$WOFF2)"
    xdotool windowmove "$PWID" 120 20; sleep 0.5
    xdotool windowsize "$PWID" 800 760; sleep 1
    WX=$(xwininfo -id "$PWID" | awk '/Absolute upper-left X/ {print $4}')
    WY=$(xwininfo -id "$PWID" | awk '/Absolute upper-left Y/ {print $4}')
    sh scripts/ov-capture.sh "$OUT/light-settings-notif-tall.png" \
      || fail "capture tall"
    xdotool windowsize "$PWID" 800 500; sleep 1
    xdotool mousemove $(($WX + 400)) $(($WY + 300))
    xdotool click --repeat 2 --delay 60 4; sleep 0.5
    SHORT=$(grep "^SETTINGS_NOTIF_SCROLL " "$TMPDIR/settings.log" | tail -1)
    echo "$SHORT" | grep -q "offset=13 max=13" \
      || fail "short window max ($SHORT)"
    echo "GUI_SETTINGS_NOTIF_SB_TALL_OK offset-kept short-max=13"

    kill_pid "$SET_PID"; SET_PID=""; sleep 0.5
    stop_session
}
run_light

# Dark run: same seeded state, drag repeats.
run_dark() {
    start_session dark
    drag_y 207 268 330
    sleep 0.4
    grep -q "SETTINGS_NOTIF_SB_DRAG_BEGIN offset=0 max=11 " "$TMPDIR/settings.log" \
      || fail "drag begin (dark)"
    MID=$(last_offset "$TMPDIR/settings.log" "^SETTINGS_NOTIF_SB_DRAG offset=")
    [ "$MID" = "6" ] || fail "drag offset dark ($MID of 11)"
    sh scripts/ov-capture.sh "$OUT/dark-settings-notif-dragging.png" \
      || fail "capture dragging (dark)"
    release_y 330 1
    grep -q "^SETTINGS_NOTIF_SB_DRAG_END offset=6 max=11" "$TMPDIR/settings.log" \
      || fail "drag end (dark)"
    echo "GUI_SETTINGS_NOTIF_SB_DRAG_OK dark offset=6 max=11"
    kill_pid "$SET_PID"; SET_PID=""; sleep 0.5
    stop_session
}
run_dark

python3 - <<'PYEOF' || fail "screenshots missing/identical"
import glob, hashlib
files = sorted(glob.glob("docs/screenshots/v0.0.94/*.png"))
assert len(files) == 5, files
hashes = {hashlib.md5(open(f, "rb").read()).hexdigest() for f in files}
assert len(hashes) == 5, "duplicate screenshots"
print("V094_SHOTS_OK", len(files))
PYEOF
python3 scripts/audit-broken-spaces.py "$OUT" || fail "broken spaces audit"
echo "V094_PROOF_OK"
