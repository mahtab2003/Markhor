#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# v101-proof.sh — v0.0.101 proof: markhor-store Preview
# lists every simulated change in a scrolling sheet.
#
# Audit: the Preview action took the first 4 Inst/Remv
# lines from the apt-get -s simulation and joined them
# into the one-line status, so a package with more
# dependencies previewed incompletely with no count of
# the rest; the --preview CLI printed only an Inst
# count. v0.0.101 lists every change (Inst + Remv) in
# an 8-row sheet: header count, gutter thumb per
# scrollbar_visibility, shared appkit math, thumb drag
# (grab preserved), track click per scrollbar_click
# before the page hits, wheel over the sheet only,
# clamped at both ends, Close/Escape dismiss.
#
# Deterministic gate: (1) CLI --preview
# texlive-latex-base vs an independent apt-get -s
# parse: exact lines in order, count past the old
# 4-line cap. (2) GUI under Xvfb light + dark: search
# the package (exact first row), open detail, Preview
# changes, wheel outside the sheet scrolls nothing,
# wheel over it 2 notches reaches offset 6 (captures
# docs/screenshots/v0.0.101/), thumb drag reaches max,
# track click pages back 8, wheel clamps at the top,
# Close dismisses. PID-scoped cleanup.
set -e
cd "$(dirname "$0")/.."
export PATH="$HOME/.cargo/bin:$PWD/target/apt-tools/root/usr/bin:$PATH"
export LD_LIBRARY_PATH="$PWD/target/apt-tools/root/usr/lib/x86_64-linux-gnu${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}"
export CARGO_BUILD_JOBS=2 LIBRARY_PATH="$PWD/tools/lib"
export TMPDIR="$PWD/target/tmp-build"; mkdir -p "$TMPDIR"
cargo build 2>/dev/null
cargo build --examples 2>/dev/null
export PATH="$PWD/target/debug:$PATH"
OUT=docs/screenshots/v0.0.101
mkdir -p "$OUT"; rm -f "$OUT"/*.png "$OUT"/exclusions.json
. "$(dirname "$0")/proof-common.sh"
export HOME="$PWD/target/v101-home-$RUN_ID"
export TMPDIR="$PWD/target/v101-tmp-$RUN_ID"
rm -rf "$HOME" "$TMPDIR"
mkdir -p "$HOME/.config/markhor" "$HOME/Desktop" "$HOME/Documents" \
  "$HOME/Downloads" "$HOME/Pictures" "$HOME/Music" \
  "$HOME/.local/share/markhor" "$TMPDIR"
printf 'comp_mode = "on"\n' > "$HOME/.config/markhor/wm.toml"
export XDG_RUNTIME_DIR="$TMPDIR/run"; mkdir -p "$XDG_RUNTIME_DIR"; chmod 700 "$XDG_RUNTIME_DIR"
export SDL_AUDIODRIVER=dummy
fail() {
    echo "V101_FAIL: $1"
    tail -20 "$TMPDIR/session.log" 2>/dev/null || true
    tail -30 "$TMPDIR/store.log" 2>/dev/null || true
    exit 1
}
kill_pid() { [ -n "${1:-}" ] && kill "$1" 2>/dev/null || true; }
stop_session() {
    if [ -n "${SES_PID:-}" ]; then
        for c in $(pgrep -P "$SES_PID" 2>/dev/null || true); do kill_pid "$c"; done
        kill_pid "$SES_PID"; SES_PID=""
    fi
    kill_pid "${ST_PID:-}"; ST_PID=""
    sleep 1
}
cleanup() {
    stop_session
    kill_pid "${_XV:-}"; kill_pid "${DBUS_PID:-}"
    if [ -z "${V101_KEEP:-}" ]; then
        rm -rf "$LOCKDIR" "$HOME" "$TMPDIR" 2>/dev/null || true
    else
        echo "V101_KEEP tmp=$TMPDIR home=$HOME"
        rm -rf "$LOCKDIR" 2>/dev/null || true
    fi
}
trap cleanup EXIT

# --- (1) CLI vs independent simulation parse. ---
markhor-store --preview texlive-latex-base > "$TMPDIR/cli-preview.txt" \
  || fail "markhor-store --preview exited nonzero"
python3 - "$TMPDIR/cli-preview.txt" <<'PYEOF' || fail "CLI preview != independent apt-get -s parse"
import subprocess, sys
sim = subprocess.run(["apt-get", "-s", "install", "texlive-latex-base"],
                     capture_output=True, text=True)
expected = [l for l in (sim.stdout + sim.stderr).splitlines()
            if l.startswith("Inst ") or l.startswith("Remv ")]
assert len(expected) > 12, f"proof package must exceed old cap well: {len(expected)}"
lines = open(sys.argv[1]).read().splitlines()
assert lines[-1] == f"STORE_PREVIEW_OK changes={len(expected)}", lines[-1]
assert lines[:-1] == expected, (lines[:3], expected[:3], lines[-3:], expected[-3:])
print(f"CLI_STORE_PREVIEW_OK changes={len(expected)} "
      f"fifth={expected[4].split()[1]} last={expected[-1].split()[1]}")
PYEOF
CLI_CHANGES=$(sed -n 's/^STORE_PREVIEW_OK changes=\([0-9]*\)$/\1/p' "$TMPDIR/cli-preview.txt")
[ -n "$CLI_CHANGES" ] && [ "$CLI_CHANGES" -gt 12 ] \
  || fail "CLI changes not past old cap ($CLI_CHANGES)"
MAX=$((CLI_CHANGES - 8))

# --- (2) GUI light + dark. ---
Xvfb $DISP -screen 0 1280x800x24 >/dev/null 2>&1 &
_XV=$!; sleep 1; export DISPLAY=$DISP
eval "$(dbus-daemon --session --fork --print-address=1 --print-pid=1 | awk 'NR==1{print "DBUS_SESSION_BUS_ADDRESS="$1} NR==2{print "DBUS_PID="$1}')"
export DBUS_SESSION_BUS_ADDRESS

# Sheet client coords (980x620, sidebar 200): panel
# x=220 y=358 w=740 h=228, rows y=398 pitch 22 (8
# visible), gutter track x=946 y=398 h=176, Close
# centre (900,378), Preview button centre (591,136).
click_rel() { xdotool mousemove $(($WX + $1)) $(($WY + $2)) click 1; sleep "${3:-1}"; }
last_offset() {
    grep "$2" "$1" | tail -1 | sed -n 's/.*offset=\([0-9]*\).*/\1/p'
}

run_mode() { # $1 mode
    printf 'mode = "%s"\n' "$1" > "$HOME/.config/markhor/theme.toml"
    : > "$TMPDIR/session.log"
    markhor-session >"$TMPDIR/session.log" 2>&1 &
    SES_PID=$!
    sleep 5
    grep -q "SESSION_STARTED" "$TMPDIR/session.log" || fail "session did not start ($1)"
    attempt=0
    while :; do
        attempt=$((attempt + 1))
        : > "$TMPDIR/store.log"
        MARKHOR_STORE_GEOMETRY=110,70,980,620 markhor-store >"$TMPDIR/store.log" 2>&1 &
        ST_PID=$!
        i=0
        while [ $i -lt 60 ]; do
            grep -q "STORE_READY" "$TMPDIR/store.log" && break
            sleep 1; i=$((i + 1))
        done
        grep -q "STORE_READY" "$TMPDIR/store.log" \
          || fail "store catalogue did not load ($1)"
        grep -q "STORE_READY packages=0 " "$TMPDIR/store.log" || break
        [ "$attempt" -lt 3 ] || fail "store catalogue empty after 3 launches ($1)"
        echo "STORE_EMPTY_CATALOGUE retry=$attempt mode=$1"
        kill_pid "$ST_PID"; ST_PID=""; sleep 2
    done
    SWID=$(xdotool search --class markhor-store | head -1)
    [ -n "$SWID" ] || SWID=$(xdotool search --name "Markhor Store" | head -1)
    [ -n "$SWID" ] || fail "store window not found ($1)"
    WX=$(xwininfo -id "$SWID" | awk '/Absolute upper-left X/ {print $4}')
    WY=$(xwininfo -id "$SWID" | awk '/Absolute upper-left Y/ {print $4}')
    sleep 1
    # Search the proof package; exact name is row 1.
    xdotool mousemove $((WX + 340)) $((WY + 28)) click 1; sleep 1
    xdotool type --delay 30 "texlive-latex-base"; sleep 1
    grep -q "^STORE_SEARCH query=texlive-latex-base count=" "$TMPDIR/store.log" \
      || fail "search did not land ($1): $(grep '^STORE_SEARCH ' "$TMPDIR/store.log" | tail -1)"
    click_rel 400 81 1.5
    grep -q "^STORE_DETAIL pkg=texlive-latex-base$" "$TMPDIR/store.log" \
      || fail "detail did not open ($1)"
    click_rel 591 136 1
    i=0
    while [ $i -lt 30 ]; do
        grep -q "^STORE_PREVIEW pkg=texlive-latex-base " "$TMPDIR/store.log" && break
        sleep 1; i=$((i + 1))
    done
    grep -q "^STORE_PREVIEW pkg=texlive-latex-base changes=$CLI_CHANGES max=$MAX$" \
      "$TMPDIR/store.log" \
      || fail "preview sheet count ($1): $(grep '^STORE_PREVIEW ' "$TMPDIR/store.log" | tail -1)"
    echo "GUI_STORE_PREVIEW_OK mode=$1 changes=$CLI_CHANGES max=$MAX"
    # Wheel outside the sheet scrolls nothing.
    xdotool mousemove $((WX + 400)) $((WY + 250))
    xdotool click 4; sleep 0.5
    N=$(grep -c "^STORE_PREVIEW_SCROLL " "$TMPDIR/store.log" || true)
    [ "$N" = "0" ] || fail "wheel outside sheet scrolled ($N, $1)"
    # Wheel over the sheet: 3 rows/notch to offset 6.
    xdotool mousemove $((WX + 500)) $((WY + 480))
    xdotool click --repeat 2 --delay 60 4; sleep 0.8
    WOFF=$(last_offset "$TMPDIR/store.log" "^STORE_PREVIEW_SCROLL offset=")
    [ "$WOFF" = "6" ] || fail "wheel to offset 6 (offset=$WOFF, $1)"
    sh scripts/ov-capture.sh "$OUT/$1-store-preview.png" \
      || fail "capture ($1)"
    echo "GUI_STORE_PREVIEW_WHEEL_OK $1 offset=6 max=$MAX"
    # Drag the thumb to the bottom: offset reaches max.
    THUMB_Y=$(python3 -c "
max_off = $MAX
thumb_h = max(28, 176 * 8 // (max_off + 8))
print(398 + (176 - thumb_h) * 6 // max_off + 10)")
    xdotool mousemove $((WX + 949)) $((WY + THUMB_Y)) mousedown 1; sleep 0.5
    grep -q "STORE_PREVIEW_SB_DRAG_BEGIN offset=6 max=$MAX " \
      "$TMPDIR/store.log" || fail "drag begin at 6, no jump ($1)"
    xdotool mousemove $((WX + 949)) $((WY + 580)); sleep 0.4
    xdotool mouseup 1; sleep 0.8
    grep -q "^STORE_PREVIEW_SB_DRAG_END offset=$MAX max=$MAX" \
      "$TMPDIR/store.log" || fail "drag end at max ($MAX, $1)"
    echo "GUI_STORE_PREVIEW_SB_DRAG_OK $1 offset=max=$MAX"
    # Track click above the thumb pages back 8 rows;
    # wheel up then clamps at the top.
    click_rel 949 405 1
    TOFF=$(last_offset "$TMPDIR/store.log" "^STORE_PREVIEW_SB_TRACK offset=")
    [ "$TOFF" = "$((MAX - 8))" ] \
      || fail "track page back ($MAX -> $TOFF, $1)"
    xdotool mousemove $((WX + 500)) $((WY + 480))
    xdotool click --repeat 5 --delay 60 5; sleep 0.8
    WTOP=$(last_offset "$TMPDIR/store.log" "^STORE_PREVIEW_SCROLL offset=")
    [ "$WTOP" = "0" ] || fail "wheel clamps at top (offset=$WTOP, $1)"
    echo "GUI_STORE_PREVIEW_TRACK_OK $1 page-back clamped-top"
    # Close dismisses the sheet.
    click_rel 900 378 1
    grep -q "^STORE_PREVIEW_CLOSE$" "$TMPDIR/store.log" \
      || fail "close did not dismiss ($1)"
    kill_pid "$ST_PID"; ST_PID=""; sleep 0.5
    stop_session
}
run_mode light
run_mode dark

python3 - <<'PYEOF' || fail "screenshots missing/identical"
import glob, hashlib
files = sorted(glob.glob("docs/screenshots/v0.0.101/*.png"))
assert len(files) == 2, files
hashes = {hashlib.md5(open(f, "rb").read()).hexdigest() for f in files}
assert len(hashes) == 2, "duplicate screenshots"
print("V101_SHOTS_OK", len(files))
PYEOF
python3 scripts/audit-broken-spaces.py "$OUT" || fail "broken spaces audit"
echo "V101_PROOF_OK"
