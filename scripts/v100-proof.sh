#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# v100-proof.sh — v0.0.100 proof: Files Get Info
# Open With chooser lists every app and scrolls.
#
# Audit: the chooser filled from the mime handlers,
# topped up from all installed apps, then
# truncate(4) — a 5th handler for a kind could never
# be chosen as its default. v0.0.100 lists every
# handler then every other installed app (deduped by
# desktop id) in the same 4-row viewport, scrolling
# in row units: gutter thumb per
# scrollbar_visibility, shared appkit math, thumb
# drag (grab preserved), track click per
# scrollbar_click before the row hits, wheel over
# the list only, clamped at both ends.
#
# Deterministic gate: GUI under Xvfb, seeded scratch
# HOME with 9 text/plain handlers AowApp01..08 +
# AowZqxwtarget (sorts 9th, index 8 — past the old
# 4-row cap) and work/note.txt. Get Info (Ctrl+I):
# wheel outside the list scrolls nothing, wheel over
# the list 2 notches reaches offset 6 with the
# target painted as the 3rd row (light + dark
# captures docs/screenshots/v0.0.100/), clicking it
# persists it as the text/plain default in
# mimeapps.list, thumb drag reaches max, track click
# pages back 4, wheel clamps at the top.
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
OUT=docs/screenshots/v0.0.100
mkdir -p "$OUT"; rm -f "$OUT"/*.png "$OUT"/exclusions.json
. "$(dirname "$0")/proof-common.sh"
export HOME="$PWD/target/v100-home-$RUN_ID"
export TMPDIR="$PWD/target/v100-tmp-$RUN_ID"
rm -rf "$HOME" "$TMPDIR"
mkdir -p "$HOME/.config/markhor" "$HOME/Desktop" "$HOME/Documents" \
  "$HOME/Downloads" "$HOME/Pictures" "$HOME/Music" \
  "$HOME/.local/share/markhor" "$HOME/.local/share/applications" \
  "$HOME/work" "$TMPDIR"
printf 'comp_mode = "on"\n' > "$HOME/.config/markhor/wm.toml"
python3 - "$HOME" <<'PYEOF'
import os, sys
home = sys.argv[1]
apps = ["AowApp%02d" % (i + 1) for i in range(8)] + ["AowZqxwtarget"]
for name in apps:
    path = os.path.join(home, ".local/share/applications",
                        name.lower() + ".desktop")
    open(path, "w").write(
        "[Desktop Entry]\nType=Application\nName=%s\n"
        "Exec=/bin/true %%f\nMimeType=text/plain;\n" % name)
open(os.path.join(home, "work", "note.txt"), "w").write("open with proof\n")
print("V100_SEED_OK handlers=9 target=AowZqxwtarget index=8")
PYEOF
export XDG_RUNTIME_DIR="$TMPDIR/run"; mkdir -p "$XDG_RUNTIME_DIR"; chmod 700 "$XDG_RUNTIME_DIR"
export SDL_AUDIODRIVER=dummy
fail() {
    echo "V100_FAIL: $1"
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
    if [ -z "${V100_KEEP:-}" ]; then
        rm -rf "$LOCKDIR" "$HOME" "$TMPDIR" 2>/dev/null || true
    else
        echo "V100_KEEP tmp=$TMPDIR home=$HOME"
        rm -rf "$LOCKDIR" 2>/dev/null || true
    fi
}
trap cleanup EXIT

Xvfb $DISP -screen 0 1280x800x24 >/dev/null 2>&1 &
_XV=$!; sleep 1; export DISPLAY=$DISP
eval "$(dbus-daemon --session --fork --print-address=1 --print-pid=1 | awk 'NR==1{print "DBUS_SESSION_BUS_ADDRESS="$1} NR==2{print "DBUS_PID="$1}')"
export DBUS_SESSION_BUS_ADDRESS

# Info window client coords: Open With list y=388,
# rows pitch 32 (visible 4), row x=120..420, gutter
# track x=426..432 y=388 h=124. At offset 6 the
# target (index 8) is the 3rd row, centre (270,466).
click_rel() { xdotool mousemove $(($WX + $1)) $(($WY + $2)) click 1; sleep "${3:-1}"; }
last_offset() {
    grep "$2" "$1" | tail -1 | sed -n 's/.*offset=\([0-9]*\).*/\1/p'
}
last_max() {
    grep "$2" "$1" | tail -1 | sed -n 's/.*max=\([0-9]*\).*/\1/p'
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
    # Select note.txt (entry 0) and open Get Info.
    xdotool mousemove $(($FX + 270)) $(($FY + 210)) click 1; sleep 1
    xdotool key ctrl+i; sleep 1.5
    grep -q "FILES_INFO path=$HOME/work/note.txt" "$TMPDIR/files.log" \
      || fail "get info note.txt ($1)"
    PWID=$(xdotool search --class markhor-files-info | head -1)
    [ -n "$PWID" ] || PWID=$(xdotool search --name "^Get Info$" | head -1)
    [ -n "$PWID" ] || fail "info window not found ($1)"
    WX=$(xwininfo -id "$PWID" | awk '/Absolute upper-left X/ {print $4}')
    WY=$(xwininfo -id "$PWID" | awk '/Absolute upper-left Y/ {print $4}')
    echo "INFO_WINDOW x=$WX y=$WY list_y=388 visible=4 track_x=429"
    sleep 1
}

run_mode() { # $1 mode, $2 shot
    start_files "$1"
    # Wheel outside the list scrolls nothing.
    xdotool mousemove $(($WX + 270)) $(($WY + 200))
    xdotool click 4; sleep 0.5
    N=$(grep -c "^FILES_INFO_OW_SCROLL " "$TMPDIR/files.log" || true)
    [ "$N" = "0" ] || fail "wheel outside list scrolled ($N, $1)"
    # Wheel over the list: 3 rows/notch to offset 6,
    # target (index 8) painted as the 3rd row.
    xdotool mousemove $(($WX + 270)) $(($WY + 450))
    xdotool click --repeat 2 --delay 60 4; sleep 0.8
    WOFF=$(last_offset "$TMPDIR/files.log" "^FILES_INFO_OW_SCROLL offset=")
    [ "$WOFF" = "6" ] || fail "wheel to offset 6 (offset=$WOFF, $1)"
    MAX=$(last_max "$TMPDIR/files.log" "^FILES_INFO_OW_SCROLL offset=")
    [ -n "$MAX" ] && [ "$MAX" -ge 7 ] \
      || fail "max past old 4-row cap (max=$MAX, $1)"
    sh scripts/ov-capture.sh "$OUT/$2" || fail "capture ($1)"
    echo "GUI_INFO_OW_WHEEL_OK $1 offset=6 max=$MAX target-row=3"
    # Clicking the target persists it as the default.
    click_rel 270 466 1
    grep -q "^FILES_DEFAULT_APP mime=text/plain app=AowZqxwtarget id=aowzqxwtarget.desktop" \
      "$TMPDIR/files.log" || fail "target click sets default ($1)"
    grep -q "^text/plain=aowzqxwtarget.desktop;" \
      "$HOME/.config/mimeapps.list" || fail "mimeapps.list persisted ($1)"
    echo "GUI_INFO_OW_DEFAULT_OK $1 AowZqxwtarget persisted"
    # Drag the thumb to the bottom: offset reaches max.
    THUMB_Y=$(python3 -c "
max_off = $MAX
thumb_h = max(28, 124 * 4 // (max_off + 4))
print(388 + (124 - thumb_h) * 6 // max_off + 10)")
    xdotool mousemove $(($WX + 429)) $(($WY + $THUMB_Y)) mousedown 1; sleep 0.5
    grep -q "FILES_INFO_OW_SB_DRAG_BEGIN offset=6 max=$MAX " \
      "$TMPDIR/files.log" || fail "drag begin at 6, no jump ($1)"
    xdotool mousemove $(($WX + 429)) $(($WY + 540)); sleep 0.4
    xdotool mouseup 1; sleep 0.8
    grep -q "^FILES_INFO_OW_SB_DRAG_END offset=$MAX max=$MAX" \
      "$TMPDIR/files.log" || fail "drag end at max ($MAX, $1)"
    echo "GUI_INFO_OW_SB_DRAG_OK $1 offset=max=$MAX"
    # Track click above the thumb pages back 4 rows;
    # wheel up then clamps at the top.
    click_rel 429 395 1
    TOFF=$(last_offset "$TMPDIR/files.log" "^FILES_INFO_OW_SB_TRACK offset=")
    [ "$TOFF" = "$((MAX - 4))" ] \
      || fail "track page back ($MAX -> $TOFF, $1)"
    xdotool mousemove $(($WX + 270)) $(($WY + 450))
    xdotool click --repeat 5 --delay 60 5; sleep 0.8
    WTOP=$(last_offset "$TMPDIR/files.log" "^FILES_INFO_OW_SCROLL offset=")
    [ "$WTOP" = "0" ] || fail "wheel clamps at top (offset=$WTOP, $1)"
    echo "GUI_INFO_OW_TRACK_OK $1 page-back clamped-top"
    kill_pid "$FIL_PID"; FIL_PID=""; sleep 0.5
    stop_session
}

run_mode light "light-files-info-openwith.png"
run_mode dark "dark-files-info-openwith.png"

python3 - <<'PYEOF' || fail "screenshots missing/identical"
import glob, hashlib
files = sorted(glob.glob("docs/screenshots/v0.0.100/*.png"))
assert len(files) == 2, files
hashes = {hashlib.md5(open(f, "rb").read()).hexdigest() for f in files}
assert len(hashes) == 2, "duplicate screenshots"
print("V100_SHOTS_OK", len(files))
PYEOF
python3 scripts/audit-broken-spaces.py "$OUT" || fail "broken spaces audit"
echo "V100_PROOF_OK"
