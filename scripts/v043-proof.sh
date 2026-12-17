#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# v043-proof.sh — v0.0.43 proof: retained-scene migration,
# ecosystem tranche 1: markhor-calculator (backdrop/display/
# per-key/scientific/history/status nodes), markhor-clock
# (backdrop/tabs/hero analog+text/per-city text+analog/
# form, alarms rows+form, stopwatch/timer display+
# controls), markhor-notes (backdrop/sidebar/editor/status/
# dialog overlay). MARKHOR_SCENE_STATS segment assertions:
#  - calculator typing repaints the display node only;
#    equals adds history; hover repaints one key; AC on an
#    empty expression is 0/0.
#  - clock per-second tick repaints hero + city analog
#    nodes only (never the full window); re-clicking the
#    active tab is 0/0; stopwatch sub-second ticks repaint
#    the display node only.
#  - notes typing repaints editor + status only and the
#    typed text really lands in the note file on disk;
#    selection repaints sidebar + editor (+status);
#    re-clicking the editor at the same spot is 0/0.
# Captures docs/screenshots/v0.0.43/ (light + dark).
# Cleanup is PID-scoped only (no name-based pkill).
set -e
cd "$(dirname "$0")/.."
export PATH="$HOME/.cargo/bin:$PATH"
export CARGO_BUILD_JOBS=2 LIBRARY_PATH="$PWD/tools/lib"
export TMPDIR="$PWD/target/tmp-build"; mkdir -p "$TMPDIR"
cargo build 2>/dev/null
export PATH="$PWD/target/debug:$PATH"
OUT=docs/screenshots/v0.0.43
mkdir -p "$OUT"; rm -f "$OUT"/*.png
. "$(dirname "$0")/proof-common.sh"
fail() {
    echo "V043_FAIL: $1"
    tail -20 "$TMPDIR/calc.log" 2>/dev/null || true
    tail -20 "$TMPDIR/clock.log" 2>/dev/null || true
    tail -20 "$TMPDIR/notes.log" 2>/dev/null || true
    exit 1
}
W=1920; H=1080
export HOME="$PWD/target/v043-home-$RUN_ID"
export TMPDIR="$PWD/target/v043-tmp-$RUN_ID"
rm -rf "$HOME" "$TMPDIR"
mkdir -p "$HOME/.config/markhor" "$HOME/.local/share/markhor/notes" "$TMPDIR"
printf 'Alpha note\nFirst seeded note body for the scene proof.\n' \
  > "$HOME/.local/share/markhor/notes/alpha.md"
printf 'Beta note\nSecond seeded note body.\n' \
  > "$HOME/.local/share/markhor/notes/beta.md"
printf 'mode = "light"\n' > "$HOME/.config/markhor/theme.toml"
export MARKHOR_SCENE_STATS="$TMPDIR/scene.log"
: > "$MARKHOR_SCENE_STATS"
export XDG_RUNTIME_DIR="$TMPDIR/run"; mkdir -p "$XDG_RUNTIME_DIR"; chmod 700 "$XDG_RUNTIME_DIR"
kill_pid() { [ -n "${1:-}" ] && kill "$1" 2>/dev/null || true; }
cleanup() {
    kill_pid "${CALC_PID:-}"; kill_pid "${CLOCK_PID:-}"; kill_pid "${NOTES_PID:-}"
    kill_pid "${_XV:-}"
    if [ -z "${V043_KEEP:-}" ]; then
        rm -rf "$LOCKDIR" "$HOME" "$TMPDIR" 2>/dev/null || true
    else
        echo "V043_KEEP tmp=$TMPDIR home=$HOME"
        rm -rf "$LOCKDIR" 2>/dev/null || true
    fi
}
trap cleanup EXIT
# Captures crop to the app window: standalone Xvfb has a
# pure-black root, which is not part of the app surface.
cap() { scrot -a "$2" -o "$OUT/$1.png" || fail "capture $1"; echo "CAP_OK $1"; }
CALC_GEO=200,120,700,560
CLOCK_GEO=160,90,720,560
NOTES_GEO=120,70,980,600
mark() { wc -l < "$MARKHOR_SCENE_STATS" 2>/dev/null || echo 0; }
seg_check() {
    python3 - "$MARKHOR_SCENE_STATS" "$1" "$2" "$3" "$4" "$5" "$6" <<'PYEOF' || fail "scene segment $2"
import sys
path, start, label, pid = sys.argv[1], int(sys.argv[2]), sys.argv[3], sys.argv[4]
lo, hi, expr = int(sys.argv[5]), int(sys.argv[6]), sys.argv[7]
frames = []
for i, line in enumerate(open(path)):
    if i < start:
        continue
    p = line.split()
    if len(p) != 6 or (pid != "0" and p[1] != pid):
        continue
    painted, total = p[5].split("/")
    if lo <= int(total) <= hi:
        frames.append((int(p[3]), int(p[4]), int(painted), int(total)))
print(f"SEG {label} frames={len(frames)} presented={sum(f[1] for f in frames)} "
      f"painted={sum(f[2] for f in frames)} detail={frames}")
assert frames, f"{label}: no scene frames pid={pid} total in [{lo},{hi}]"
assert eval(expr), f"{label}: {expr} over {frames}"
print(f"SEG_OK {label}")
PYEOF
}
focus_win() {
    _wid=$(xdotool search --onlyvisible --name "$1" | head -1)
    [ -n "$_wid" ] || fail "window $1 not found"
    xdotool windowfocus --sync "$_wid" 2>/dev/null || true
    sleep 0.3
}
Xvfb $DISP -screen 0 ${W}x${H}x24 >/dev/null 2>&1 &
_XV=$!; sleep 1; export DISPLAY=$DISP
xdotool mousemove 10 10

# --- Calculator (light): typing, equals, hover, unchanged.
MARKHOR_CALCULATOR_GEOMETRY="200,120,700,560" markhor-calculator >"$TMPDIR/calc.log" 2>&1 &
CALC_PID=$!
sleep 2
grep -q CALCULATOR_READY "$TMPDIR/calc.log" || fail "calculator did not start"
focus_win "Calculator"
cap light-calc $CALC_GEO
M=$(mark)
xdotool type "7+8"; sleep 1
seg_check "$M" calc-typing "$CALC_PID" 20 60 \
  "any(f[2] == 1 and 0 < f[1] <= 60000 for f in frames) and all(f[2] <= 1 for f in frames)"
M=$(mark)
xdotool key Return; sleep 1
seg_check "$M" calc-equals "$CALC_PID" 20 60 \
  "any(1 <= f[2] <= 3 and 0 < f[1] < 700*560//2 for f in frames) and all(f[2] <= 3 for f in frames)"
grep -q "7+8 = 15" "$HOME/.config/markhor/calculator.toml" \
  || fail "calculator history not persisted"
cap light-calc-result $CALC_GEO
# Hover the 7 key (rel 16..76, 256..304): one key node.
M=$(mark)
xdotool mousemove 246 400; sleep 1
seg_check "$M" calc-key-hover "$CALC_PID" 20 60 \
  "any(f[2] == 1 and 0 < f[1] <= 8192 for f in frames) and all(f[2] <= 1 for f in frames)"
xdotool mousemove 10 10; sleep 0.5
focus_win "Calculator"
xdotool key Escape; sleep 0.5
M=$(mark)
xdotool key Escape; sleep 1
seg_check "$M" calc-unchanged "$CALC_PID" 20 60 \
  "any(f[2] == 0 and f[1] == 0 for f in frames) and all(f[2] == 0 for f in frames)"
kill_pid "$CALC_PID"; sleep 0.5; CALC_PID=""

# --- Clock (light): per-second tick, unchanged, stopwatch.
MARKHOR_CLOCK_GEOMETRY="160,90,720,560" markhor-clock >"$TMPDIR/clock.log" 2>&1 &
CLOCK_PID=$!
sleep 2
focus_win "Clock"
cap light-clock $CLOCK_GEO
M=$(mark)
sleep 2.5
seg_check "$M" clock-tick "$CLOCK_PID" 10 20 \
  "any(4 <= f[2] <= 11 and 0 < f[1] < 720*560//2 for f in frames) and all(f[1] < 720*560 for f in frames)"
# Re-select the active World Clock tab (Ctrl+1): the
# activation frame is unchanged, 0/0 (a tick may interleave).
xdotool mousemove 10 10; sleep 0.5
focus_win "Clock"
M=$(mark)
xdotool key ctrl+1; sleep 1
seg_check "$M" clock-unchanged "$CLOCK_PID" 10 20 \
  "any(f[2] == 0 and f[1] == 0 for f in frames)"
# Stopwatch: tab at rel x 272..390, Start rel 24..134 y220.
xdotool mousemove 491 120 click 1; sleep 1
xdotool mousemove 239 334 click 1; sleep 0.5
M=$(mark)
sleep 1.5
seg_check "$M" clock-stopwatch-tick "$CLOCK_PID" 3 10 \
  "any(f[2] == 1 and 0 < f[1] <= 720*162 for f in frames) and all(f[2] <= 1 for f in frames)"
cap light-clock-stopwatch $CLOCK_GEO
kill_pid "$CLOCK_PID"; sleep 0.5; CLOCK_PID=""

# --- Notes (light): typing, persistence, selection, unchanged.
MARKHOR_NOTES_GEOMETRY="120,70,980,600" markhor-notes >"$TMPDIR/notes.log" 2>&1 &
NOTES_PID=$!
sleep 2
grep -q NOTES_READY "$TMPDIR/notes.log" || fail "notes did not start"
focus_win "Notes"
cap light-notes $NOTES_GEO
# Click into the editor (rel ~500,150) then type.
xdotool mousemove 620 220 click 1; sleep 0.5
M=$(mark)
xdotool type "Z"; sleep 0.35
seg_check "$M" notes-typing "$NOTES_PID" 4 4 \
  "any(f[2] == 2 and 0 < f[1] < 980*600 for f in frames) and all(f[2] <= 3 for f in frames)"
sleep 2
grep -rq "Z" "$HOME/.local/share/markhor/notes/"*.md \
  || fail "typed text not persisted to a note file"
cap light-notes-typed $NOTES_GEO
# Select the second note row (rel ~150,276).
M=$(mark)
xdotool mousemove 270 346 click 1; sleep 1
seg_check "$M" notes-select "$NOTES_PID" 4 4 \
  "any(2 <= f[2] <= 3 for f in frames) and all(f[1] < 980*600 for f in frames)"
cap light-notes-selected $NOTES_GEO
# Re-click the editor at the same spot twice: second is 0/0.
xdotool mousemove 620 220 click 1; sleep 0.7
M=$(mark)
xdotool click 1; sleep 1
seg_check "$M" notes-unchanged "$NOTES_PID" 4 4 \
  "any(f[2] == 0 and f[1] == 0 for f in frames)"
kill_pid "$NOTES_PID"; sleep 0.5; NOTES_PID=""

# --- Dark captures (restart each app under dark theme). ---
printf 'mode = "dark"\n' > "$HOME/.config/markhor/theme.toml"
MARKHOR_CALCULATOR_GEOMETRY="200,120,700,560" markhor-calculator >"$TMPDIR/calc.log" 2>&1 &
CALC_PID=$!; sleep 2; cap dark-calc $CALC_GEO
kill_pid "$CALC_PID"; sleep 0.5; CALC_PID=""
MARKHOR_CLOCK_GEOMETRY="160,90,720,560" markhor-clock >"$TMPDIR/clock.log" 2>&1 &
CLOCK_PID=$!; sleep 2; cap dark-clock $CLOCK_GEO
kill_pid "$CLOCK_PID"; sleep 0.5; CLOCK_PID=""
MARKHOR_NOTES_GEOMETRY="120,70,980,600" markhor-notes >"$TMPDIR/notes.log" 2>&1 &
NOTES_PID=$!; sleep 2; cap dark-notes $NOTES_GEO
kill_pid "$NOTES_PID"; sleep 0.5; NOTES_PID=""
python3 - <<'PYEOF' || fail "screenshots missing/identical"
import glob, hashlib
files = sorted(glob.glob("docs/screenshots/v0.0.43/*.png"))
assert len(files) == 10, files
hashes = {hashlib.md5(open(f, "rb").read()).hexdigest() for f in files}
assert len(hashes) == 10, "duplicate screenshots"
print("V043_SHOTS_OK", len(files))
PYEOF
echo "V043_PROOF_OK"
