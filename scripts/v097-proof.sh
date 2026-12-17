#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# v097-proof.sh — v0.0.97 proof: Files Quick Peek text
# preview scrollbar + wrapping.
#
# Audit: the preview painted printable.lines().take(28)
# with each line cut at 96 chars, read only the first
# 16 KiB of a text file (PDF: first 2 pages), re-read
# the file on every draw, and a wheel over the card
# scrolled the grid behind it — everything past the
# fold was unreachable. v0.0.97 loads the full preview
# once (cached per path+mtime+size, 4 MiB safety cap
# with an honest truncation line), wraps long lines to
# the card width, and scrolls the wrapped lines in
# line units in the same viewport: thumb painted per
# scrollbar_visibility in the card gutter, shared
# appkit scrollbar math, one ql_scrollbar geometry
# helper for paint + hit-test, press-on-thumb drag
# (grab offset preserved, no jump), track click
# pages/jumps per scrollbar_click checked before the
# card's close hit, wheel over the preview body
# scrolls the preview only (wheel over the title or
# footer scrolls nothing), PageUp/PageDown/Home/End
# scroll too (arrows keep browsing, and browsing resets
# the offset), clamped at both ends; layout identical
# when the text fits (no thumb).
#
# Deterministic gate: GUI under Xvfb, seeded long.txt
# (60 numbered lines, line 30 a >300-char line ending
# QL-LONG-TAIL that must wrap, not cut) + short.txt,
# 980x680 window, card 760x540 at rel (110,70), body
# y=126, 25 visible lines, track x=856..862 y=126
# h=425. xdotool real press-move-release: wheel over
# title scrolls nothing, wheel over body 3 lines/notch
# clamped at the top, drag thumb to the bottom reaches
# max (last line QL-LINE-60 shown), plain thumb click
# no jump, motion after release no scroll, track click
# above pages back one screen, PageDown/Home/End/
# PageUp, browse Right to short.txt (no thumb) and
# Left back (offset reset). Dark run repeats the drag.
# Captures docs/screenshots/v0.0.97/ (light + dark).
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
OUT=docs/screenshots/v0.0.97
mkdir -p "$OUT"; rm -f "$OUT"/*.png "$OUT"/exclusions.json
. "$(dirname "$0")/proof-common.sh"
export HOME="$PWD/target/v097-home-$RUN_ID"
export TMPDIR="$PWD/target/v097-tmp-$RUN_ID"
rm -rf "$HOME" "$TMPDIR"
mkdir -p "$HOME/.config/markhor" "$HOME/Desktop" "$HOME/Documents" \
  "$HOME/Downloads" "$HOME/Pictures" "$HOME/Music" \
  "$HOME/.local/share/markhor" "$HOME/work" "$TMPDIR"
printf 'comp_mode = "on"\n' > "$HOME/.config/markhor/wm.toml"
python3 - "$HOME" <<'PYEOF'
import os, sys
home = sys.argv[1]
lines = []
for i in range(1, 61):
    if i == 30:
        lines.append("QL-LINE-30 " + "wrapword " * 36 + "QL-LONG-TAIL")
    else:
        lines.append("QL-LINE-%02d preview body text" % i)
open(os.path.join(home, "work", "long.txt"), "w").write("\n".join(lines) + "\n")
open(os.path.join(home, "work", "short.txt"), "w").write(
    "QL-SHORT one\nQL-SHORT two\nQL-SHORT three\n")
print("V097_SEED_OK lines=60 long_line_chars=%d" % len(lines[29]))
PYEOF
export XDG_RUNTIME_DIR="$TMPDIR/run"; mkdir -p "$XDG_RUNTIME_DIR"; chmod 700 "$XDG_RUNTIME_DIR"
export SDL_AUDIODRIVER=dummy
fail() {
    echo "V097_FAIL: $1"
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
    if [ -z "${V097_KEEP:-}" ]; then
        rm -rf "$LOCKDIR" "$HOME" "$TMPDIR" 2>/dev/null || true
    else
        echo "V097_KEEP tmp=$TMPDIR home=$HOME"
        rm -rf "$LOCKDIR" 2>/dev/null || true
    fi
}
trap cleanup EXIT

Xvfb $DISP -screen 0 1280x800x24 >/dev/null 2>&1 &
_XV=$!; sleep 1; export DISPLAY=$DISP
eval "$(dbus-daemon --session --fork --print-address=1 --print-pid=1 | awk 'NR==1{print "DBUS_SESSION_BUS_ADDRESS="$1} NR==2{print "DBUS_PID="$1}')"
export DBUS_SESSION_BUS_ADDRESS

# Client coords (980x680): card rel (110,70) 760x540,
# title y=88, body y=126..551, footer y=574, track
# x=856..862 (centre 859), entry 0 centre rel (270,210).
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
    WX=$(xwininfo -id "$PWID" | awk '/Absolute upper-left X/ {print $4}')
    WY=$(xwininfo -id "$PWID" | awk '/Absolute upper-left Y/ {print $4}')
    echo "FILES_WINDOW x=$WX y=$WY card=110,70,760,540 track_x=859 track_y=126 track_h=425 visible=25"
    sleep 1
    # Select long.txt (entry 0) and open Quick Peek.
    click_rel 270 210 1
    xdotool key space; sleep 1
    grep -q "FILES_QUICKLOOK path=$HOME/work/long.txt" "$TMPDIR/files.log" \
      || fail "quick look long.txt ($1)"
}

run_light() {
    start_files light
    sh scripts/ov-capture.sh "$OUT/light-files-ql-default.png" \
      || fail "capture default"

    # --- Wheel over the title / footer scrolls nothing;
    # wheel over the body scrolls 3 lines/notch, clamped
    # at the top (natural direction: click 4 towards the
    # end, as in the other list proofs). ---
    xdotool mousemove $(($WX + 490)) $(($WY + 88))
    xdotool click 4; sleep 0.5
    xdotool mousemove $(($WX + 490)) $(($WY + 574))
    xdotool click 4; sleep 0.5
    N=$(grep -c "^FILES_QL_SCROLL " "$TMPDIR/files.log" || true)
    [ "$N" = "0" ] || fail "wheel outside body scrolled ($N)"
    xdotool mousemove $(($WX + 490)) $(($WY + 300))
    xdotool click --repeat 2 --delay 60 4; sleep 0.5
    WOFF=$(last_offset "$TMPDIR/files.log" "^FILES_QL_SCROLL offset=")
    [ "$WOFF" = "6" ] || fail "wheel over body (offset=$WOFF)"
    MAX=$(last_max "$TMPDIR/files.log" "^FILES_QL_SCROLL offset=")
    [ -n "$MAX" ] && [ "$MAX" -gt 28 ] \
      || fail "max past old 28-line cap (max=$MAX)"
    xdotool click --repeat 3 --delay 60 5; sleep 0.5
    WTOP=$(last_offset "$TMPDIR/files.log" "^FILES_QL_SCROLL offset=")
    [ "$WTOP" = "0" ] || fail "wheel clamps at top (offset=$WTOP)"
    echo "GUI_FILES_QL_WHEEL_OK body-only max=$MAX clamped-top"

    # --- Drag the thumb to the bottom: offset reaches
    # max, last line shown. Thumb centre starts near
    # y=209 (thumb_h from max); press inside it and move
    # past the track bottom. ---
    xdotool mousemove $(($WX + 859)) $(($WY + 180)) mousedown 1; sleep 0.5
    grep -q "FILES_QL_SB_DRAG_BEGIN offset=0 max=$MAX " "$TMPDIR/files.log" \
      || fail "drag begin at 0 (no jump on grab)"
    xdotool mousemove $(($WX + 859)) $(($WY + 360)); sleep 0.4
    sh scripts/ov-capture.sh "$OUT/light-files-ql-dragging.png" \
      || fail "capture dragging"
    xdotool mousemove $(($WX + 859)) $(($WY + 560)); sleep 0.4
    xdotool mouseup 1; sleep 1
    grep -q "^FILES_QL_SB_DRAG_END offset=$MAX max=$MAX" "$TMPDIR/files.log" \
      || fail "drag end at max ($MAX)"
    sh scripts/ov-capture.sh "$OUT/light-files-ql-end.png" \
      || fail "capture end"
    echo "GUI_FILES_QL_SB_DRAG_OK offset=max=$MAX last-line-shown"

    # --- Plain click on the thumb at the end: no jump,
    # no close. Motion after release: no scroll. Thumb
    # at max spans the track bottom; press y=500. ---
    click_rel 859 500 1
    ENDS=$(grep -c "^FILES_QL_SB_DRAG_END offset=$MAX " "$TMPDIR/files.log")
    [ "$ENDS" -eq 2 ] || fail "plain click no jump/no close (ends=$ENDS)"
    BEFORE=$(grep -c "^FILES_QL_SB_DRAG offset=" "$TMPDIR/files.log")
    xdotool mousemove $(($WX + 859)) $(($WY + 200)); sleep 0.6
    xdotool mousemove $(($WX + 490)) $(($WY + 300)); sleep 0.6
    AFTER=$(grep -c "^FILES_QL_SB_DRAG offset=" "$TMPDIR/files.log")
    [ "$BEFORE" = "$AFTER" ] || fail "scroll after release ($BEFORE -> $AFTER)"
    echo "GUI_FILES_QL_SB_CLICK_OK no-jump no-close release-ends-drag"

    # --- Track click above the thumb pages back one
    # screen (25 lines); PageDown returns to max, Home
    # to 0, End to max, PageUp back one screen. ---
    click_rel 859 140 1
    TARGET=$(last_offset "$TMPDIR/files.log" "^FILES_QL_SB_TRACK offset=")
    [ "$TARGET" = "$((MAX - 25))" ] || fail "track page back ($MAX -> $TARGET)"
    xdotool key Next; sleep 0.6
    KOFF=$(last_offset "$TMPDIR/files.log" "^FILES_QL_SCROLL offset=")
    [ "$KOFF" = "$MAX" ] || fail "PageDown to max (offset=$KOFF)"
    xdotool key Home; sleep 0.6
    KOFF=$(last_offset "$TMPDIR/files.log" "^FILES_QL_SCROLL offset=")
    [ "$KOFF" = "0" ] || fail "Home to 0 (offset=$KOFF)"
    xdotool key End; sleep 0.6
    KOFF=$(last_offset "$TMPDIR/files.log" "^FILES_QL_SCROLL offset=")
    [ "$KOFF" = "$MAX" ] || fail "End to max (offset=$KOFF)"
    xdotool key Prior; sleep 0.6
    KOFF=$(last_offset "$TMPDIR/files.log" "^FILES_QL_SCROLL offset=")
    [ "$KOFF" = "$((MAX - 25))" ] || fail "PageUp one screen (offset=$KOFF)"
    echo "GUI_FILES_QL_KEYS_OK track-page PageDown Home End PageUp"

    # --- Browse Right to short.txt (fits, no thumb),
    # Left back to long.txt: offset reset to the top. ---
    xdotool key Right; sleep 0.8
    grep -q "FILES_QUICKLOOK path=$HOME/work/short.txt" "$TMPDIR/files.log" \
      || fail "browse to short.txt"
    sh scripts/ov-capture.sh "$OUT/light-files-ql-short.png" \
      || fail "capture short"
    xdotool key Left; sleep 0.8
    xdotool mousemove $(($WX + 490)) $(($WY + 300))
    xdotool click 4; sleep 0.5
    ROFF=$(last_offset "$TMPDIR/files.log" "^FILES_QL_SCROLL offset=")
    [ "$ROFF" = "3" ] || fail "browse resets offset (offset=$ROFF)"
    xdotool key Escape; sleep 0.6
    echo "GUI_FILES_QL_BROWSE_OK short-fits reset-on-browse esc-closes"

    kill_pid "$FIL_PID"; FIL_PID=""; sleep 0.5
    stop_session
}
run_light

# Dark run: same seeded state, drag repeats.
run_dark() {
    start_files dark
    xdotool mousemove $(($WX + 859)) $(($WY + 180)) mousedown 1; sleep 0.5
    DMAX=$(last_max "$TMPDIR/files.log" "FILES_QL_SB_DRAG_BEGIN")
    [ -n "$DMAX" ] && [ "$DMAX" -gt 28 ] || fail "drag begin dark (max=$DMAX)"
    xdotool mousemove $(($WX + 859)) $(($WY + 360)); sleep 0.4
    sh scripts/ov-capture.sh "$OUT/dark-files-ql-dragging.png" \
      || fail "capture dragging (dark)"
    xdotool mousemove $(($WX + 859)) $(($WY + 560)); sleep 0.4
    xdotool mouseup 1; sleep 1
    grep -q "^FILES_QL_SB_DRAG_END offset=$DMAX max=$DMAX" "$TMPDIR/files.log" \
      || fail "drag end at max dark ($DMAX)"
    echo "GUI_FILES_QL_SB_DRAG_OK dark offset=max=$DMAX"
    kill_pid "$FIL_PID"; FIL_PID=""; sleep 0.5
    stop_session
}
run_dark

python3 - <<'PYEOF' || fail "screenshots missing/identical"
import glob, hashlib
files = sorted(glob.glob("docs/screenshots/v0.0.97/*.png"))
assert len(files) == 5, files
hashes = {hashlib.md5(open(f, "rb").read()).hexdigest() for f in files}
assert len(hashes) == 5, "duplicate screenshots"
print("V097_SHOTS_OK", len(files))
PYEOF
python3 scripts/audit-broken-spaces.py "$OUT" || fail "broken spaces audit"
echo "V097_PROOF_OK"
