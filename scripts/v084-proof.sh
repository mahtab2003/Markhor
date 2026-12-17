#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# v084-proof.sh — v0.0.84 proof: Calculator history
# column scrollbar.
#
# Audit: history (cap 50, persisted) was painted
# newest-first from y=48 at a 24 px pitch, capped at the
# newest 18 rows in the default 700x560 window — every
# older row's click-to-recall / context menu was
# unreachable (no offset, no wheel, no thumb). v0.0.84
# scrolls the column in row units: painted thumb
# (scrollbar_visibility token), shared appkit scrollbar
# math, one hist_scrollbar geometry helper for paint +
# hit-test, press-on-thumb drag (grab offset preserved,
# no jump), track click pages/jumps per scrollbar_click
# checked before row hits, wheel over the column only,
# clamped at both ends. A new entry resets the offset
# to the top (newest first); rows keep absolute history
# indices so recall/menu stay exact at any offset.
#
# Deterministic gate: GUI under Xvfb. History is seeded
# through the app's own persisted state file
# (~/.config/markhor/calculator.toml, the file the app
# loads at start): 50 entries "1+0 = 1" .. "50+0 = 50",
# oldest first, exactly as save() writes them. 700x560
# window, 18 visible rows, max offset 32, page = 18
# rows, track x=686..692 y=48 h=432, thumb h=155
# (432*18/50), travel 277, thumb centre y=125 at
# offset 0, y=263 at offset 16, y=402 at 32. xdotool
# real press-move-release drags: drag thumb centre to
# ~half travel (offset 16, rows 34..17 shown), plain
# thumb click (no jump), motion after release (no
# scroll), track click below pages to the end (32,
# rows 18..1 — row 1 previously unreachable), recall
# the oldest row, its context menu, track click above
# pages back one screen (14), drag back to the top (0),
# wheel over the pad/display scrolls nothing, wheel
# over the column scrolls 3 rows/notch clamped at both
# ends, resize at the end cannot strand the offset,
# drag to the end then Clear History + 20 fresh entries
# typed for real proves the offset cannot strand past
# the new max. (Wheel direction: scroll_direction
# defaults to natural, so button 4 scrolls on and
# button 5 back — the same scroll_factor formula the
# Store uses.) Dark run reseeds 50 entries and repeats
# the half drag. Captures docs/screenshots/v0.0.84/
# (light + dark). PID-scoped cleanup.
set -e
cd "$(dirname "$0")/.."
export PATH="$HOME/.cargo/bin:$PWD/target/apt-tools/root/usr/bin:$PATH"
export LD_LIBRARY_PATH="$PWD/target/apt-tools/root/usr/lib/x86_64-linux-gnu${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}"
export CARGO_BUILD_JOBS=2 LIBRARY_PATH="$PWD/tools/lib"
export TMPDIR="$PWD/target/tmp-build"; mkdir -p "$TMPDIR"
cargo build 2>/dev/null
cargo build --examples 2>/dev/null
export PATH="$PWD/target/debug:$PATH"
OUT=docs/screenshots/v0.0.84
mkdir -p "$OUT"; rm -f "$OUT"/*.png "$OUT"/exclusions.json
. "$(dirname "$0")/proof-common.sh"
export HOME="$PWD/target/v084-home-$RUN_ID"
export TMPDIR="$PWD/target/v084-tmp-$RUN_ID"
rm -rf "$HOME" "$TMPDIR"
mkdir -p "$HOME/.config/markhor" "$HOME/Desktop" "$HOME/Documents" \
  "$HOME/Downloads" "$HOME/Pictures" "$HOME/Music" "$TMPDIR"
printf 'comp_mode = "on"\n' > "$HOME/.config/markhor/wm.toml"
export XDG_RUNTIME_DIR="$TMPDIR/run"; mkdir -p "$XDG_RUNTIME_DIR"; chmod 700 "$XDG_RUNTIME_DIR"
export SDL_AUDIODRIVER=dummy

fail() {
    echo "V084_FAIL: $1"
    tail -20 "$TMPDIR/session.log" 2>/dev/null || true
    tail -30 "$TMPDIR/calc.log" 2>/dev/null || true
    exit 1
}
kill_pid() { [ -n "${1:-}" ] && kill "$1" 2>/dev/null || true; }
stop_session() {
    if [ -n "${SES_PID:-}" ]; then
        for c in $(pgrep -P "$SES_PID" 2>/dev/null || true); do kill_pid "$c"; done
        kill_pid "$SES_PID"; SES_PID=""
    fi
    kill_pid "${CA_PID:-}"; CA_PID=""
    sleep 1
}
cleanup() {
    stop_session
    kill_pid "${_XV:-}"; kill_pid "${DBUS_PID:-}"
    if [ -z "${V084_KEEP:-}" ]; then
        rm -rf "$LOCKDIR" "$HOME" "$TMPDIR" 2>/dev/null || true
    else
        echo "V084_KEEP tmp=$TMPDIR home=$HOME"
        rm -rf "$LOCKDIR" 2>/dev/null || true
    fi
}
trap cleanup EXIT

Xvfb $DISP -screen 0 1280x800x24 >/dev/null 2>&1 &
_XV=$!; sleep 1; export DISPLAY=$DISP
eval "$(dbus-daemon --session --fork --print-address=1 --print-pid=1 | awk 'NR==1{print "DBUS_SESSION_BUS_ADDRESS="$1} NR==2{print "DBUS_PID="$1}')"
export DBUS_SESSION_BUS_ADDRESS

# Client coords (700x560): history track x=686..692
# (centre 689), track y=48 h=432, thumb h=155, centre
# y=125 (offset 0) / 263 (16) / 402 (32); oldest row at
# the end is the bottom row y=456..480; Clear History
# button at (356,496) h=26.
seed_history() {
    python3 - <<'PYEOF'
import os
home = os.environ["HOME"]
rows = ", ".join('"%d+0 = %d"' % (i, i) for i in range(1, 51))
path = os.path.join(home, ".config/markhor/calculator.toml")
open(path, "w").write("history = [%s]\n" % rows)
PYEOF
}
start_calc() {
    seed_history
    : > "$TMPDIR/calc.log"
    MARKHOR_CALCULATOR_GEOMETRY=160,90,700,560 markhor-calculator >"$TMPDIR/calc.log" 2>&1 &
    CA_PID=$!
    i=0
    while [ $i -lt 30 ]; do
        grep -q "CALCULATOR_READY" "$TMPDIR/calc.log" && break
        sleep 1; i=$((i + 1))
    done
    grep -q "CALCULATOR_READY" "$TMPDIR/calc.log" \
      || fail "calculator did not start"
    CWID=$(xdotool search --class markhor-calculator | head -1)
    [ -n "$CWID" ] || CWID=$(xdotool search --name "Calculator" | head -1)
    [ -n "$CWID" ] || fail "calculator window not found"
    WX=$(xwininfo -id "$CWID" | awk '/Absolute upper-left X/ {print $4}')
    WY=$(xwininfo -id "$CWID" | awk '/Absolute upper-left Y/ {print $4}')
    echo "CALC_WINDOW x=$WX y=$WY history=50 max=32 thumb_h=155"
    sleep 1
}
click_rel() { xdotool mousemove $(($WX + $1)) $(($WY + $2)) click 1; sleep "${3:-1}"; }
drag_y() {
    xdotool mousemove $(($WX + 689)) $(($WY + $1)) mousedown 1; sleep 0.5
    shift
    for _y in "$@"; do
        xdotool mousemove $(($WX + 689)) $(($WY + _y)); sleep 0.4
    done
}
release_y() { xdotool mousemove $(($WX + 689)) $(($WY + $1)) mouseup 1; sleep "${2:-1}"; }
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
    start_calc
}

run_light() {
    start_session light

    # --- Drag thumb to ~half travel (offset 16). ---
    drag_y 125 190 263
    sleep 0.4
    grep -q "CALC_HIST_SB_DRAG_BEGIN offset=0 max=32 " "$TMPDIR/calc.log" \
      || fail "drag begin at 0 (no jump on grab)"
    STEPS=$(grep -c "^CALC_HIST_SB_DRAG offset=" "$TMPDIR/calc.log")
    [ "$STEPS" -ge 2 ] || fail "drag steps ($STEPS)"
    MID=$(last_offset "$TMPDIR/calc.log" "^CALC_HIST_SB_DRAG offset=")
    [ "$MID" = "16" ] || fail "half offset ($MID of 32)"
    sh scripts/ov-capture.sh "$OUT/light-calculator-history-dragging.png" || fail "capture dragging"
    release_y 263 1
    grep -q "^CALC_HIST_SB_DRAG_END offset=16 max=32" "$TMPDIR/calc.log" \
      || fail "drag end at 16"
    echo "GUI_CALC_HIST_SB_DRAG_OK steps=$STEPS offset=16 max=32"

    # --- Plain click on the thumb: no jump. Motion after
    # release: no scroll (drag really ended). Thumb at
    # offset 16 spans y=186..341, centre 263. ---
    click_rel 689 263 1
    ENDS=$(grep -c "^CALC_HIST_SB_DRAG_END offset=16 " "$TMPDIR/calc.log")
    [ "$ENDS" -eq 2 ] || fail "plain click no jump (ends=$ENDS)"
    BEFORE=$(grep -c "^CALC_HIST_SB_DRAG offset=" "$TMPDIR/calc.log")
    xdotool mousemove $(($WX + 689)) $(($WY + 150)); sleep 0.6
    xdotool mousemove $(($WX + 450)) $(($WY + 300)); sleep 0.6
    AFTER=$(grep -c "^CALC_HIST_SB_DRAG offset=" "$TMPDIR/calc.log")
    [ "$BEFORE" = "$AFTER" ] || fail "scroll after release ($BEFORE -> $AFTER)"
    echo "GUI_CALC_HIST_SB_CLICK_OK no-jump release-ends-drag"

    # --- Track click below the thumb: page on one screen
    # (18 rows, clamped to the end 32; row 1, previously
    # unreachable, is shown). Recall it, open its context
    # menu, then track click above pages back. ---
    click_rel 689 470 1
    TARGET=$(last_offset "$TMPDIR/calc.log" "^CALC_HIST_SB_TRACK offset=")
    [ "$TARGET" = "32" ] || fail "track page to end (16 -> $TARGET)"
    sh scripts/ov-capture.sh "$OUT/light-calculator-history-end.png" || fail "capture end"
    echo "GUI_CALC_HIST_SB_TRACK_OK page-to-end 16->32"
    click_rel 450 468 1
    grep -q "^CALCULATOR_HIST_RECALL idx=0 value=1+0 = 1" "$TMPDIR/calc.log" \
      || fail "recall oldest row"
    echo "GUI_CALC_HIST_RECALL_OK idx=0 oldest-row"
    xdotool mousemove $(($WX + 450)) $(($WY + 468)) click 3; sleep 1
    grep -q "^CALCULATOR_MENU kind=history idx=0" "$TMPDIR/calc.log" \
      || fail "context menu oldest row"
    xdotool key Escape; sleep 0.5
    echo "GUI_CALC_HIST_MENU_OK idx=0"
    click_rel 689 56 1
    TARGET2=$(last_offset "$TMPDIR/calc.log" "^CALC_HIST_SB_TRACK offset=")
    [ "$TARGET2" = "14" ] || fail "track page back (32 -> $TARGET2)"
    sh scripts/ov-capture.sh "$OUT/light-calculator-history-paged-back.png" || fail "capture paged back"
    echo "GUI_CALC_HIST_SB_TRACK_OK page-back 32->14"

    # --- Drag back to the top: offset 0 (thumb at offset
    # 14 spans y=169..324, centre 246). ---
    drag_y 246 180 125
    sleep 0.4
    grep -q "CALC_HIST_SB_DRAG_BEGIN offset=14 max=32 " "$TMPDIR/calc.log" \
      || fail "drag begin at 14"
    TOPOFF=$(last_offset "$TMPDIR/calc.log" "^CALC_HIST_SB_DRAG offset=")
    [ "$TOPOFF" = "0" ] || fail "drag to top (offset=$TOPOFF)"
    release_y 125 1
    echo "GUI_CALC_HIST_SB_TOP_OK offset=0"

    # --- Wheel over the pad/display scrolls nothing;
    # wheel over the column scrolls 3 rows/notch clamped
    # at both ends. ---
    BEFORE=$(grep -c "^CALC_HIST_SB_SCROLL " "$TMPDIR/calc.log" || true)
    xdotool mousemove $(($WX + 100)) $(($WY + 300))
    xdotool click --repeat 5 --delay 60 4; sleep 0.5
    xdotool mousemove $(($WX + 100)) $(($WY + 60))
    xdotool click --repeat 5 --delay 60 4; sleep 0.5
    AFTER=$(grep -c "^CALC_HIST_SB_SCROLL " "$TMPDIR/calc.log" || true)
    [ "$BEFORE" = "$AFTER" ] || fail "wheel over pad/display scrolled history ($BEFORE -> $AFTER)"
    xdotool mousemove $(($WX + 450)) $(($WY + 200))
    xdotool click --repeat 15 --delay 60 4; sleep 0.5
    WOFF=$(last_offset "$TMPDIR/calc.log" "^CALC_HIST_SB_SCROLL offset=")
    [ "$WOFF" = "32" ] || fail "wheel over column clamps at end (offset=$WOFF)"
    xdotool click --repeat 15 --delay 60 5; sleep 0.5
    WTOP=$(last_offset "$TMPDIR/calc.log" "^CALC_HIST_SB_SCROLL offset=")
    [ "$WTOP" = "0" ] || fail "wheel clamps at top (offset=$WTOP)"
    echo "GUI_CALC_HIST_SB_WHEEL_OK column-only clamped"

    # --- Resize at the end cannot strand the offset:
    # drag to 32, grow the window, a plain thumb click
    # still begins at 32 (max unchanged), shrink back. ---
    drag_y 125 263 402
    sleep 0.4
    ENDOFF=$(last_offset "$TMPDIR/calc.log" "^CALC_HIST_SB_DRAG offset=")
    [ "$ENDOFF" = "32" ] || fail "drag to end before resize (offset=$ENDOFF)"
    release_y 402 1
    xdotool windowsize "$CWID" 760 640; sleep 1
    click_rel 749 402 1
    grep -q "CALC_HIST_SB_DRAG_BEGIN offset=32 max=32 " "$TMPDIR/calc.log" \
      || fail "offset stranded after resize grow"
    xdotool windowsize "$CWID" 700 560; sleep 1
    WH=$(xwininfo -id "$CWID" | awk '/Height:/ {print $2}')
    echo "GUI_CALC_HIST_SB_RESIZE_OK offset=32 max=32 no-strand h=$WH"

    # --- Clear cannot strand the offset: Clear History
    # at offset 32, then 20 fresh entries typed for real
    # (max 2); a plain thumb click then begins at
    # offset 0, not 32. ---
    click_rel 400 $((WH - 51)) 1
    grep -q "action=hist:clear" "$TMPDIR/calc.log" || fail "clear did not fire"
    click_rel 100 60 0.5
    i=1
    while [ $i -le 20 ]; do
        xdotool type --delay 25 "$i+0="
        sleep 0.15
        i=$((i + 1))
    done
    sleep 0.5
    grep -q "^CALCULATOR_EVAL expr=20+0 = 20" "$TMPDIR/calc.log" \
      || fail "fresh entries did not type to 20"
    click_rel 689 242 1
    grep -q "CALC_HIST_SB_DRAG_BEGIN offset=0 max=2 " "$TMPDIR/calc.log" \
      || fail "offset stranded after clear"
    echo "GUI_CALC_HIST_SB_CLEAR_OK offset=0 max=2 no-strand"

    kill_pid "$CA_PID"; CA_PID=""; sleep 0.5
    stop_session
}
run_light

run_dark() {
    start_session dark
    drag_y 125 190 263
    sleep 0.4
    grep -q "CALC_HIST_SB_DRAG_BEGIN offset=0 max=32 " "$TMPDIR/calc.log" \
      || fail "drag begin (dark)"
    MID=$(last_offset "$TMPDIR/calc.log" "^CALC_HIST_SB_DRAG offset=")
    [ "$MID" = "16" ] || fail "half offset dark ($MID of 32)"
    sh scripts/ov-capture.sh "$OUT/dark-calculator-history-dragging.png" || fail "capture dragging (dark)"
    release_y 263 1
    grep -q "^CALC_HIST_SB_DRAG_END offset=16 max=32" "$TMPDIR/calc.log" \
      || fail "drag end (dark)"
    echo "GUI_CALC_HIST_SB_DRAG_OK dark offset=16 max=32"
    kill_pid "$CA_PID"; CA_PID=""; sleep 0.5
    stop_session
}
run_dark

python3 - <<'PYEOF' || fail "screenshots missing/identical"
import glob, hashlib
files = sorted(glob.glob("docs/screenshots/v0.0.84/*.png"))
assert len(files) == 4, files
hashes = {hashlib.md5(open(f, "rb").read()).hexdigest() for f in files}
assert len(hashes) == 4, "duplicate screenshots"
print("V084_SHOTS_OK", len(files))
PYEOF
python3 scripts/audit-broken-spaces.py "$OUT" || fail "broken spaces audit"
echo "V084_PROOF_OK"
