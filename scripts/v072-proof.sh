#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# v072-proof.sh — v0.0.72 proof: Reminders list scrollbar.
#
# Audit: the Reminders main list offset was wheel-only
# (ButtonPress detail 4/5, +-3 rows, clamped only at the
# top — wheeling down ran past the end into a blank list,
# and the sidebar boundary was a literal 252) with no
# painted thumb, no thumb drag and no track click.
# v0.0.72 paints the thumb (scrollbar_visibility token),
# shared appkit scrollbar math in row units, one
# list_scrollbar geometry helper for paint + hit-test,
# press-on-thumb drag (grab offset preserved, no jump),
# track click pages/jumps per scrollbar_click checked
# before reminder row hits, wheel clamped at both ends.
#
# Deterministic gate: GUI under Xvfb, fixture of 20
# reminders, 900x620 window (list top 58, 5 rows visible
# at 58 px pitch, max offset 15 rows, track 53..344,
# thumb h=72), xdotool real press-move-release drags:
# drag to ~half, plain thumb click (no jump), motion
# after release (no scroll), track clicks page back and
# on, wheel clamps at both ends. Dark run repeats the
# drag. Captures docs/screenshots/v0.0.72/ (light +
# dark). PID-scoped cleanup.
set -e
cd "$(dirname "$0")/.."
export PATH="$HOME/.cargo/bin:$PWD/target/apt-tools/root/usr/bin:$PATH"
export CARGO_BUILD_JOBS=2 LIBRARY_PATH="$PWD/tools/lib"
export TMPDIR="$PWD/target/tmp-build"; mkdir -p "$TMPDIR"
cargo build 2>/dev/null
cargo build --examples 2>/dev/null
export PATH="$PWD/target/debug:$PATH"
OUT=docs/screenshots/v0.0.72
mkdir -p "$OUT"; rm -f "$OUT"/*.png "$OUT"/exclusions.json
. "$(dirname "$0")/proof-common.sh"
export HOME="$PWD/target/v072-home-$RUN_ID"
export TMPDIR="$PWD/target/v072-tmp-$RUN_ID"
rm -rf "$HOME" "$TMPDIR"
mkdir -p "$HOME/.config/markhor" "$HOME/Desktop" "$HOME/Documents" \
  "$HOME/Downloads" "$HOME/Pictures" "$HOME/Music" \
  "$HOME/.local/share/markhor" "$TMPDIR"
printf 'comp_mode = "on"\n' > "$HOME/.config/markhor/wm.toml"
export XDG_RUNTIME_DIR="$TMPDIR/run"; mkdir -p "$XDG_RUNTIME_DIR"; chmod 700 "$XDG_RUNTIME_DIR"
export SDL_AUDIODRIVER=dummy
# Fixture: 20 reminders, no due dates (lands on All),
# title sort reads Reminder 01 .. Reminder 20.
python3 - <<'PYEOF'
import json, os
items = [{
    "id": "r%02d" % i, "title": "Reminder %02d" % i,
    "due_date": None, "due_time": None, "done": False,
    "notified": False, "list": "Reminders", "priority": 0,
    "flagged": False, "notes": "Fixture reminder %02d" % i,
    "subtasks": [], "tags": [], "repeat": None, "expanded": True,
} for i in range(1, 21)]
path = os.path.join(os.environ["HOME"],
                    ".local/share/markhor/reminders.json")
with open(path, "w") as f:
    json.dump({"lists": [{"name": "Reminders", "colour": "blue"}],
               "items": items}, f)
PYEOF
fail() {
    echo "V072_FAIL: $1"
    tail -20 "$TMPDIR/session.log" 2>/dev/null || true
    tail -30 "$TMPDIR/reminders.log" 2>/dev/null || true
    exit 1
}
kill_pid() { [ -n "${1:-}" ] && kill "$1" 2>/dev/null || true; }
stop_session() {
    if [ -n "${SES_PID:-}" ]; then
        for c in $(pgrep -P "$SES_PID" 2>/dev/null || true); do kill_pid "$c"; done
        kill_pid "$SES_PID"; SES_PID=""
    fi
    kill_pid "${REM_PID:-}"; REM_PID=""
    sleep 1
}
cleanup() {
    stop_session
    kill_pid "${_XV:-}"; kill_pid "${DBUS_PID:-}"
    if [ -z "${V072_KEEP:-}" ]; then
        rm -rf "$LOCKDIR" "$HOME" "$TMPDIR" 2>/dev/null || true
    else
        echo "V072_KEEP tmp=$TMPDIR home=$HOME"
        rm -rf "$LOCKDIR" 2>/dev/null || true
    fi
}
trap cleanup EXIT

Xvfb $DISP -screen 0 1280x800x24 >/dev/null 2>&1 &
_XV=$!; sleep 1; export DISPLAY=$DISP
eval "$(dbus-daemon --session --fork --print-address=1 --print-pid=1 | awk 'NR==1{print "DBUS_SESSION_BUS_ADDRESS="$1} NR==2{print "DBUS_PID="$1}')"
export DBUS_SESSION_BUS_ADDRESS

start_reminders() {
    : > "$TMPDIR/reminders.log"
    MARKHOR_REMINDERS_GEOMETRY=110,70,900,620 markhor-reminders >"$TMPDIR/reminders.log" 2>&1 &
    REM_PID=$!
    sleep 3
    grep -q "REMINDERS_READY items=20 lists=1" "$TMPDIR/reminders.log" \
      || fail "reminders did not start with fixture"
    PWID=$(xdotool search --class Markhor-reminders | head -1)
    [ -n "$PWID" ] || PWID=$(xdotool search --class markhor-reminders | head -1)
    [ -n "$PWID" ] || PWID=$(xdotool search --name Reminders | head -1)
    [ -n "$PWID" ] || fail "reminders window not found"
    WX=$(xwininfo -id "$PWID" | awk '/Absolute upper-left X/ {print $4}')
    WY=$(xwininfo -id "$PWID" | awk '/Absolute upper-left Y/ {print $4}')
    echo "REMINDERS_WINDOW x=$WX y=$WY"
}
# Client coords (900x620): list scrollbar track x=890..896
# (centre 893), track y=53 h=291; 20 reminders, 5 visible,
# max offset 15, thumb h=72, centre y=89 at offset 0; half
# travel (+110) ends y=199 at offset 8.
click_rel() { xdotool mousemove $(($WX + $1)) $(($WY + $2)) click 1; sleep "${3:-1}"; }
drag_y() {
    xdotool mousemove $(($WX + 893)) $(($WY + $1)) mousedown 1; sleep 0.5
    shift
    for _y in "$@"; do
        xdotool mousemove $(($WX + 893)) $(($WY + _y)); sleep 0.4
    done
}
release_y() { xdotool mousemove $(($WX + 893)) $(($WY + $1)) mouseup 1; sleep "${2:-1}"; }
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
    start_reminders
}

run_light() {
    start_session light

    # --- Drag thumb to ~half. ---
    drag_y 89 126 163 199
    sleep 0.4
    grep -q "REMINDERS_SB_DRAG_BEGIN offset=0 max=15 " "$TMPDIR/reminders.log" \
      || fail "drag begin at 0 (no jump on grab)"
    STEPS=$(grep -c "^REMINDERS_SB_DRAG offset=" "$TMPDIR/reminders.log")
    [ "$STEPS" -ge 2 ] || fail "drag steps ($STEPS)"
    MID=$(last_offset "$TMPDIR/reminders.log" "^REMINDERS_SB_DRAG offset=")
    [ "$MID" -ge 7 ] && [ "$MID" -le 8 ] || fail "half offset ($MID of 15)"
    sh scripts/ov-capture.sh "$OUT/light-reminders-dragging.png" || fail "capture dragging"
    release_y 199 1
    grep -q "^REMINDERS_SB_DRAG_END offset=$MID max=15" "$TMPDIR/reminders.log" \
      || fail "drag end at $MID"
    echo "GUI_REMINDERS_SB_DRAG_OK steps=$STEPS offset=$MID max=15"

    # --- Plain click on the thumb: no jump. Motion after
    # release: no scroll (drag really ended). ---
    click_rel 893 199 1
    ENDS=$(grep -c "^REMINDERS_SB_DRAG_END offset=$MID " "$TMPDIR/reminders.log")
    [ "$ENDS" -eq 2 ] || fail "plain click no jump (ends=$ENDS)"
    BEFORE=$(grep -c "^REMINDERS_SB_DRAG offset=" "$TMPDIR/reminders.log")
    xdotool mousemove $(($WX + 893)) $(($WY + 80)); sleep 0.6
    xdotool mousemove $(($WX + 500)) $(($WY + 200)); sleep 0.6
    AFTER=$(grep -c "^REMINDERS_SB_DRAG offset=" "$TMPDIR/reminders.log")
    [ "$BEFORE" = "$AFTER" ] || fail "scroll after release ($BEFORE -> $AFTER)"
    echo "GUI_REMINDERS_SB_CLICK_OK no-jump release-ends-drag"

    # --- Track click above the thumb: page back one
    # viewport of rows. Then below: page on again. ---
    click_rel 893 60 1
    TARGET=$(last_offset "$TMPDIR/reminders.log" "^REMINDERS_SB_TRACK offset=")
    [ -n "$TARGET" ] && [ "$TARGET" -lt "$MID" ] || fail "track page back ($MID -> $TARGET)"
    sh scripts/ov-capture.sh "$OUT/light-reminders-paged-back.png" || fail "capture paged back"
    echo "GUI_REMINDERS_SB_TRACK_OK page-back $MID->$TARGET"
    click_rel 893 330 1
    TARGET2=$(last_offset "$TMPDIR/reminders.log" "^REMINDERS_SB_TRACK offset=")
    [ -n "$TARGET2" ] && [ "$TARGET2" -gt "$TARGET" ] || fail "track page on ($TARGET -> $TARGET2)"
    echo "GUI_REMINDERS_SB_TRACK_OK page-on $TARGET->$TARGET2"

    # --- Wheel clamps at both ends (was clamped only at
    # the top, offset ran past the end). ---
    xdotool mousemove $(($WX + 400)) $(($WY + 200))
    i=0; while [ "$i" -lt 10 ]; do xdotool click 5; sleep 0.15; i=$((i + 1)); done
    sleep 0.5
    WEND=$(last_offset "$TMPDIR/reminders.log" "^REMINDERS_SCROLL offset=")
    [ "$WEND" = "15" ] || fail "wheel clamps at end (offset=$WEND)"
    OVER=$(grep "^REMINDERS_SCROLL offset=" "$TMPDIR/reminders.log" \
      | sed -n 's/.*offset=\([0-9]*\).*/\1/p' | sort -n | tail -1)
    [ "$OVER" -le 15 ] || fail "wheel offset past end ($OVER)"
    i=0; while [ "$i" -lt 10 ]; do xdotool click 4; sleep 0.15; i=$((i + 1)); done
    sleep 0.5
    WTOP=$(last_offset "$TMPDIR/reminders.log" "^REMINDERS_SCROLL offset=")
    [ "$WTOP" = "0" ] || fail "wheel clamps at top (offset=$WTOP)"
    echo "GUI_REMINDERS_SB_WHEEL_CLAMP_OK end=15 top=0"

    kill_pid "$REM_PID"; REM_PID=""; sleep 0.5
    stop_session
}
run_light

run_dark() {
    start_session dark
    drag_y 89 144 199
    sleep 0.4
    grep -q "REMINDERS_SB_DRAG_BEGIN offset=0 max=15 " "$TMPDIR/reminders.log" \
      || fail "drag begin (dark)"
    MID=$(last_offset "$TMPDIR/reminders.log" "^REMINDERS_SB_DRAG offset=")
    [ "$MID" -ge 7 ] && [ "$MID" -le 8 ] || fail "half offset dark ($MID of 15)"
    sh scripts/ov-capture.sh "$OUT/dark-reminders-dragging.png" || fail "capture dragging (dark)"
    release_y 199 1
    grep -q "^REMINDERS_SB_DRAG_END offset=$MID max=15" "$TMPDIR/reminders.log" \
      || fail "drag end (dark)"
    echo "GUI_REMINDERS_SB_DRAG_OK dark offset=$MID max=15"
    kill_pid "$REM_PID"; REM_PID=""; sleep 0.5
    stop_session
}
run_dark

python3 - <<'PYEOF' || fail "screenshots missing/identical"
import glob, hashlib
files = sorted(glob.glob("docs/screenshots/v0.0.72/*.png"))
assert len(files) == 3, files
hashes = {hashlib.md5(open(f, "rb").read()).hexdigest() for f in files}
assert len(hashes) == 3, "duplicate screenshots"
print("V072_SHOTS_OK", len(files))
PYEOF
python3 scripts/audit-broken-spaces.py "$OUT" || fail "broken spaces audit"
echo "V072_PROOF_OK"
