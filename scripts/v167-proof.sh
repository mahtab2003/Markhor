#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# v167-proof.sh — v0.0.167 proof. The Files sidebar
# did not scroll: paint_sidebar truncated Pinned /
# Smart Folders / removable mounts at y > h-150 and
# Tags at y > h-40 while still painting the
# Locations/Tags headers, so ~5 pinned favourites
# exhausted the sidebar at client h~572 — Smart
# Folders and Tags got zero rows and tag filtering
# (sidebar-only) was unreachable; a wheel over the
# sidebar scrolled the main grid. Now Favourites
# stays fixed and Pinned -> Smart Folders ->
# Locations -> Tags scroll in px (wheel, draggable
# gutter thumb, track click, PageUp/PageDown —
# Up/Down/Home/End keep grid selection), pinning a
# favourite reveals its row.
#
# Deterministic gate: GUI under Xvfb 1280x720, seeded
# scratch HOME (8 pinned favourites + 4 smart
# folders + 4 tags overflow), light+dark, default +
# font_size 17, real wheel/drag/track/keyboard
# scrolling to the bottom rows, last-tag (Work)
# click applies the tag filter, pin-reveal.
# Captures docs/screenshots/v0.0.167/. PID-scoped
# cleanup. Natural scrolling is the default token:
# wheel button 4 moves down, button 5 up (the Files
# grid/Quick Peek convention).
set -e
cd "$(dirname "$0")/.."
export PATH="$HOME/.cargo/bin:$PWD/target/apt-tools/root/usr/bin:$PATH"
export LD_LIBRARY_PATH="$PWD/target/apt-tools/root/usr/lib/x86_64-linux-gnu${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}"
export CARGO_BUILD_JOBS=2 LIBRARY_PATH="$PWD/tools/lib"
export TMPDIR="$PWD/target/tmp-build"; mkdir -p "$TMPDIR"
cargo build 2>/dev/null
cargo build --examples 2>/dev/null
export PATH="$PWD/target/debug:$PATH"
OUT=docs/screenshots/v0.0.167
mkdir -p "$OUT"; rm -f "$OUT"/*.png "$OUT"/exclusions.json
. "$(dirname "$0")/proof-common.sh"
export HOME="$PWD/target/v167-home-$RUN_ID"
export TMPDIR="$PWD/target/v167-tmp-$RUN_ID"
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
    echo "V167_FAIL: $1"
    tail -30 "$TMPDIR/session.log" 2>/dev/null || true
    tail -30 "$TMPDIR/files.log" 2>/dev/null || true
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
    if [ -z "${V167_KEEP:-}" ]; then
        rm -rf "$LOCKDIR" "$HOME" "$TMPDIR" 2>/dev/null || true
    else
        echo "V167_KEEP tmp=$TMPDIR home=$HOME"
        rm -rf "$LOCKDIR" 2>/dev/null || true
    fi
}
trap cleanup EXIT

python3 - <<'PYEOF' || fail "seed files store"
import json, os
home = os.environ["HOME"]
pinned = []
for i in range(1, 9):
    d = os.path.join(home, "Pinned", "pin%02d" % i)
    os.makedirs(d)
    open(os.path.join(d, "inside-%02d.txt" % i), "w").write("pinned %d\n" % i)
    pinned.append(d)
os.makedirs(os.path.join(home, "zzz-pin-target"))
tags = {}
for tag in ("Red", "Blue", "Green", "Work"):
    name = "%s-notes.txt" % tag.lower()
    open(os.path.join(home, name), "w").write("%s tagged\n" % tag)
    tags[os.path.join(home, name)] = [tag]
json.dump({"favourites": pinned, "tags": tags},
          open(os.path.join(home, ".local/share/markhor/files.json"), "w"))
smart = ["Recent notes", "Big downloads", "Pictures 2026", "Work files"]
with open(os.path.join(home, ".config/markhor/files-smart-folders.toml"), "w") as f:
    f.write("smart_names = [%s]\n" % ", ".join('"%s"' % n for n in smart))
    f.write('smart_queries = ["notes", "download", "2026", "work"]\n')
    f.write("smart_scopes = [%s]\n" % ", ".join('"%s"' % home for _ in smart))
    f.write("smart_everywhere = [true, true, true, true]\n")
    f.write('smart_tags = ["", "", "", "Work"]\n')
print("V167_SEED_OK pinned=8 smart=4 tags=4")
PYEOF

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
    WID=$(xdotool search --class Markhor-files | head -1)
    [ -n "$WID" ] || WID=$(xdotool search --class markhor-files | head -1)
    [ -n "$WID" ] || fail "files window not found"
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
start_files() {
    : > "$TMPDIR/files.log"
    MARKHOR_FILES_GEOMETRY=190,60,900,572 markhor-files "$HOME" >"$TMPDIR/files.log" 2>&1 &
    APP_PID=$!
    wait_log "$TMPDIR/files.log" "FILES_READY" "files did not start"
    sleep 1
    win_xy
}
# Parse the last FILES_SIDEBAR / FILES_TEXT line into
# shell vars (S_*, T_*).
log_vars() {
    eval "$(python3 - "$TMPDIR/files.log" <<'PYEOF'
import re, sys
last = {}
for l in open(sys.argv[1], errors="replace"):
    for key in ("FILES_SIDEBAR", "FILES_TEXT"):
        if l.startswith(key + " "):
            last[key] = dict((k, int(v)) for k, v in re.findall(r"(\w+)=(-?\d+)", l))
for key, pre in (("FILES_SIDEBAR", "S"), ("FILES_TEXT", "T")):
    for k, v in last.get(key, {}).items():
        print("%s_%s=%d" % (pre, k.upper(), v))
PYEOF
)"
}
check_sidebar() { # $1 tag $2 expected offset (-1 = max)
    log_vars
    python3 - "$1" "$2" "$S_PINNED" "$S_SMART" "$S_TAGS" "$S_TOP" "$S_VIEW_H" \
        "$S_CONTENT_H" "$S_MAX_OFF" "$S_OFFSET" "$S_THUMB_Y" "$S_THUMB_H" \
        "$S_GRID_SCROLL" <<'PYEOF' || fail "sidebar geometry ($1)"
import sys
tag, want = sys.argv[1], int(sys.argv[2])
pinned, smart, tags, top, view, content, max_off, off, ty, th, grid = (
    int(sys.argv[i]) for i in range(3, 14))
assert pinned >= 8 and smart == 4 and tags == 4, (pinned, smart, tags)
assert content > view and max_off == content - view, (content, view, max_off)
assert 0 <= off <= max_off, off
if want >= 0:
    assert off == want, (off, want)
else:
    assert off == max_off, (off, max_off)
# The grid never scrolled while the sidebar did.
assert grid == 0, grid
# Thumb inside the track, at the bottom when scrolled
# to the end (last rows reachable), at top at offset 0.
assert top <= ty and ty + th <= top + view, (ty, th, top, view)
if off == max_off:
    assert ty + th == top + view, (ty, th)
if off == 0:
    assert ty == top, ty
print("GUI_FILES_SIDEBAR_OK %s pinned=%d smart=%d view_h=%d content_h=%d "
      "max_off=%d offset=%d thumb=%d+%d grid_scroll=%d"
      % (tag, pinned, smart, view, content, max_off, off, ty, th, grid))
PYEOF
}
wheel_sidebar() { # $1 button $2 notches (natural: 4=down 5=up)
    i=0
    while [ $i -lt "$2" ]; do
        xdotool mousemove $(($WX + 100)) $(($WY + 400)) click "$1"
        sleep 0.3; i=$((i + 1))
    done
    sleep 1
}
click_last_tag() { # Work row centre at max offset
    log_vars
    click_rel 100 $((S_TOP + S_VIEW_H - 18)) 1
    grep -q 'FILES_TAG_FILTER tag=Some("Work")' "$TMPDIR/files.log" \
        || fail "last tag click did not apply Work filter"
    echo "GUI_FILES_LAST_TAG_OK tag=Work"
}

# Light, default text: sidebar overflow + scrolling.
rm -f "$CFG/metrics.toml"
start_session light
start_files
check_sidebar light-top 0
shot light-sidebar-top.png
wheel_sidebar 4 4
grep -q "FILES_SIDE_SCROLL" "$TMPDIR/files.log" || fail "wheel did not scroll sidebar"
check_sidebar light-bottom -1
shot light-sidebar-scrolled.png
click_last_tag
shot light-sidebar-last-tag.png
# Clear the filter (same row), wheel back to top.
log_vars
click_rel 100 $((S_TOP + S_VIEW_H - 18)) 1
grep -q 'FILES_TAG_FILTER tag=None' "$TMPDIR/files.log" \
    || fail "last tag re-click did not clear filter"
wheel_sidebar 5 4
check_sidebar light-back-top 0
# Thumb drag: grab the thumb, drag down, release.
log_vars
xdotool mousemove $(($WX + S_TRACK_X + 3)) $(($WY + S_THUMB_Y + S_THUMB_H / 2)) mousedown 1
sleep 0.5
xdotool mousemove $(($WX + S_TRACK_X + 3)) $(($WY + S_TOP + S_VIEW_H / 2))
sleep 0.5
xdotool mouseup 1
sleep 1
grep -q "FILES_SIDE_SB_DRAG_END" "$TMPDIR/files.log" || fail "thumb drag did not end"
log_vars
[ "$S_OFFSET" -gt 0 ] || fail "thumb drag did not scroll (offset=$S_OFFSET)"
echo "GUI_FILES_SIDE_DRAG_OK offset=$S_OFFSET max=$S_MAX_OFF"
shot light-sidebar-drag.png
# Track click above the thumb pages back up.
click_rel $((S_TRACK_X + 3)) $((S_TOP + 4)) 1
grep -q "FILES_SIDE_SB_TRACK" "$TMPDIR/files.log" || fail "track click did not page"
log_vars
echo "GUI_FILES_SIDE_TRACK_OK offset=$S_OFFSET max=$S_MAX_OFF"
# Keyboard: PageDown pages the sidebar (Up/Down keep
# grid selection), clamped at both ends.
xdotool windowactivate --sync "$WID" 2>/dev/null || true
click_rel 850 500 1
xdotool key Next; sleep 1
log_vars
check_sidebar light-key-pagedown "$S_VIEW_H"
xdotool key Next; sleep 1
check_sidebar light-key-pagedown-end -1
xdotool key Prior; sleep 1
log_vars
[ "$S_OFFSET" -lt "$S_MAX_OFF" ] || fail "PageUp did not scroll up"
echo "GUI_FILES_SIDE_KEY_OK offset=$S_OFFSET max=$S_MAX_OFF"
xdotool key Prior; sleep 1
check_sidebar light-key-pageup-top 0
# Pin-reveal: scroll to the bottom, select the
# zzz-pin-target folder (2nd grid row, 2nd cell;
# Favourite it — its Pinned row (index 8, above the
# fold from the bottom) is revealed.
wheel_sidebar 4 4
check_sidebar light-pre-pin-bottom -1
click_rel 398 338 1
log_vars
click_rel $((206 + T_NEW_FOLDER_BTN_W + 12 + T_FAVOURITE_BTN_W / 2)) 61 1
grep -q "FILES_FAVOURITE .*zzz-pin-target state=on" "$TMPDIR/files.log" \
    || fail "pinning zzz-pin-target failed"
grep -q "FILES_SIDE_REVEAL index=8" "$TMPDIR/files.log" \
    || fail "pin did not reveal its row"
log_vars
[ "$S_PINNED" -eq 9 ] || fail "pinned count after pin ($S_PINNED)"
[ "$S_OFFSET" -lt "$S_MAX_OFF" ] || fail "reveal did not scroll up (offset=$S_OFFSET)"
echo "GUI_FILES_SIDE_REVEAL_OK offset=$S_OFFSET max=$S_MAX_OFF pinned=$S_PINNED"
shot light-sidebar-revealed.png
# Unpin again so later phases keep the seed shape.
click_rel $((206 + T_NEW_FOLDER_BTN_W + 12 + T_FAVOURITE_BTN_W / 2)) 61 1
grep -q "FILES_FAVOURITE .*zzz-pin-target state=off" "$TMPDIR/files.log" \
    || fail "unpinning zzz-pin-target failed"
stop_app

# Light, font_size 17: overflow + bottom rows.
printf 'font_size = 17.0\n' > "$CFG/metrics.toml"
start_files
check_sidebar light-large-top 0
shot light-sidebar-large.png
wheel_sidebar 4 4
check_sidebar light-large-bottom -1
shot light-sidebar-large-scrolled.png
stop_app
rm -f "$CFG/metrics.toml"
stop_session

# Dark, default: scrolled sidebar + last tag.
start_session dark
start_files
wheel_sidebar 4 4
check_sidebar dark-bottom -1
shot dark-sidebar-scrolled.png
click_last_tag
shot dark-sidebar-last-tag.png
stop_app

# Dark, font_size 17: sidebar top with thumb.
printf 'font_size = 17.0\n' > "$CFG/metrics.toml"
start_files
check_sidebar dark-large-top 0
shot dark-sidebar-large.png
stop_app
rm -f "$CFG/metrics.toml"
stop_session

python3 - <<'PYEOF' || fail "screenshots missing/identical"
import glob, hashlib
files = sorted(glob.glob("docs/screenshots/v0.0.167/*.png"))
assert len(files) == 10, files
hashes = {hashlib.md5(open(f, "rb").read()).hexdigest() for f in files}
assert len(hashes) == 10, "duplicate screenshots"
print("V167_SHOTS_OK", len(files))
PYEOF
python3 scripts/audit-broken-spaces.py "$OUT" || fail "broken spaces audit"
echo "V167_PROOF_OK"
