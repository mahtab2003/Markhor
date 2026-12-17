#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# v073-proof.sh — v0.0.73 proof: Contacts list scrollbar.
#
# Audit: the Contacts sidebar list offset was wheel-only
# (ButtonPress detail 4/5, +-3 rows, clamped only at the
# top — wheeling down ran past the end into a blank list,
# and the sidebar boundary was a literal 292) with no
# painted thumb, no thumb drag and no track click.
# v0.0.73 paints the thumb (scrollbar_visibility token),
# shared appkit scrollbar math in row units, one
# list_scrollbar geometry helper for paint + hit-test,
# press-on-thumb drag (grab offset preserved, no jump),
# track click pages/jumps per scrollbar_click checked
# before contact row hits, wheel clamped at both ends.
#
# Deterministic gate: GUI under Xvfb, fixture of 28
# contacts, 980x620 window (sidebar 292, list top 110,
# 8 rows visible at 52 px pitch, max offset 20 rows,
# track 110..568, thumb h=130), xdotool real
# press-move-release drags: drag to ~half, plain thumb
# click (no jump), motion after release (no scroll),
# track clicks page back and on, wheel clamps at both
# ends. Dark run repeats the drag. Captures
# docs/screenshots/v0.0.73/ (light + dark). PID-scoped
# cleanup.
set -e
cd "$(dirname "$0")/.."
export PATH="$HOME/.cargo/bin:$PWD/target/apt-tools/root/usr/bin:$PATH"
export CARGO_BUILD_JOBS=2 LIBRARY_PATH="$PWD/tools/lib"
export TMPDIR="$PWD/target/tmp-build"; mkdir -p "$TMPDIR"
cargo build 2>/dev/null
cargo build --examples 2>/dev/null
export PATH="$PWD/target/debug:$PATH"
OUT=docs/screenshots/v0.0.73
mkdir -p "$OUT"; rm -f "$OUT"/*.png "$OUT"/exclusions.json
. "$(dirname "$0")/proof-common.sh"
export HOME="$PWD/target/v073-home-$RUN_ID"
export TMPDIR="$PWD/target/v073-tmp-$RUN_ID"
rm -rf "$HOME" "$TMPDIR"
mkdir -p "$HOME/.config/markhor" "$HOME/Desktop" "$HOME/Documents" \
  "$HOME/Downloads" "$HOME/Pictures" "$HOME/Music" \
  "$HOME/.local/share/markhor" "$TMPDIR"
printf 'comp_mode = "on"\n' > "$HOME/.config/markhor/wm.toml"
export XDG_RUNTIME_DIR="$TMPDIR/run"; mkdir -p "$XDG_RUNTIME_DIR"; chmod 700 "$XDG_RUNTIME_DIR"
export SDL_AUDIODRIVER=dummy
# Fixture: 28 contacts, no groups, first-name sort reads
# Contact 01 .. Contact 28.
python3 - <<'PYEOF'
import json, os
items = [{
    "id": "c%02d" % i, "first": "Contact", "last": "%02d" % i,
    "name": "Contact %02d" % i,
    "phones": ["+1 555 01%02d" % i], "emails": [],
    "phone": "+1 555 01%02d" % i, "email": "",
    "address": "", "birthday": "", "org": "Fixture Org %02d" % i,
    "notes": "",
} for i in range(1, 29)]
path = os.path.join(os.environ["HOME"],
                    ".local/share/markhor/contacts.json")
with open(path, "w") as f:
    json.dump({"contacts": items, "groups": [], "sort": "first"}, f)
PYEOF
fail() {
    echo "V073_FAIL: $1"
    tail -20 "$TMPDIR/session.log" 2>/dev/null || true
    tail -30 "$TMPDIR/contacts.log" 2>/dev/null || true
    exit 1
}
kill_pid() { [ -n "${1:-}" ] && kill "$1" 2>/dev/null || true; }
stop_session() {
    if [ -n "${SES_PID:-}" ]; then
        for c in $(pgrep -P "$SES_PID" 2>/dev/null || true); do kill_pid "$c"; done
        kill_pid "$SES_PID"; SES_PID=""
    fi
    kill_pid "${CON_PID:-}"; CON_PID=""
    sleep 1
}
cleanup() {
    stop_session
    kill_pid "${_XV:-}"; kill_pid "${DBUS_PID:-}"
    if [ -z "${V073_KEEP:-}" ]; then
        rm -rf "$LOCKDIR" "$HOME" "$TMPDIR" 2>/dev/null || true
    else
        echo "V073_KEEP tmp=$TMPDIR home=$HOME"
        rm -rf "$LOCKDIR" 2>/dev/null || true
    fi
}
trap cleanup EXIT

Xvfb $DISP -screen 0 1280x800x24 >/dev/null 2>&1 &
_XV=$!; sleep 1; export DISPLAY=$DISP
eval "$(dbus-daemon --session --fork --print-address=1 --print-pid=1 | awk 'NR==1{print "DBUS_SESSION_BUS_ADDRESS="$1} NR==2{print "DBUS_PID="$1}')"
export DBUS_SESSION_BUS_ADDRESS

start_contacts() {
    : > "$TMPDIR/contacts.log"
    MARKHOR_CONTACTS_GEOMETRY=110,60,980,620 markhor-contacts >"$TMPDIR/contacts.log" 2>&1 &
    CON_PID=$!
    sleep 3
    grep -q "CONTACTS_READY count=28 groups=0" "$TMPDIR/contacts.log" \
      || fail "contacts did not start with fixture"
    PWID=$(xdotool search --class Markhor-contacts | head -1)
    [ -n "$PWID" ] || PWID=$(xdotool search --class markhor-contacts | head -1)
    [ -n "$PWID" ] || PWID=$(xdotool search --name Contacts | head -1)
    [ -n "$PWID" ] || fail "contacts window not found"
    WX=$(xwininfo -id "$PWID" | awk '/Absolute upper-left X/ {print $4}')
    WY=$(xwininfo -id "$PWID" | awk '/Absolute upper-left Y/ {print $4}')
    echo "CONTACTS_WINDOW x=$WX y=$WY"
}
# Client coords (980x620): sidebar list scrollbar track
# x=282..288 (centre 285), track y=110 h=458; 28 contacts,
# 8 visible, max offset 20, thumb h=130, centre y=175 at
# offset 0; half travel (+164) ends y=339 at offset 10.
click_rel() { xdotool mousemove $(($WX + $1)) $(($WY + $2)) click 1; sleep "${3:-1}"; }
drag_y() {
    xdotool mousemove $(($WX + 285)) $(($WY + $1)) mousedown 1; sleep 0.5
    shift
    for _y in "$@"; do
        xdotool mousemove $(($WX + 285)) $(($WY + _y)); sleep 0.4
    done
}
release_y() { xdotool mousemove $(($WX + 285)) $(($WY + $1)) mouseup 1; sleep "${2:-1}"; }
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
    start_contacts
}

run_light() {
    start_session light

    # --- Drag thumb to ~half. ---
    drag_y 175 230 285 339
    sleep 0.4
    grep -q "CONTACTS_SB_DRAG_BEGIN offset=0 max=20 " "$TMPDIR/contacts.log" \
      || fail "drag begin at 0 (no jump on grab)"
    STEPS=$(grep -c "^CONTACTS_SB_DRAG offset=" "$TMPDIR/contacts.log")
    [ "$STEPS" -ge 2 ] || fail "drag steps ($STEPS)"
    MID=$(last_offset "$TMPDIR/contacts.log" "^CONTACTS_SB_DRAG offset=")
    [ "$MID" -ge 9 ] && [ "$MID" -le 10 ] || fail "half offset ($MID of 20)"
    sh scripts/ov-capture.sh "$OUT/light-contacts-dragging.png" || fail "capture dragging"
    release_y 339 1
    grep -q "^CONTACTS_SB_DRAG_END offset=$MID max=20" "$TMPDIR/contacts.log" \
      || fail "drag end at $MID"
    echo "GUI_CONTACTS_SB_DRAG_OK steps=$STEPS offset=$MID max=20"

    # --- Plain click on the thumb: no jump. Motion after
    # release: no scroll (drag really ended). ---
    click_rel 285 339 1
    ENDS=$(grep -c "^CONTACTS_SB_DRAG_END offset=$MID " "$TMPDIR/contacts.log")
    [ "$ENDS" -eq 2 ] || fail "plain click no jump (ends=$ENDS)"
    BEFORE=$(grep -c "^CONTACTS_SB_DRAG offset=" "$TMPDIR/contacts.log")
    xdotool mousemove $(($WX + 285)) $(($WY + 150)); sleep 0.6
    xdotool mousemove $(($WX + 500)) $(($WY + 200)); sleep 0.6
    AFTER=$(grep -c "^CONTACTS_SB_DRAG offset=" "$TMPDIR/contacts.log")
    [ "$BEFORE" = "$AFTER" ] || fail "scroll after release ($BEFORE -> $AFTER)"
    echo "GUI_CONTACTS_SB_CLICK_OK no-jump release-ends-drag"

    # --- Track click above the thumb: page back one
    # viewport of rows. Then below: page on again. ---
    click_rel 285 120 1
    TARGET=$(last_offset "$TMPDIR/contacts.log" "^CONTACTS_SB_TRACK offset=")
    [ -n "$TARGET" ] && [ "$TARGET" -lt "$MID" ] || fail "track page back ($MID -> $TARGET)"
    sh scripts/ov-capture.sh "$OUT/light-contacts-paged-back.png" || fail "capture paged back"
    echo "GUI_CONTACTS_SB_TRACK_OK page-back $MID->$TARGET"
    click_rel 285 540 1
    TARGET2=$(last_offset "$TMPDIR/contacts.log" "^CONTACTS_SB_TRACK offset=")
    [ -n "$TARGET2" ] && [ "$TARGET2" -gt "$TARGET" ] || fail "track page on ($TARGET -> $TARGET2)"
    echo "GUI_CONTACTS_SB_TRACK_OK page-on $TARGET->$TARGET2"

    # --- Wheel clamps at both ends (was clamped only at
    # the top, offset ran past the end). ---
    xdotool mousemove $(($WX + 150)) $(($WY + 300))
    i=0; while [ "$i" -lt 10 ]; do xdotool click 5; sleep 0.15; i=$((i + 1)); done
    sleep 0.5
    WEND=$(last_offset "$TMPDIR/contacts.log" "^CONTACTS_SCROLL offset=")
    [ "$WEND" = "20" ] || fail "wheel clamps at end (offset=$WEND)"
    OVER=$(grep "^CONTACTS_SCROLL offset=" "$TMPDIR/contacts.log" \
      | sed -n 's/.*offset=\([0-9]*\).*/\1/p' | sort -n | tail -1)
    [ "$OVER" -le 20 ] || fail "wheel offset past end ($OVER)"
    i=0; while [ "$i" -lt 10 ]; do xdotool click 4; sleep 0.15; i=$((i + 1)); done
    sleep 0.5
    WTOP=$(last_offset "$TMPDIR/contacts.log" "^CONTACTS_SCROLL offset=")
    [ "$WTOP" = "0" ] || fail "wheel clamps at top (offset=$WTOP)"
    echo "GUI_CONTACTS_SB_WHEEL_CLAMP_OK end=20 top=0"

    kill_pid "$CON_PID"; CON_PID=""; sleep 0.5
    stop_session
}
run_light

run_dark() {
    start_session dark
    drag_y 175 257 339
    sleep 0.4
    grep -q "CONTACTS_SB_DRAG_BEGIN offset=0 max=20 " "$TMPDIR/contacts.log" \
      || fail "drag begin (dark)"
    MID=$(last_offset "$TMPDIR/contacts.log" "^CONTACTS_SB_DRAG offset=")
    [ "$MID" -ge 9 ] && [ "$MID" -le 10 ] || fail "half offset dark ($MID of 20)"
    sh scripts/ov-capture.sh "$OUT/dark-contacts-dragging.png" || fail "capture dragging (dark)"
    release_y 339 1
    grep -q "^CONTACTS_SB_DRAG_END offset=$MID max=20" "$TMPDIR/contacts.log" \
      || fail "drag end (dark)"
    echo "GUI_CONTACTS_SB_DRAG_OK dark offset=$MID max=20"
    kill_pid "$CON_PID"; CON_PID=""; sleep 0.5
    stop_session
}
run_dark

python3 - <<'PYEOF' || fail "screenshots missing/identical"
import glob, hashlib
files = sorted(glob.glob("docs/screenshots/v0.0.73/*.png"))
assert len(files) == 3, files
hashes = {hashlib.md5(open(f, "rb").read()).hexdigest() for f in files}
assert len(hashes) == 3, "duplicate screenshots"
print("V073_SHOTS_OK", len(files))
PYEOF
python3 scripts/audit-broken-spaces.py "$OUT" || fail "broken spaces audit"
echo "V073_PROOF_OK"
