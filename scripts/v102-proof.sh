#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# v102-proof.sh — v0.0.102 proof: Files Get Info
# (multi) Selected list scrolls to every name.
#
# Audit: draw_info_multi painted the first 6 selected
# names plus "and N more", so names past the 6th were
# unreachable in that window (Copy Paths still copied
# every path). v0.0.102 lists every selected name in
# the same 6-row viewport, scrolling in row units:
# gutter thumb per scrollbar_visibility, shared
# appkit math, thumb drag (grab preserved), track
# click per scrollbar_click before the button hits,
# wheel over the list only, clamped at both ends,
# reset when Get Info (multi) opens.
#
# Deterministic gate: GUI under Xvfb, seeded scratch
# HOME with 11 files sel01.txt..sel10.txt +
# zqxwlast.txt (sorts 11th, index 10 — past the old
# 6-row cap). Select All, Get Info (Ctrl+I):
# wheel outside the list scrolls nothing, wheel over
# the list 1 notch reaches offset 3, thumb drag
# reaches max 5 with zqxwlast.txt painted as the
# bottom row (light + dark captures
# docs/screenshots/v0.0.102/), Copy Paths still
# copies all 11 paths, track click pages back to the
# top, wheel clamps at both ends.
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
OUT=docs/screenshots/v0.0.102
mkdir -p "$OUT"; rm -f "$OUT"/*.png "$OUT"/exclusions.json
. "$(dirname "$0")/proof-common.sh"
export HOME="$PWD/target/v102-home-$RUN_ID"
export TMPDIR="$PWD/target/v102-tmp-$RUN_ID"
rm -rf "$HOME" "$TMPDIR"
mkdir -p "$HOME/.config/markhor" "$HOME/Desktop" "$HOME/Documents" \
  "$HOME/Downloads" "$HOME/Pictures" "$HOME/Music" \
  "$HOME/.local/share/markhor" "$HOME/work" "$TMPDIR"
printf 'comp_mode = "on"\n' > "$HOME/.config/markhor/wm.toml"
python3 - "$HOME" <<'PYEOF'
import os, sys
home = sys.argv[1]
names = ["sel%02d.txt" % (i + 1) for i in range(10)] + ["zqxwlast.txt"]
for name in names:
    open(os.path.join(home, "work", name), "w").write("selected proof\n")
print("V102_SEED_OK files=11 target=zqxwlast.txt index=10")
PYEOF
export XDG_RUNTIME_DIR="$TMPDIR/run"; mkdir -p "$XDG_RUNTIME_DIR"; chmod 700 "$XDG_RUNTIME_DIR"
export SDL_AUDIODRIVER=dummy
fail() {
    echo "V102_FAIL: $1"
    tail -20 "$TMPDIR/session.log" 2>/dev/null || true
    tail -30 "$TMPDIR/files.log" 2>/dev/null || true
    exit 1
}
kill_pid() { [ -n "${1:-}" ] && kill "$1" 2>/dev/null || true; }
stop_session() {
    if [ -n "${SES_PID:-}" ]; then
        for c in $(pgrep -P "$SES_PID" 2>/dev/null || true); do kill_pid "$c"; done
        kill_pid "$SES_PID"; SES_PID=""
    fi
    kill_pid "${FIL_PID:-}"; FIL_PID=""
    sleep 1
}
cleanup() {
    stop_session
    kill_pid "${_XV:-}"; kill_pid "${DBUS_PID:-}"
    if [ -z "${V102_KEEP:-}" ]; then
        rm -rf "$LOCKDIR" "$HOME" "$TMPDIR" 2>/dev/null || true
    else
        echo "V102_KEEP tmp=$TMPDIR home=$HOME"
        rm -rf "$LOCKDIR" 2>/dev/null || true
    fi
}
trap cleanup EXIT

Xvfb $DISP -screen 0 1280x800x24 >/dev/null 2>&1 &
_XV=$!; sleep 1; export DISPLAY=$DISP
eval "$(dbus-daemon --session --fork --print-address=1 --print-pid=1 | awk 'NR==1{print "DBUS_SESSION_BUS_ADDRESS="$1} NR==2{print "DBUS_PID="$1}')"
export DBUS_SESSION_BUS_ADDRESS

# Info (multi) window client coords: Selected list
# y=308, rows pitch 26 (visible 6), row x=128..420,
# gutter track x=426..432 y=308 h=152, Copy Paths
# centre (193,486). 11 items -> max offset 5; at max
# zqxwlast.txt (index 10) is the bottom row.
click_rel() { xdotool mousemove $(($WX + $1)) $(($WY + $2)) click 1; sleep "${3:-1}"; }
last_offset() {
    grep "$2" "$1" | tail -1 | sed -n 's/.*offset=\([0-9]*\).*/\1/p'
}

start_files() { # $1 mode
    printf 'mode = "%s"\n' "$1" > "$HOME/.config/markhor/theme.toml"
    : > "$TMPDIR/session.log"
    markhor-session >"$TMPDIR/session.log" 2>&1 &
    SES_PID=$!
    sleep 5
    grep -q "SESSION_STARTED" "$TMPDIR/session.log" || fail "session did not start ($1)"
    : > "$TMPDIR/files.log"
    MARKHOR_FILES_GEOMETRY=110,70,980,680 markhor-files "$HOME/work" >"$TMPDIR/files.log" 2>&1 &
    FIL_PID=$!
    sleep 3
    grep -q "FILES_READY" "$TMPDIR/files.log" || fail "files did not start ($1)"
    PWID=$(xdotool search --class markhor-files | head -1)
    [ -n "$PWID" ] || PWID=$(xdotool search --name "^work$" | head -1)
    [ -n "$PWID" ] || fail "files window not found ($1)"
    FX=$(xwininfo -id "$PWID" | awk '/Absolute upper-left X/ {print $4}')
    FY=$(xwininfo -id "$PWID" | awk '/Absolute upper-left Y/ {print $4}')
    # Select all 11, open Get Info (multi).
    xdotool mousemove $(($FX + 270)) $(($FY + 210)) click 1; sleep 1
    xdotool key ctrl+a; sleep 1
    grep -q "^FILES_SELECT_ALL count=11$" "$TMPDIR/files.log" \
      || fail "select all 11 ($1): $(grep '^FILES_SELECT_ALL ' "$TMPDIR/files.log" | tail -1)"
    xdotool key ctrl+i; sleep 1.5
    grep -q "FILES_INFO path=.* items=11" "$TMPDIR/files.log" \
      || fail "get info multi 11 items ($1)"
    PWID=$(xdotool search --class markhor-files-info | head -1)
    [ -n "$PWID" ] || PWID=$(xdotool search --name "^Get Info$" | head -1)
    [ -n "$PWID" ] || fail "info window not found ($1)"
    WX=$(xwininfo -id "$PWID" | awk '/Absolute upper-left X/ {print $4}')
    WY=$(xwininfo -id "$PWID" | awk '/Absolute upper-left Y/ {print $4}')
    echo "INFO_MULTI_WINDOW x=$WX y=$WY list_y=308 visible=6 track_x=429 max=5"
    sleep 1
}

run_mode() { # $1 mode, $2 shot
    start_files "$1"
    # Wheel outside the list scrolls nothing.
    xdotool mousemove $(($WX + 270)) $(($WY + 200))
    xdotool click 4; sleep 0.5
    N=$(grep -c "^FILES_INFO_SEL_SCROLL " "$TMPDIR/files.log" || true)
    [ "$N" = "0" ] || fail "wheel outside list scrolled ($N, $1)"
    # Wheel over the list: 3 rows/notch to offset 3.
    xdotool mousemove $(($WX + 270)) $(($WY + 380))
    xdotool click 4; sleep 0.8
    WOFF=$(last_offset "$TMPDIR/files.log" "^FILES_INFO_SEL_SCROLL offset=")
    [ "$WOFF" = "3" ] || fail "wheel to offset 3 (offset=$WOFF, $1)"
    grep -q "^FILES_INFO_SEL_SCROLL offset=3 max=5 items=11$" \
      "$TMPDIR/files.log" || fail "wheel max/items ($1)"
    echo "GUI_INFO_SEL_WHEEL_OK $1 offset=3 max=5"
    # Drag the thumb to the bottom: offset reaches max
    # 5, zqxwlast.txt painted as the bottom row.
    THUMB_Y=$(python3 -c "
max_off = 5
thumb_h = max(28, 152 * 6 // (max_off + 6))
print(308 + (152 - thumb_h) * 3 // max_off + 10)")
    xdotool mousemove $(($WX + 429)) $(($WY + $THUMB_Y)) mousedown 1; sleep 0.5
    grep -q "FILES_INFO_SEL_SB_DRAG_BEGIN offset=3 max=5 " \
      "$TMPDIR/files.log" || fail "drag begin at 3, no jump ($1)"
    xdotool mousemove $(($WX + 429)) $(($WY + 470)); sleep 0.4
    xdotool mouseup 1; sleep 0.8
    grep -q "^FILES_INFO_SEL_SB_DRAG_END offset=5 max=5" \
      "$TMPDIR/files.log" || fail "drag end at max 5 ($1)"
    sh scripts/ov-capture.sh "$OUT/$2" || fail "capture ($1)"
    echo "GUI_INFO_SEL_SB_DRAG_OK $1 offset=max=5 target-row=6"
    # Copy Paths still copies every one of the 11.
    click_rel 193 486 1
    grep "^FILES_COPY_PATH " "$TMPDIR/files.log" | tail -1 \
      | grep -q "sel01.txt" || fail "copy paths first ($1)"
    grep "^FILES_COPY_PATH " "$TMPDIR/files.log" | tail -1 \
      | grep -q "zqxwlast.txt" || fail "copy paths last ($1)"
    NPATHS=$(grep "^FILES_COPY_PATH " "$TMPDIR/files.log" | tail -1 \
      | tr ' ' '\n' | grep -c "\.txt$" || true)
    [ "$NPATHS" = "11" ] || fail "copy paths count ($NPATHS, $1)"
    echo "GUI_INFO_SEL_COPY_PATHS_OK $1 paths=11"
    # Track click above the thumb pages back a page
    # (6 rows, clamped to the top from max 5).
    click_rel 429 315 1
    TOFF=$(last_offset "$TMPDIR/files.log" "^FILES_INFO_SEL_SB_TRACK offset=")
    [ "$TOFF" = "0" ] \
      || fail "track page back to top (5 -> $TOFF, $1)"
    # Wheel clamps at both ends: down past max, up
    # past the top.
    xdotool mousemove $(($WX + 270)) $(($WY + 380))
    xdotool click --repeat 2 --delay 60 4; sleep 0.8
    WBOT=$(last_offset "$TMPDIR/files.log" "^FILES_INFO_SEL_SCROLL offset=")
    [ "$WBOT" = "5" ] || fail "wheel clamps at bottom (offset=$WBOT, $1)"
    xdotool click --repeat 3 --delay 60 5; sleep 0.8
    WTOP=$(last_offset "$TMPDIR/files.log" "^FILES_INFO_SEL_SCROLL offset=")
    [ "$WTOP" = "0" ] || fail "wheel clamps at top (offset=$WTOP, $1)"
    echo "GUI_INFO_SEL_TRACK_OK $1 page-back clamped-both-ends"
    kill_pid "$FIL_PID"; FIL_PID=""; sleep 0.5
    stop_session
}

run_mode light "light-files-info-selected.png"
run_mode dark "dark-files-info-selected.png"

python3 - <<'PYEOF' || fail "screenshots missing/identical"
import glob, hashlib
files = sorted(glob.glob("docs/screenshots/v0.0.102/*.png"))
assert len(files) == 2, files
hashes = {hashlib.md5(open(f, "rb").read()).hexdigest() for f in files}
assert len(hashes) == 2, "duplicate screenshots"
print("V102_SHOTS_OK", len(files))
PYEOF
python3 scripts/audit-broken-spaces.py "$OUT" || fail "broken spaces audit"
echo "V102_PROOF_OK"
