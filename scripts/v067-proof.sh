#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# v067-proof.sh — v0.0.67 proof: scrollbar thumb drag in
# Notice Center.
#
# Audit: the Center painted a scrollbar thumb (v0.0.8) but
# the thumb could not be grabbed and the track did not
# respond — wheel was the only way to scroll, unlike macOS
# and unlike Files/Photos (v0.0.65) and Player (v0.0.66).
# It was the only painted-scrollbar surface left without
# scrollbar_drag/scrollbar_click wiring. v0.0.67 wires the
# shared appkit scrollbar math in row units, with one
# center_scrollbar geometry helper shared by painting and
# the press hit-test: press on the thumb starts a drag
# (grab offset preserved, no jump, plain click changes
# nothing), motion scrolls live 1:1, release ends it;
# track click pages/jumps per scrollbar_click, checked
# before the Clear All / row zones.
#
# Deterministic gate: GUI under Xvfb, history seeded with
# 30 notifications (8 visible rows, max offset 22), xdotool
# real press-move-release drags: drag to ~half, plain
# thumb click (no jump), motion after release (no scroll),
# track clicks page back and on. Dark run repeats the
# drag. Captures docs/screenshots/v0.0.67/ (light + dark).
# PID-scoped cleanup.
set -e
cd "$(dirname "$0")/.."
export PATH="$HOME/.cargo/bin:$PWD/target/apt-tools/root/usr/bin:$PATH"
export CARGO_BUILD_JOBS=2 LIBRARY_PATH="$PWD/tools/lib"
export TMPDIR="$PWD/target/tmp-build"; mkdir -p "$TMPDIR"
cargo build 2>/dev/null
cargo build --examples 2>/dev/null
export PATH="$PWD/target/debug:$PATH"
OUT=docs/screenshots/v0.0.67
mkdir -p "$OUT"; rm -f "$OUT"/*.png "$OUT"/exclusions.json
. "$(dirname "$0")/proof-common.sh"
export HOME="$PWD/target/v067-home-$RUN_ID"
export TMPDIR="$PWD/target/v067-tmp-$RUN_ID"
rm -rf "$HOME" "$TMPDIR"
mkdir -p "$HOME/.config/markhor" "$HOME/Desktop" "$HOME/Documents" \
  "$HOME/Downloads" "$HOME/Pictures" "$HOME/Music" \
  "$HOME/.local/share/markhor" "$TMPDIR"
printf 'comp_mode = "on"\n' > "$HOME/.config/markhor/wm.toml"
export XDG_RUNTIME_DIR="$TMPDIR/run"; mkdir -p "$XDG_RUNTIME_DIR"; chmod 700 "$XDG_RUNTIME_DIR"
fail() {
    echo "V067_FAIL: $1"
    tail -30 "$TMPDIR/session.log" 2>/dev/null || true
    exit 1
}
kill_pid() { [ -n "${1:-}" ] && kill "$1" 2>/dev/null || true; }
stop_session() {
    if [ -n "${SES_PID:-}" ]; then
        for c in $(pgrep -P "$SES_PID" 2>/dev/null || true); do kill_pid "$c"; done
        kill_pid "$SES_PID"; SES_PID=""
    fi
    sleep 1
}
cleanup() {
    stop_session
    kill_pid "${_XV:-}"; kill_pid "${DBUS_PID:-}"
    if [ -z "${V067_KEEP:-}" ]; then
        rm -rf "$LOCKDIR" "$HOME" "$TMPDIR" 2>/dev/null || true
    else
        echo "V067_KEEP tmp=$TMPDIR home=$HOME"
        rm -rf "$LOCKDIR" 2>/dev/null || true
    fi
}
trap cleanup EXIT

# --- Fixture: 30 notifications in history (newest last;
# the Center shows them reversed). ---
seed_history() {
python3 - "$HOME" <<'PYEOF' || fail "seed history"
import json, sys
home = sys.argv[1]
hist = [{
    "id": i, "app": "Proof",
    "summary": f"Notification {i:02d}",
    "body": f"Seeded history entry {i:02d}.",
    "icon": "dialog-information", "time": "09:41",
} for i in range(1, 31)]
with open(f"{home}/.local/share/markhor/notifications.json", "w") as f:
    json.dump(hist, f)
print("FIXTURE_HISTORY_OK notifications=30")
PYEOF
}
seed_history

Xvfb $DISP -screen 0 1280x800x24 >/dev/null 2>&1 &
_XV=$!; sleep 1; export DISPLAY=$DISP
eval "$(dbus-daemon --session --fork --print-address=1 --print-pid=1 | awk 'NR==1{print "DBUS_SESSION_BUS_ADDRESS="$1} NR==2{print "DBUS_PID="$1}')"
export DBUS_SESSION_BUS_ADDRESS

# Center geometry at 1280x800: panel x=900 y=28 w=380 h=772;
# track x rel 370..376 (centre 373, abs 1273), track y rel
# 74 h=682; 8 visible rows, max offset 22, thumb h=181,
# centre rel y=164 (abs 192) at offset 0; half travel
# (+250) ends rel y=414 (abs 442) at offset 11.
click_abs() { xdotool mousemove "$1" "$2" click 1; sleep "${3:-1}"; }
drag_y() {
    xdotool mousemove 1273 "$1" mousedown 1; sleep 0.5
    shift
    for _y in "$@"; do
        xdotool mousemove 1273 "$_y"; sleep 0.4
    done
}
release_y() { xdotool mousemove 1273 "$1" mouseup 1; sleep "${2:-1}"; }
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
    grep -q "NOTIFY_READY" "$TMPDIR/session.log" || fail "markhor-notify did not start ($1)"
    markhorctl notify center >/dev/null || fail "open center ($1)"
    sleep 1.5
}

run_light() {
    start_session light

    # --- Drag thumb to ~half. ---
    drag_y 192 280 360 442
    sleep 0.4
    grep -q "NOTIFY_SB_DRAG_BEGIN offset=0 max=22 " "$TMPDIR/session.log" \
      || fail "drag begin at 0 (no jump on grab)"
    STEPS=$(grep -c "^NOTIFY_SB_DRAG offset=" "$TMPDIR/session.log")
    [ "$STEPS" -ge 2 ] || fail "drag steps ($STEPS)"
    MID=$(last_offset "$TMPDIR/session.log" "^NOTIFY_SB_DRAG offset=")
    [ "$MID" -ge 10 ] && [ "$MID" -le 12 ] || fail "half offset ($MID of 22)"
    sh scripts/ov-capture.sh "$OUT/light-center-dragging.png" || fail "capture dragging"
    release_y 442 1
    grep -q "^NOTIFY_SB_DRAG_END offset=$MID max=22" "$TMPDIR/session.log" \
      || fail "drag end at $MID"
    echo "GUI_NOTIFY_SB_DRAG_OK steps=$STEPS offset=$MID max=22"

    # --- Plain click on the thumb: no jump. Motion after
    # release: no scroll (drag really ended). ---
    click_abs 1273 442 1
    ENDS=$(grep -c "^NOTIFY_SB_DRAG_END offset=$MID " "$TMPDIR/session.log")
    [ "$ENDS" -eq 2 ] || fail "plain click no jump (ends=$ENDS)"
    BEFORE=$(grep -c "^NOTIFY_SB_DRAG offset=" "$TMPDIR/session.log")
    xdotool mousemove 1273 200; sleep 0.6
    xdotool mousemove 1100 400; sleep 0.6
    AFTER=$(grep -c "^NOTIFY_SB_DRAG offset=" "$TMPDIR/session.log")
    [ "$BEFORE" = "$AFTER" ] || fail "scroll after release ($BEFORE -> $AFTER)"
    echo "GUI_NOTIFY_SB_CLICK_OK no-jump release-ends-drag"

    # --- Track click above the thumb: page back one
    # screen (8 rows). Then below: page on again. ---
    click_abs 1273 128 1
    TARGET=$(last_offset "$TMPDIR/session.log" "^NOTIFY_SB_TRACK offset=")
    [ -n "$TARGET" ] && [ "$TARGET" -lt "$MID" ] || fail "track page back ($MID -> $TARGET)"
    sh scripts/ov-capture.sh "$OUT/light-center-paged-back.png" || fail "capture paged back"
    echo "GUI_NOTIFY_SB_TRACK_OK page-back $MID->$TARGET"
    click_abs 1273 728 1
    TARGET2=$(last_offset "$TMPDIR/session.log" "^NOTIFY_SB_TRACK offset=")
    [ -n "$TARGET2" ] && [ "$TARGET2" -gt "$TARGET" ] || fail "track page on ($TARGET -> $TARGET2)"
    echo "GUI_NOTIFY_SB_TRACK_OK page-on $TARGET->$TARGET2"

    markhorctl notify center >/dev/null || true
    sleep 0.5
    stop_session
}
run_light

run_dark() {
    seed_history
    start_session dark
    drag_y 192 320 442
    sleep 0.4
    grep -q "NOTIFY_SB_DRAG_BEGIN offset=0 max=22 " "$TMPDIR/session.log" \
      || fail "drag begin (dark)"
    MID=$(last_offset "$TMPDIR/session.log" "^NOTIFY_SB_DRAG offset=")
    [ "$MID" -ge 10 ] && [ "$MID" -le 12 ] || fail "half offset dark ($MID of 22)"
    sh scripts/ov-capture.sh "$OUT/dark-center-dragging.png" || fail "capture dragging (dark)"
    release_y 442 1
    grep -q "^NOTIFY_SB_DRAG_END offset=$MID max=22" "$TMPDIR/session.log" \
      || fail "drag end (dark)"
    echo "GUI_NOTIFY_SB_DRAG_OK dark offset=$MID max=22"
    markhorctl notify center >/dev/null || true
    sleep 0.5
    stop_session
}
run_dark

python3 - <<'PYEOF' || fail "screenshots missing/identical"
import glob, hashlib
files = sorted(glob.glob("docs/screenshots/v0.0.67/*.png"))
assert len(files) == 3, files
hashes = {hashlib.md5(open(f, "rb").read()).hexdigest() for f in files}
assert len(hashes) == 3, "duplicate screenshots"
print("V067_SHOTS_OK", len(files))
PYEOF
python3 scripts/audit-broken-spaces.py "$OUT" || fail "broken spaces audit"
echo "V067_PROOF_OK"
