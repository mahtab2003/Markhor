#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# v168-proof.sh — v0.0.168 proof. The Preview
# thumbnail sidebar capped at 4 pages: the paint
# loop broke at sy > h-120 with a 112 px step, so
# pages beyond the fourth were unreachable via
# thumbnails and there was no wheel handling at
# all. Now the thumbnail strip scrolls in px
# (wheel, draggable gutter thumb, track click,
# Up/Down/Home/End — Left/Right/PageUp/PageDown
# keep page-step meaning), and changing page
# reveals its thumbnail.
#
# Deterministic gate: GUI under Xvfb 1280x720,
# seeded scratch HOME with a real 12-page PDF,
# light+dark, default + font_size 17, real
# wheel/drag/track/keyboard scrolling to the last
# thumbnail, clicking page 12's thumbnail changes
# the page, Left-arrow page change reveals the
# thumbnail. Captures docs/screenshots/v0.0.168/.
# PID-scoped cleanup. Natural scrolling is the
# default token: wheel button 4 moves down,
# button 5 up (the Files sidebar convention).
set -e
cd "$(dirname "$0")/.."
export PATH="$HOME/.cargo/bin:$PWD/target/apt-tools/root/usr/bin:$PATH"
export LD_LIBRARY_PATH="$PWD/target/apt-tools/root/usr/lib/x86_64-linux-gnu${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}"
export CARGO_BUILD_JOBS=2 LIBRARY_PATH="$PWD/tools/lib"
export TMPDIR="$PWD/target/tmp-build"; mkdir -p "$TMPDIR"
cargo build 2>/dev/null
cargo build --examples 2>/dev/null
export PATH="$PWD/target/debug:$PATH"
OUT=docs/screenshots/v0.0.168
mkdir -p "$OUT"; rm -f "$OUT"/*.png "$OUT"/exclusions.json
. "$(dirname "$0")/proof-common.sh"
export HOME="$PWD/target/v168-home-$RUN_ID"
export TMPDIR="$PWD/target/v168-tmp-$RUN_ID"
rm -rf "$HOME" "$TMPDIR"
mkdir -p "$HOME/.config/markhor" "$HOME/.cache/markhor" "$HOME/Desktop" \
  "$HOME/Documents" "$HOME/Downloads" "$HOME/Pictures" "$HOME/Music" \
  "$HOME/.local/share/markhor" "$HOME/.local/share/applications" "$TMPDIR"
printf 'comp_mode = "on"\n' > "$HOME/.config/markhor/wm.toml"
printf 'dnd = true\n' > "$HOME/.config/markhor/notify.toml"
export XDG_RUNTIME_DIR="$TMPDIR/run"; mkdir -p "$XDG_RUNTIME_DIR"; chmod 700 "$XDG_RUNTIME_DIR"
export SDL_AUDIODRIVER=dummy
CFG="$HOME/.config/markhor"

fail() {
    echo "V168_FAIL: $1"
    tail -30 "$TMPDIR/session.log" 2>/dev/null || true
    tail -30 "$TMPDIR/preview.log" 2>/dev/null || true
    exit 1
}
kill_pid() { [ -n "${1:-}" ] && kill "$1" 2>/dev/null || true; }
APP_PID=""
stop_app() { kill_pid "$APP_PID"; APP_PID=""; sleep 1; }
cleanup() {
    stop_app
    if [ -n "${SES_PID:-}" ]; then
        for c in $(pgrep -P "$SES_PID" 2>/dev/null || true); do kill_pid "$c"; done
        kill_pid "$SES_PID"
    fi
    sleep 1
    kill_pid "${_XV:-}"; kill_pid "${DBUS_PID:-}"
    if [ -z "${V168_KEEP:-}" ]; then
        rm -rf "$LOCKDIR" "$HOME" "$TMPDIR" 2>/dev/null || true
    else
        echo "V168_KEEP tmp=$TMPDIR home=$HOME"
        rm -rf "$LOCKDIR" 2>/dev/null || true
    fi
}
trap cleanup EXIT

python3 - <<'PYEOF' || fail "seed 12-page PDF"
import os
from PIL import Image, ImageDraw, ImageFont
home = os.environ["HOME"]
font = ImageFont.truetype(
    "/usr/share/fonts/truetype/dejavu/DejaVuSans-Bold.ttf", 110)
small = ImageFont.truetype(
    "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf", 34)
pages = []
for i in range(1, 13):
    bg = (235 - i * 6, 240 - i * 3, 250)
    img = Image.new("RGB", (612, 792), bg)
    d = ImageDraw.Draw(img)
    d.rectangle([36, 36, 576, 756], outline=(40, 40, 60), width=5)
    d.rectangle([36, 36, 576, 170], fill=(30 + i * 12, 90, 180 - i * 6))
    d.text((70, 280), "PAGE %d" % i, fill=(20, 20, 30), font=font)
    d.text((70, 430), "Thumbnail sidebar proof", fill=(60, 60, 80), font=small)
    d.text((70, 480), "page %d of 12" % i, fill=(60, 60, 80), font=small)
    p = os.path.join(home, "Documents", "page%02d.png" % i)
    img.save(p)
    pages.append(p)
print(" ".join(pages))
PYEOF
convert "$HOME"/Documents/page*.png "$HOME/Documents/twelve-pages.pdf" \
    || fail "convert PDF"
PDF="$HOME/Documents/twelve-pages.pdf"
markhor-preview --pages "$PDF" | grep -q "PREVIEW_PAGES_OK pages=12" \
    || fail "preview does not see 12 pages"
echo "V168_SEED_OK pages=12"

Xvfb $DISP -screen 0 1280x720x24 >/dev/null 2>&1 &
_XV=$!; sleep 1; export DISPLAY=$DISP
eval "$(dbus-daemon --session --fork --print-address=1 --print-pid=1 | awk 'NR==1{print "DBUS_SESSION_BUS_ADDRESS="$1} NR==2{print "DBUS_PID="$1}')"
export DBUS_SESSION_BUS_ADDRESS

start_session() { # $1 mode
    printf 'mode = "%s"\n' "$1" > "$CFG/theme.toml"
    : > "$TMPDIR/session.log"
    markhor-session >"$TMPDIR/session.log" 2>&1 &
    SES_PID=$!
    i=0
    while [ $i -lt 60 ]; do
        grep -q "SESSION_STARTED" "$TMPDIR/session.log" 2>/dev/null && break
        sleep 0.5; i=$((i + 1))
    done
    grep -q "SESSION_STARTED" "$TMPDIR/session.log" || fail "session did not start ($1)"
    sleep 2
}
stop_session() {
    if [ -n "${SES_PID:-}" ]; then
        for c in $(pgrep -P "$SES_PID" 2>/dev/null || true); do kill_pid "$c"; done
        kill_pid "$SES_PID"; SES_PID=""
    fi
    sleep 1
}
win_xy() {
    WID=$(xdotool search --class Markhor-preview | head -1)
    [ -n "$WID" ] || WID=$(xdotool search --class markhor-preview | head -1)
    [ -n "$WID" ] || fail "preview window not found"
    WX=$(xwininfo -id "$WID" | awk '/Absolute upper-left X/ {print $4}')
    WY=$(xwininfo -id "$WID" | awk '/Absolute upper-left Y/ {print $4}')
    WW=$(xwininfo -id "$WID" | awk '/Width:/ {print $2}')
    WH=$(xwininfo -id "$WID" | awk '/Height:/ {print $2}')
}
click_rel() { xdotool mousemove $(($WX + $1)) $(($WY + $2)) click 1; sleep "${3:-1}"; }
shot() { sh scripts/ov-capture.sh "$OUT/$1" 1280 720 || fail "capture $1"; [ -s "$OUT/$1" ] || fail "capture $1 empty"; }
wait_log() {
    i=0
    while [ $i -lt 40 ]; do
        grep -q "$2" "$1" 2>/dev/null && return 0
        sleep 0.5; i=$((i + 1))
    done
    fail "$3"
}
start_preview() {
    : > "$TMPDIR/preview.log"
    MARKHOR_PREVIEW_GEOMETRY=190,60,900,572 markhor-preview "$PDF" >"$TMPDIR/preview.log" 2>&1 &
    APP_PID=$!
    wait_log "$TMPDIR/preview.log" "PREVIEW_READY .*kind=pdf items=12" "preview did not start"
    sleep 1
    win_xy
}
# Parse the last PREVIEW_SIDEBAR line into S_* vars.
log_vars() {
    eval "$(python3 - "$TMPDIR/preview.log" <<'PYEOF'
import re, sys
last = {}
for l in open(sys.argv[1], errors="replace"):
    if l.startswith("PREVIEW_SIDEBAR "):
        last = dict((k, int(v)) for k, v in re.findall(r"(\w+)=(-?\d+)", l))
for k, v in last.items():
    print("S_%s=%d" % (k.upper(), v))
PYEOF
)"
}
check_sidebar() { # $1 tag $2 expected offset (-1 = max)
    log_vars
    python3 - "$1" "$2" "$S_PAGES" "$S_TOP" "$S_VIEW_H" "$S_CONTENT_H" \
        "$S_MAX_OFF" "$S_OFFSET" "$S_THUMB_Y" "$S_THUMB_H" <<'PYEOF' || fail "sidebar geometry ($1)"
import sys
tag, want = sys.argv[1], int(sys.argv[2])
pages, top, view, content, max_off, off, ty, th = (
    int(sys.argv[i]) for i in range(3, 11))
assert pages == 12, pages
assert content > view and max_off == content - view, (content, view, max_off)
assert 0 <= off <= max_off, off
if want >= 0:
    assert off == want, (off, want)
else:
    assert off == max_off, (off, max_off)
assert top <= ty and ty + th <= top + view, (ty, th, top, view)
if off == max_off:
    assert ty + th == top + view, (ty, th)
if off == 0:
    assert ty == top, ty
print("GUI_PREVIEW_SIDEBAR_OK %s pages=%d view_h=%d content_h=%d "
      "max_off=%d offset=%d thumb=%d+%d"
      % (tag, pages, view, content, max_off, off, ty, th))
PYEOF
}
wheel_sidebar() { # $1 button $2 notches (natural: 4=down 5=up)
    i=0
    while [ $i -lt "$2" ]; do
        xdotool mousemove $(($WX + 75)) $(($WY + 300)) click "$1"
        sleep 0.3; i=$((i + 1))
    done
    sleep 1
}
click_last_thumb() { # page 12 card centre at max offset
    log_vars
    click_rel 75 $((S_TOP + S_VIEW_H - 56)) 1
    grep -q "PREVIEW_PAGE page=12 of=12" "$TMPDIR/preview.log" \
        || fail "last thumbnail click did not go to page 12"
    echo "GUI_PREVIEW_LAST_THUMB_OK page=12"
}

# Light, default text: strip overflow + scrolling.
rm -f "$CFG/metrics.toml"
start_session light
start_preview
check_sidebar light-top 0
shot light-thumbs-top.png
wheel_sidebar 4 3
grep -q "PREVIEW_SIDE_SCROLL" "$TMPDIR/preview.log" || fail "wheel did not scroll strip"
check_sidebar light-bottom -1
shot light-thumbs-scrolled.png
click_last_thumb
shot light-thumbs-last-page.png
# Wheel back to top (page stays 12, thumb off-screen),
# then Left steps to page 11 and reveals its thumbnail.
wheel_sidebar 5 3
check_sidebar light-back-top 0
xdotool windowactivate --sync "$WID" 2>/dev/null || true
click_rel 600 300 1
xdotool key Left; sleep 1
grep -q "PREVIEW_PAGE page=11 of=12" "$TMPDIR/preview.log" \
    || fail "Left did not step to page 11"
grep -q "PREVIEW_SIDE_REVEAL index=10" "$TMPDIR/preview.log" \
    || fail "page change did not reveal thumbnail"
log_vars
[ "$S_OFFSET" -gt 0 ] || fail "reveal did not scroll (offset=$S_OFFSET)"
echo "GUI_PREVIEW_REVEAL_OK offset=$S_OFFSET max=$S_MAX_OFF"
shot light-thumbs-revealed.png
# Keyboard: Home/End/Up/Down scroll the strip,
# clamped at both ends.
xdotool key Home; sleep 1
check_sidebar light-key-home 0
xdotool key End; sleep 1
check_sidebar light-key-end -1
xdotool key Up; sleep 1
log_vars
[ "$S_OFFSET" -eq $((S_MAX_OFF - 112)) ] || fail "Up did not scroll one step ($S_OFFSET)"
xdotool key Down; sleep 1
check_sidebar light-key-down -1
xdotool key Home; sleep 1
check_sidebar light-key-home2 0
echo "GUI_PREVIEW_SIDE_KEY_OK"
# Thumb drag: grab the thumb, drag down, release.
log_vars
xdotool mousemove $(($WX + S_TRACK_X + 3)) $(($WY + S_THUMB_Y + S_THUMB_H / 2)) mousedown 1
sleep 0.5
xdotool mousemove $(($WX + S_TRACK_X + 3)) $(($WY + S_TOP + S_VIEW_H / 2))
sleep 0.5
xdotool mouseup 1
sleep 1
grep -q "PREVIEW_SIDE_SB_DRAG_END" "$TMPDIR/preview.log" || fail "thumb drag did not end"
log_vars
[ "$S_OFFSET" -gt 0 ] || fail "thumb drag did not scroll (offset=$S_OFFSET)"
echo "GUI_PREVIEW_SIDE_DRAG_OK offset=$S_OFFSET max=$S_MAX_OFF"
shot light-thumbs-drag.png
# Track click above the thumb pages back up.
click_rel $((S_TRACK_X + 3)) $((S_TOP + 4)) 1
grep -q "PREVIEW_SIDE_SB_TRACK" "$TMPDIR/preview.log" || fail "track click did not page"
log_vars
echo "GUI_PREVIEW_SIDE_TRACK_OK offset=$S_OFFSET max=$S_MAX_OFF"
stop_app

# Light, font_size 17: overflow + bottom thumbnails.
printf 'font_size = 17.0\n' > "$CFG/metrics.toml"
start_preview
check_sidebar light-large-top 0
shot light-thumbs-large.png
wheel_sidebar 4 3
check_sidebar light-large-bottom -1
shot light-thumbs-large-scrolled.png
stop_app
rm -f "$CFG/metrics.toml"
stop_session

# Dark, default: scrolled strip + last thumbnail.
start_session dark
start_preview
wheel_sidebar 4 3
check_sidebar dark-bottom -1
shot dark-thumbs-scrolled.png
click_last_thumb
shot dark-thumbs-last-page.png
stop_app

# Dark, font_size 17: strip top with thumb.
printf 'font_size = 17.0\n' > "$CFG/metrics.toml"
start_preview
check_sidebar dark-large-top 0
shot dark-thumbs-large.png
stop_app
rm -f "$CFG/metrics.toml"
stop_session

python3 - <<'PYEOF' || fail "screenshots missing/identical"
import glob, hashlib
files = sorted(glob.glob("docs/screenshots/v0.0.168/*.png"))
assert len(files) == 10, files
hashes = {hashlib.md5(open(f, "rb").read()).hexdigest() for f in files}
assert len(hashes) == 10, "duplicate screenshots"
print("V168_SHOTS_OK", len(files))
PYEOF
python3 scripts/audit-broken-spaces.py "$OUT" || fail "broken spaces audit"
echo "V168_PROOF_OK"
