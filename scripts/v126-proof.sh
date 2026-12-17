#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# v126-proof.sh — v0.0.126 proof: Calculator
# status line and memory label never run past
# their bounds on a long memory value.
#
# Audit: the non-convert status line ("Memory
# <value>" after M+/M-) painted unbounded via
# draw_text at (16, h - 24), so a long memory
# value ran past the window edge at narrow
# widths (the convert branch already boxed the
# same line); the "M = <value>" display label at
# (272, 24) painted unbounded too and ran out of
# the display surface across the history column.
# v0.0.126 measures both and ellipsises via
# draw_text_box: the status into the width
# between the spacing_lg margins, the label into
# the width left inside the display after the
# spacing_md inset; lines that fit paint
# unchanged, ink at the same origins.
#
# Deterministic gate: GUI under Xvfb, seeded
# scratch HOME with a 61-digit memory value in
# calculator.toml (the file the app itself
# writes), no network: type 1, real M+ click on
# the logged CALC_MEM_ROW centre; at 360 wide
# the 68-char status ellipsises inside the
# window, at the default 700 wide it fits
# unchanged, the 65-char memory label ellipsises
# inside the display at both widths, light +
# dark captures docs/screenshots/v0.0.126/;
# geometry checked arithmetically from the
# CALC_STATUS / CALC_MEM_LABEL logs.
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
OUT=docs/screenshots/v0.0.126
mkdir -p "$OUT"; rm -f "$OUT"/*.png "$OUT"/exclusions.json
. "$(dirname "$0")/proof-common.sh"
export HOME="$PWD/target/v126-home-$RUN_ID"
export TMPDIR="$PWD/target/v126-tmp-$RUN_ID"
rm -rf "$HOME" "$TMPDIR"
mkdir -p "$HOME/.config/markhor" "$HOME/.cache/markhor" "$HOME/Desktop" \
  "$HOME/Documents" "$HOME/Downloads" "$HOME/Pictures" "$HOME/Music" \
  "$HOME/.local/share/markhor" "$TMPDIR"
printf 'comp_mode = "on"\n' > "$HOME/.config/markhor/wm.toml"
export XDG_RUNTIME_DIR="$TMPDIR/run"; mkdir -p "$XDG_RUNTIME_DIR"; chmod 700 "$XDG_RUNTIME_DIR"
export SDL_AUDIODRIVER=dummy

fail() {
    echo "V126_FAIL: $1"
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
    if [ -z "${V126_KEEP:-}" ]; then
        rm -rf "$LOCKDIR" "$HOME" "$TMPDIR" 2>/dev/null || true
    else
        echo "V126_KEEP tmp=$TMPDIR home=$HOME"
        rm -rf "$LOCKDIR" 2>/dev/null || true
    fi
}
trap cleanup EXIT

# Seed: 61-digit memory value (fmt prints all 61
# digits), so "Memory <value>" is 68 chars and
# "M = <value>" is 65 chars.
printf 'memory = 1.2345678901234568e60\n' \
  > "$HOME/.config/markhor/calculator.toml"
echo "V126_SEED_OK memory=1.2345678901234568e60"

Xvfb $DISP -screen 0 1280x800x24 >/dev/null 2>&1 &
_XV=$!; sleep 1; export DISPLAY=$DISP
eval "$(dbus-daemon --session --fork --print-address=1 --print-pid=1 | awk 'NR==1{print "DBUS_SESSION_BUS_ADDRESS="$1} NR==2{print "DBUS_PID="$1}')"
export DBUS_SESSION_BUS_ADDRESS

check_lines() { # $1 mode-tag, $2 width (360|700)
    python3 - "$TMPDIR/calc.log" "$2" <<'PYEOF' || fail "status/label geometry ($1 $2)"
import re, sys
def rows(tag):
    out = []
    for l in open(sys.argv[1]):
        if l.startswith(tag + " "):
            out.append(dict((k, int(v)) for k, v in
                            re.findall(r"(\w+)=(-?\d+)", l)))
    return out
w = int(sys.argv[2])
st = rows("CALC_STATUS")
assert st, "no CALC_STATUS line"
m = st[-1]
assert m["x"] == 16 and m["w"] == w, m
# Box ends spacing_lg=16 before the right edge.
assert m["max_w"] == w - 32, m
assert m["x"] + m["max_w"] == w - 16, m
assert m["chars"] == 68, m
if w == 360:
    assert m["line_w"] > m["max_w"], m
else:
    assert m["line_w"] <= m["max_w"], m
print("GUI_CALC_STATUS_OK w=%d line_w=%d max_w=%d x=16 chars=%d"
      % (w, m["line_w"], m["max_w"], m["chars"]))
lb = rows("CALC_MEM_LABEL")
assert lb, "no CALC_MEM_LABEL line"
m = lb[-1]
assert m["x"] == 272 and m["w"] == w, m
# Display surface 16..336, spacing_md=12 inset.
assert m["max_w"] == 52, m
assert m["x"] + m["max_w"] == 324, m
assert m["chars"] == 65, m
assert m["line_w"] > m["max_w"], m
print("GUI_CALC_MEM_LABEL_OK w=%d line_w=%d max_w=%d x=272 chars=%d"
      % (w, m["line_w"], m["max_w"], m["chars"]))
PYEOF
}

run_mode() { # $1 mode, $2 shot (or -), $3 width (360|700), $4 win-x
    printf 'mode = "%s"\n' "$1" > "$HOME/.config/markhor/theme.toml"
    # Re-seed: M+ persists the (unchanged at this
    # magnitude) memory back to the same file.
    printf 'memory = 1.2345678901234568e60\n' \
      > "$HOME/.config/markhor/calculator.toml"
    : > "$TMPDIR/session.log"
    markhor-session >"$TMPDIR/session.log" 2>&1 &
    SES_PID=$!
    sleep 5
    grep -q "SESSION_STARTED" "$TMPDIR/session.log" || fail "session did not start ($1)"
    : > "$TMPDIR/calc.log"
    MARKHOR_CALCULATOR_GEOMETRY=$4,90,$3,560 \
      markhor-calculator >"$TMPDIR/calc.log" 2>&1 &
    CA_PID=$!
    i=0
    while [ $i -lt 30 ]; do
        grep -q "CALCULATOR_READY" "$TMPDIR/calc.log" && break
        sleep 1; i=$((i + 1))
    done
    grep -q "CALCULATOR_READY" "$TMPDIR/calc.log" \
      || fail "calculator did not start ($1 $3)"
    i=0
    while [ $i -lt 30 ]; do
        grep -q "^CALC_MEM_ROW " "$TMPDIR/calc.log" && break
        sleep 1; i=$((i + 1))
    done
    grep -q "^CALC_MEM_ROW " "$TMPDIR/calc.log" \
      || fail "memory row geometry not logged ($1 $3)"
    CWID=$(xdotool search --class markhor-calculator | head -1)
    [ -n "$CWID" ] || CWID=$(xdotool search --name "Calculator" | head -1)
    [ -n "$CWID" ] || fail "calculator window not found ($1 $3)"
    WX=$(xwininfo -id "$CWID" | awk '/Absolute upper-left X/ {print $4}')
    WY=$(xwininfo -id "$CWID" | awk '/Absolute upper-left Y/ {print $4}')
    echo "CALC_WINDOW x=$WX y=$WY w=$3 $(grep '^CALC_MEM_ROW ' "$TMPDIR/calc.log" | tail -1)"
    sleep 1
    # Type 1 into the display, then a real M+ click
    # on the logged centre (row y=114, centre 127):
    # status becomes "Memory <61 digits>".
    xdotool mousemove $(($WX + 100)) $(($WY + 60)) click 1; sleep 0.5
    xdotool type --delay 40 "1"; sleep 0.5
    CX=$(grep '^CALC_MEM_ROW ' "$TMPDIR/calc.log" | tail -1 | \
      sed -n "s/.* mplus=\([0-9]*\),\([0-9]*\).*/\1 \2/p" | \
      awk '{print $1 + int($2 / 2)}')
    [ -n "$CX" ] || fail "no mplus geometry ($1 $3)"
    xdotool mousemove $(($WX + $CX)) $(($WY + 127)) click 1; sleep 1
    grep -q "^CALCULATOR_MEMORY op=m+ " "$TMPDIR/calc.log" \
      || fail "M+ did not store ($1 $3)"
    i=0
    while [ $i -lt 30 ]; do
        grep -q "^CALC_STATUS " "$TMPDIR/calc.log" && break
        sleep 1; i=$((i + 1))
    done
    sleep 1
    check_lines "$1" "$3"
    if [ "$2" != "-" ]; then
        sh scripts/ov-capture.sh "$OUT/$2" || fail "capture ($1 $3)"
    fi
    kill_pid "$CA_PID"; CA_PID=""; sleep 0.5
    stop_session
}

run_mode light "light-calculator-status.png" 360 140
run_mode light "-" 700 140
run_mode dark "dark-calculator-status.png" 360 140
run_mode dark "-" 700 140

python3 - <<'PYEOF' || fail "screenshots missing/identical"
import glob, hashlib
files = sorted(glob.glob("docs/screenshots/v0.0.126/*.png"))
assert len(files) == 2, files
hashes = {hashlib.md5(open(f, "rb").read()).hexdigest() for f in files}
assert len(hashes) == 2, "duplicate screenshots"
print("V126_SHOTS_OK", len(files))
PYEOF
python3 scripts/audit-broken-spaces.py "$OUT" || fail "broken spaces audit"
echo "V126_PROOF_OK"
