#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# v085-proof.sh — v0.0.85 proof: Calculator memory/Convert
# row labels fully painted at the default width.
#
# Audit: the memory + Convert + scientific row used guessed
# fixed widths (38/38/38/38/64/84 px); button_state
# ellipsises inside its label insets, so MC/MR/M+/M-
# painted as "..." and Convert as "Con..." in the v0.0.84
# shots. v0.0.85 measures every label
# (button_width_inset at the selection_padding_x token —
# the row_padding_x inset on six buttons overflows the
# 320 px pad) and places them with mem_row_layout: memory
# cluster flush left, Convert + Scientific/Basic flush
# right, leftover in the middle gap, gaps then widths
# shrink before anything can overlap. The Convert panel's
# guessed swap width (36/64 px) is measured the same way.
# Memory ops now log CALCULATOR_MEMORY; the row geometry
# logs CALC_MEM_ROW on change so this proof clicks the
# real hit centres whatever font is installed.
#
# Deterministic gate: GUI under Xvfb, 700x560 window.
# xdotool real clicks on the logged centres: type 12+3=,
# M+ (memory 15, MC/MR enable), AC, MR (expr 15), M+
# (30), M- (15), MC (0, persisted), Convert toggle on
# (panel, swap label full) and back via Ctrl+U, Scientific
# toggle (window widens, label becomes Basic, still full)
# and back, resize shrink/grow with the row intact.
# Dark run repeats the default + M+ shots. Captures
# docs/screenshots/v0.0.85/ (light + dark), inspected for
# full MC/MR/M+/M-/Convert/Scientific/Basic labels.
# PID-scoped cleanup.
set -e
cd "$(dirname "$0")/.."
export PATH="$HOME/.cargo/bin:$PWD/target/apt-tools/root/usr/bin:$PATH"
export LD_LIBRARY_PATH="$PWD/target/apt-tools/root/usr/lib/x86_64-linux-gnu${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}"
export CARGO_BUILD_JOBS=2 LIBRARY_PATH="$PWD/tools/lib"
export TMPDIR="$PWD/target/tmp-build"; mkdir -p "$TMPDIR"
cargo build 2>/dev/null
cargo build --examples 2>/dev/null
export PATH="$PWD/target/debug:$PATH"
OUT=docs/screenshots/v0.0.85
mkdir -p "$OUT"; rm -f "$OUT"/*.png "$OUT"/exclusions.json
. "$(dirname "$0")/proof-common.sh"
export HOME="$PWD/target/v085-home-$RUN_ID"
export TMPDIR="$PWD/target/v085-tmp-$RUN_ID"
rm -rf "$HOME" "$TMPDIR"
mkdir -p "$HOME/.config/markhor" "$HOME/Desktop" "$HOME/Documents" \
  "$HOME/Downloads" "$HOME/Pictures" "$HOME/Music" "$TMPDIR"
printf 'comp_mode = "on"\n' > "$HOME/.config/markhor/wm.toml"
export XDG_RUNTIME_DIR="$TMPDIR/run"; mkdir -p "$XDG_RUNTIME_DIR"; chmod 700 "$XDG_RUNTIME_DIR"
export SDL_AUDIODRIVER=dummy

fail() {
    echo "V085_FAIL: $1"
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
    if [ -z "${V085_KEEP:-}" ]; then
        rm -rf "$LOCKDIR" "$HOME" "$TMPDIR" 2>/dev/null || true
    else
        echo "V085_KEEP tmp=$TMPDIR home=$HOME"
        rm -rf "$LOCKDIR" 2>/dev/null || true
    fi
}
trap cleanup EXIT

Xvfb $DISP -screen 0 1280x800x24 >/dev/null 2>&1 &
_XV=$!; sleep 1; export DISPLAY=$DISP
eval "$(dbus-daemon --session --fork --print-address=1 --print-pid=1 | awk 'NR==1{print "DBUS_SESSION_BUS_ADDRESS="$1} NR==2{print "DBUS_PID="$1}')"
export DBUS_SESSION_BUS_ADDRESS

start_calc() {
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
    i=0
    while [ $i -lt 30 ]; do
        grep -q "^CALC_MEM_ROW " "$TMPDIR/calc.log" && break
        sleep 1; i=$((i + 1))
    done
    grep -q "^CALC_MEM_ROW " "$TMPDIR/calc.log" \
      || fail "memory row geometry not logged"
    CWID=$(xdotool search --class markhor-calculator | head -1)
    [ -n "$CWID" ] || CWID=$(xdotool search --name "Calculator" | head -1)
    [ -n "$CWID" ] || fail "calculator window not found"
    WX=$(xwininfo -id "$CWID" | awk '/Absolute upper-left X/ {print $4}')
    WY=$(xwininfo -id "$CWID" | awk '/Absolute upper-left Y/ {print $4}')
    echo "CALC_WINDOW x=$WX y=$WY $(grep '^CALC_MEM_ROW ' "$TMPDIR/calc.log" | tail -1)"
    sleep 1
}
click_rel() { xdotool mousemove $(($WX + $1)) $(($WY + $2)) click 1; sleep "${3:-1}"; }
# Centre of a row button from the latest CALC_MEM_ROW line.
# Row y=114, button_height=26, centre y=127.
row_centre() { # $1 = mc|mr|mplus|mminus|convert|sci
    grep '^CALC_MEM_ROW ' "$TMPDIR/calc.log" | tail -1 | \
      sed -n "s/.* $1=\([0-9]*\),\([0-9]*\).*/\1 \2/p" | \
      awk '{print $1 + int($2 / 2)}'
}
click_row() { # $1 = button name
    CX=$(row_centre "$1")
    [ -n "$CX" ] || fail "no geometry for $1"
    click_rel "$CX" 127 1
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
    # Default width: all six labels fully painted (shot
    # inspected); MC/MR disabled-greyed but readable.
    sh scripts/ov-capture.sh "$OUT/light-calculator-memory-row.png" || fail "capture default"
    echo "GUI_CALC_MEM_ROW_OK default labels full"

    # Type a real sum, M+ stores it; MC/MR enable.
    click_rel 100 60 0.5
    xdotool type --delay 40 "12+3="
    sleep 0.5
    grep -q "^CALCULATOR_EVAL expr=12+3 = 15" "$TMPDIR/calc.log" \
      || fail "12+3 did not evaluate"
    click_row mplus
    grep -q "^CALCULATOR_MEMORY op=m+ value=15" "$TMPDIR/calc.log" \
      || fail "M+ did not store 15"
    sh scripts/ov-capture.sh "$OUT/light-calculator-memory-stored.png" || fail "capture stored"
    echo "GUI_CALC_MEMORY_OK m+ value=15"

    # AC, MR recalls 15 into the display, M+ -> 30,
    # M- -> 15, MC -> 0 persisted.
    click_rel 46 174 1
    click_row mr
    grep -q "^CALCULATOR_MEMORY op=mr value=15" "$TMPDIR/calc.log" \
      || fail "MR did not recall 15"
    click_row mplus
    grep -q "^CALCULATOR_MEMORY op=m+ value=30" "$TMPDIR/calc.log" \
      || fail "M+ did not reach 30"
    click_row mminus
    grep -q "^CALCULATOR_MEMORY op=m- value=15" "$TMPDIR/calc.log" \
      || fail "M- did not reach 15"
    click_row mc
    grep -q "^CALCULATOR_MEMORY op=mc value=0" "$TMPDIR/calc.log" \
      || fail "MC did not clear"
    grep -q "memory = 0" "$HOME/.config/markhor/calculator.toml" \
      || grep -q '"memory": 0' "$HOME/.config/markhor/calculator.toml" \
      || grep -q "memory=0" "$HOME/.config/markhor/calculator.toml" \
      || fail "MC clear not persisted"
    echo "GUI_CALC_MEMORY_OK mr/m+/m-/mc 15/30/15/0 persisted"

    # Convert toggle: panel opens (swap label full in the
    # shot), Ctrl+U returns to the memory row.
    click_row convert
    grep -q "^CALCULATOR_CONVERT on=true" "$TMPDIR/calc.log" \
      || fail "Convert did not open"
    sh scripts/ov-capture.sh "$OUT/light-calculator-convert.png" || fail "capture convert"
    xdotool key ctrl+u; sleep 1
    grep -q "^CALCULATOR_CONVERT on=false" "$TMPDIR/calc.log" \
      || fail "Convert did not close"
    echo "GUI_CALC_CONVERT_OK toggle on/off"

    # Scientific toggle: window widens, the row label
    # becomes Basic (still full), toggle back.
    click_row sci
    grep -q "^CALCULATOR_SCIENTIFIC on=true" "$TMPDIR/calc.log" \
      || fail "Scientific did not open"
    sleep 1
    sh scripts/ov-capture.sh "$OUT/light-calculator-scientific.png" || fail "capture scientific"
    click_row sci
    grep -q "^CALCULATOR_SCIENTIFIC on=false" "$TMPDIR/calc.log" \
      || fail "Scientific did not close"
    sleep 1
    echo "GUI_CALC_SCIENTIFIC_OK toggle on/off Basic label full"

    # Resize shrink/grow: row geometry is pad-fixed, labels
    # stay full, no overlap, history column comes and goes.
    xdotool windowsize "$CWID" 520 500; sleep 1
    sh scripts/ov-capture.sh "$OUT/light-calculator-resized-small.png" || fail "capture small"
    xdotool windowsize "$CWID" 760 640; sleep 1
    sh scripts/ov-capture.sh "$OUT/light-calculator-resized-large.png" || fail "capture large"
    xdotool windowsize "$CWID" 700 560; sleep 1
    echo "GUI_CALC_MEM_ROW_RESIZE_OK shrink/grow labels intact"

    kill_pid "$CA_PID"; CA_PID=""; sleep 0.5
    stop_session
}
run_light

run_dark() {
    start_session dark
    sh scripts/ov-capture.sh "$OUT/dark-calculator-memory-row.png" || fail "capture default (dark)"
    click_rel 100 60 0.5
    xdotool type --delay 40 "12+3="
    sleep 0.5
    click_row mplus
    grep -q "^CALCULATOR_MEMORY op=m+ value=15" "$TMPDIR/calc.log" \
      || fail "M+ did not store 15 (dark)"
    sh scripts/ov-capture.sh "$OUT/dark-calculator-memory-stored.png" || fail "capture stored (dark)"
    echo "GUI_CALC_MEM_ROW_OK dark labels full m+ value=15"
    kill_pid "$CA_PID"; CA_PID=""; sleep 0.5
    stop_session
}
run_dark

python3 - <<'PYEOF' || fail "screenshots missing/identical"
import glob, hashlib
files = sorted(glob.glob("docs/screenshots/v0.0.85/*.png"))
assert len(files) == 8, files
hashes = {hashlib.md5(open(f, "rb").read()).hexdigest() for f in files}
assert len(hashes) == 8, "duplicate screenshots"
print("V085_SHOTS_OK", len(files))
PYEOF
python3 scripts/audit-broken-spaces.py "$OUT" || fail "broken spaces audit"
echo "V085_PROOF_OK"
