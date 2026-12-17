#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# v103-proof.sh — v0.0.103 proof: markhor-photos edit
# panel History list scrolls to every entry.
#
# Audit: draw_edit_panel painted the newest entries
# that fit (rev().take(show), show = fit - 1 when
# overflowing) plus "+N earlier edits", so older edit
# summaries were unreachable there (Undo still undoes
# the last edit). v0.0.103 lists every entry newest
# first in the same viewport (the "+N" line's slot
# becomes a row), scrolling in row units: gutter
# thumb per scrollbar_visibility, shared appkit
# math, thumb drag (grab preserved), track click per
# scrollbar_click before the other hits, wheel over
# the list only, clamped at both ends, reset on
# panel open / photo change.
#
# Deterministic gate: GUI under Xvfb, seeded scratch
# HOME with one photo whose history has 8 entries
# (oldest "Zqxw oldest edit", newest-first index 7 —
# past the old cap). At 980x620 the History viewport
# is 3 rows (list y=462, pitch 30, track x=969
# h=86), max offset 5: wheel outside the list
# scrolls nothing, wheel over the list 1 notch
# reaches offset 3, thumb drag reaches max 5 with
# the oldest entry painted as the bottom row
# (light + dark captures docs/screenshots/v0.0.103/),
# track click pages back 3, wheel clamps at both
# ends. PID-scoped cleanup.
set -e
cd "$(dirname "$0")/.."
export PATH="$HOME/.cargo/bin:$PWD/target/apt-tools/root/usr/bin:$PATH"
export LD_LIBRARY_PATH="$PWD/target/apt-tools/root/usr/lib/x86_64-linux-gnu${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}"
export CARGO_BUILD_JOBS=2 LIBRARY_PATH="$PWD/tools/lib"
export TMPDIR="$PWD/target/tmp-build"; mkdir -p "$TMPDIR"
cargo build 2>/dev/null
cargo build --examples 2>/dev/null
export PATH="$PWD/target/debug:$PATH"
OUT=docs/screenshots/v0.0.103
mkdir -p "$OUT"; rm -f "$OUT"/*.png "$OUT"/exclusions.json
. "$(dirname "$0")/proof-common.sh"
export HOME="$PWD/target/v103-home-$RUN_ID"
export TMPDIR="$PWD/target/v103-tmp-$RUN_ID"
rm -rf "$HOME" "$TMPDIR"
mkdir -p "$HOME/.config/markhor" "$HOME/Desktop" "$HOME/Documents" \
  "$HOME/Downloads" "$HOME/Pictures" "$HOME/Music" \
  "$HOME/.local/share/markhor" "$TMPDIR"
printf 'comp_mode = "on"\n' > "$HOME/.config/markhor/wm.toml"
python3 - "$HOME" <<'PYEOF'
import json, os, sys
from PIL import Image
home = sys.argv[1]
photo = os.path.join(home, "Pictures", "zqxw-photo.png")
Image.new("RGB", (640, 420), (70, 120, 180)).save(photo)
summaries = ["Zqxw oldest edit"] + ["Edit %d of 8" % i for i in range(2, 8)] \
    + ["Edit 8 newest"]
entries = [{"ts": 1765000000 + i * 3600, "summary": s, "snapshot": None}
           for i, s in enumerate(summaries)]
hist = {"version": 1, "photos": {os.path.realpath(photo): entries}}
with open(os.path.join(home, ".local/share/markhor/photos-history.json"), "w") as f:
    json.dump(hist, f)
print("V103_SEED_OK entries=8 oldest=Zqxw-oldest-edit index=7")
PYEOF
export XDG_RUNTIME_DIR="$TMPDIR/run"; mkdir -p "$XDG_RUNTIME_DIR"; chmod 700 "$XDG_RUNTIME_DIR"
export SDL_AUDIODRIVER=dummy
fail() {
    echo "V103_FAIL: $1"
    tail -20 "$TMPDIR/session.log" 2>/dev/null || true
    tail -30 "$TMPDIR/photos.log" 2>/dev/null || true
    exit 1
}
kill_pid() { [ -n "${1:-}" ] && kill "$1" 2>/dev/null || true; }
stop_session() {
    if [ -n "${SES_PID:-}" ]; then
        for c in $(pgrep -P "$SES_PID" 2>/dev/null || true); do kill_pid "$c"; done
        kill_pid "$SES_PID"; SES_PID=""
    fi
    kill_pid "${PHO_PID:-}"; PHO_PID=""
    sleep 1
}
cleanup() {
    stop_session
    kill_pid "${_XV:-}"; kill_pid "${DBUS_PID:-}"
    if [ -z "${V103_KEEP:-}" ]; then
        rm -rf "$LOCKDIR" "$HOME" "$TMPDIR" 2>/dev/null || true
    else
        echo "V103_KEEP tmp=$TMPDIR home=$HOME"
        rm -rf "$LOCKDIR" 2>/dev/null || true
    fi
}
trap cleanup EXIT

Xvfb $DISP -screen 0 1280x800x24 >/dev/null 2>&1 &
_XV=$!; sleep 1; export DISPLAY=$DISP
eval "$(dbus-daemon --session --fork --print-address=1 --print-pid=1 | awk 'NR==1{print "DBUS_SESSION_BUS_ADDRESS="$1} NR==2{print "DBUS_PID="$1}')"
export DBUS_SESSION_BUS_ADDRESS

# Edit panel client coords at 980x620: History list
# x=736..964, y=462, rows pitch 30 (visible 3),
# gutter track x=969..975 y=462 h=86, Edit toolbar
# button centre (772,30), first grid cell centre
# (306,126). 8 entries -> max offset 5; at max the
# oldest entry (newest-first index 7) is bottom row.
click_rel() { xdotool mousemove $(($WX + $1)) $(($WY + $2)) click 1; sleep "${3:-1}"; }
last_offset() {
    grep "$2" "$1" | tail -1 | sed -n 's/.*offset=\([0-9]*\).*/\1/p'
}

start_photos() { # $1 mode
    printf 'mode = "%s"\n' "$1" > "$HOME/.config/markhor/theme.toml"
    : > "$TMPDIR/session.log"
    markhor-session >"$TMPDIR/session.log" 2>&1 &
    SES_PID=$!
    sleep 5
    grep -q "SESSION_STARTED" "$TMPDIR/session.log" || fail "session did not start ($1)"
    : > "$TMPDIR/photos.log"
    MARKHOR_PHOTOS_GEOMETRY=110,70,980,620 markhor-photos >"$TMPDIR/photos.log" 2>&1 &
    PHO_PID=$!
    sleep 3
    grep -q "PHOTOS_READY photos=1" "$TMPDIR/photos.log" \
      || fail "photos did not start ($1): $(tail -3 "$TMPDIR/photos.log")"
    PWID=$(xdotool search --class markhor-photos | head -1)
    [ -n "$PWID" ] || PWID=$(xdotool search --name "^Photos$" | head -1)
    [ -n "$PWID" ] || fail "photos window not found ($1)"
    WX=$(xwininfo -id "$PWID" | awk '/Absolute upper-left X/ {print $4}')
    WY=$(xwininfo -id "$PWID" | awk '/Absolute upper-left Y/ {print $4}')
    # Open the photo, then the Edit panel.
    click_rel 306 126 1
    click_rel 772 30 1.5
    echo "HISTORY_WINDOW x=$WX y=$WY list_y=462 visible=3 track_x=969 max=5"
    sleep 1
}

run_mode() { # $1 mode, $2 shot
    start_photos "$1"
    # Wheel outside the list scrolls nothing.
    xdotool mousemove $(($WX + 400)) $(($WY + 300))
    xdotool click 4; sleep 0.5
    N=$(grep -c "^PHOTOS_HIST_SCROLL " "$TMPDIR/photos.log" || true)
    [ "$N" = "0" ] || fail "wheel outside list scrolled ($N, $1)"
    # Wheel over the list: 3 rows/notch to offset 3.
    xdotool mousemove $(($WX + 850)) $(($WY + 505))
    xdotool click 4; sleep 0.8
    WOFF=$(last_offset "$TMPDIR/photos.log" "^PHOTOS_HIST_SCROLL offset=")
    [ "$WOFF" = "3" ] || fail "wheel to offset 3 (offset=$WOFF, $1)"
    grep -q "^PHOTOS_HIST_SCROLL offset=3 max=5 items=8$" \
      "$TMPDIR/photos.log" || fail "wheel max/items ($1)"
    echo "GUI_HIST_WHEEL_OK $1 offset=3 max=5"
    # Drag the thumb to the bottom: offset reaches max
    # 5, oldest entry painted as the bottom row.
    THUMB_Y=$(python3 -c "
max_off = 5
thumb_h = max(28, 86 * 3 // (max_off + 3))
print(462 + (86 - thumb_h) * 3 // max_off + 10)")
    xdotool mousemove $(($WX + 972)) $(($WY + $THUMB_Y)) mousedown 1; sleep 0.5
    grep -q "PHOTOS_HIST_SB_DRAG_BEGIN offset=3 max=5 " \
      "$TMPDIR/photos.log" || fail "drag begin at 3, no jump ($1)"
    xdotool mousemove $(($WX + 972)) $(($WY + 560)); sleep 0.4
    xdotool mouseup 1; sleep 0.8
    grep -q "^PHOTOS_HIST_SB_DRAG_END offset=5 max=5" \
      "$TMPDIR/photos.log" || fail "drag end at max 5 ($1)"
    sh scripts/ov-capture.sh "$OUT/$2" || fail "capture ($1)"
    echo "GUI_HIST_SB_DRAG_OK $1 offset=max=5 oldest-row=3"
    # Track click above the thumb pages back a page
    # (3 rows: max 5 -> 2).
    click_rel 972 470 1
    TOFF=$(last_offset "$TMPDIR/photos.log" "^PHOTOS_HIST_SB_TRACK offset=")
    [ "$TOFF" = "2" ] \
      || fail "track page back (5 -> $TOFF, $1)"
    # Wheel clamps at both ends: down past max, up
    # past the top.
    xdotool mousemove $(($WX + 850)) $(($WY + 505))
    xdotool click --repeat 2 --delay 60 4; sleep 0.8
    WBOT=$(last_offset "$TMPDIR/photos.log" "^PHOTOS_HIST_SCROLL offset=")
    [ "$WBOT" = "5" ] || fail "wheel clamps at bottom (offset=$WBOT, $1)"
    xdotool click --repeat 3 --delay 60 5; sleep 0.8
    WTOP=$(last_offset "$TMPDIR/photos.log" "^PHOTOS_HIST_SCROLL offset=")
    [ "$WTOP" = "0" ] || fail "wheel clamps at top (offset=$WTOP, $1)"
    echo "GUI_HIST_TRACK_OK $1 page-back clamped-both-ends"
    kill_pid "$PHO_PID"; PHO_PID=""; sleep 0.5
    stop_session
}

run_mode light "light-photos-history.png"
run_mode dark "dark-photos-history.png"

python3 - <<'PYEOF' || fail "screenshots missing/identical"
import glob, hashlib
files = sorted(glob.glob("docs/screenshots/v0.0.103/*.png"))
assert len(files) == 2, files
hashes = {hashlib.md5(open(f, "rb").read()).hexdigest() for f in files}
assert len(hashes) == 2, "duplicate screenshots"
print("V103_SHOTS_OK", len(files))
PYEOF
python3 scripts/audit-broken-spaces.py "$OUT" || fail "broken spaces audit"
echo "V103_PROOF_OK"
