#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# v171-proof.sh — v0.0.171 proof. The Contacts groups
# list painted unbounded from y=36 and pushed the
# search field and contact list down: at client h~572
# twelve groups left zero contact rows and fifteen
# ran the search field over the bottom buttons; the
# group-name label was drawn unbounded over the count.
# Now the rows scroll in px inside a capped viewport
# (wheel, draggable gutter thumb, track click,
# PageUp/PageDown), the search field, contact list and
# bottom buttons stay fixed and clear, selecting the
# last (long-named, ellipsised) group filters to its
# member, and creating a group reveals its row.
#
# Deterministic gate: GUI under Xvfb 1280x720,
# seeded scratch HOME with 14 real groups (a contact
# in each; the last group name is long), light+dark,
# default + font_size 17, real wheel/drag/track/
# keyboard scrolling to the last group. Captures
# docs/screenshots/v0.0.171/. PID-scoped cleanup.
# Natural scrolling is the default token: wheel
# button 4 moves down, button 5 up (the
# Files/Notes/Contacts sidebar convention).
set -e
cd "$(dirname "$0")/.."
export PATH="$HOME/.cargo/bin:$PWD/target/apt-tools/root/usr/bin:$PATH"
export LD_LIBRARY_PATH="$PWD/target/apt-tools/root/usr/lib/x86_64-linux-gnu${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}"
export CARGO_BUILD_JOBS=2 LIBRARY_PATH="$PWD/tools/lib"
export TMPDIR="$PWD/target/tmp-build"; mkdir -p "$TMPDIR"
cargo build 2>/dev/null
cargo build --examples 2>/dev/null
export PATH="$PWD/target/debug:$PATH"
OUT=docs/screenshots/v0.0.171
mkdir -p "$OUT"; rm -f "$OUT"/*.png "$OUT"/exclusions.json
. "$(dirname "$0")/proof-common.sh"
export HOME="$PWD/target/v171-home-$RUN_ID"
export TMPDIR="$PWD/target/v171-tmp-$RUN_ID"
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
    echo "V171_FAIL: $1"
    tail -30 "$TMPDIR/session.log" 2>/dev/null || true
    tail -30 "$TMPDIR/contacts.log" 2>/dev/null || true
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
    if [ -z "${V171_KEEP:-}" ]; then
        rm -rf "$LOCKDIR" "$HOME" "$TMPDIR" 2>/dev/null || true
    else
        echo "V171_KEEP tmp=$TMPDIR home=$HOME"
        rm -rf "$LOCKDIR" 2>/dev/null || true
    fi
}
trap cleanup EXIT

seed() {
python3 - <<'PYEOF' || fail "seed groups"
import json, os
groups, contacts = [], []
for i in range(1, 15):
    cid = "c-%02d" % i
    name = ("Group 14 Extremely Long Group Name That Overflows"
            if i == 14 else "Group %02d" % i)
    groups.append({"name": name, "members": [cid]})
    contacts.append({"id": cid,
                     "first": "Zulu" if i == 14 else "Person",
                     "last": "%02d" % i,
                     "phones": ["555-01%02d" % i], "emails": [],
                     "address": "", "birthday": "", "org": "",
                     "notes": ""})
store = {"groups": groups, "sort": "first", "contacts": contacts}
path = os.path.join(os.environ["HOME"],
                    ".local/share/markhor/contacts.json")
with open(path, "w") as f:
    json.dump(store, f)
print("seeded 14 groups, 14 contacts")
PYEOF
}
seed
markhor-contacts --list | grep -q "CONTACTS_LIST_OK count=14" || fail "contacts store unreadable"
echo "V171_SEED_OK groups=14 contacts=14"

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
    WID=$(xdotool search --class Markhor-contacts | head -1)
    [ -n "$WID" ] || WID=$(xdotool search --class markhor-contacts | head -1)
    [ -n "$WID" ] || fail "contacts window not found"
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
start_contacts() {
    : > "$TMPDIR/contacts.log"
    MARKHOR_CONTACTS_GEOMETRY=190,60,900,572 markhor-contacts >"$TMPDIR/contacts.log" 2>&1 &
    APP_PID=$!
    wait_log "$TMPDIR/contacts.log" "CONTACTS_READY count=14 groups=14" "contacts did not start"
    sleep 1
    win_xy
}
# Parse the last CONTACTS_GROUPS line into S_* vars.
log_vars() {
    eval "$(python3 - "$TMPDIR/contacts.log" <<'PYEOF'
import re, sys
last = {}
for l in open(sys.argv[1], errors="replace"):
    if l.startswith("CONTACTS_GROUPS "):
        last = dict((k, int(v)) for k, v in re.findall(r"(\w+)=(-?\d+)", l))
for k, v in last.items():
    print("S_%s=%d" % (k.upper(), v))
PYEOF
)"
}
check_groups() { # $1 tag $2 expected offset (-1 = max) $3 groups
    log_vars
    python3 - "$1" "$2" "$3" "$S_GROUPS" "$S_ROWS" "$S_TOP" "$S_VIEW_H" \
        "$S_CONTENT_H" "$S_MAX_OFF" "$S_OFFSET" "$S_THUMB_Y" "$S_THUMB_H" \
        "$S_SEARCH_Y" "$S_LIST_TOP" <<'PYEOF' || fail "groups geometry ($1)"
import sys
tag, want, groups = sys.argv[1], int(sys.argv[2]), int(sys.argv[3])
got, rows, top, view, content, max_off, off, ty, th, search_y, list_top = (
    int(sys.argv[i]) for i in range(4, 15))
assert got == groups and rows == groups + 1, (got, rows, groups)
assert content == rows * 30, content
assert (top, view, search_y, list_top) == (36, 226, 266, 306), \
    (top, view, search_y, list_top)
assert content > view and max_off == content - view, (content, view, max_off)
# Search/list fixed below the viewport, clear of the
# bottom buttons (h-40=532) at h=572.
assert list_top < 572 - 104, list_top
assert 0 <= off <= max_off, off
if want >= 0:
    assert off == want, (off, want)
else:
    assert off == max_off, (off, max_off)
assert top <= ty and ty + th <= top + view, (ty, th, top, view)
if off == max_off:
    assert ty + th == top + view, (ty, th)
    # Last row bottom exactly at the viewport foot.
    assert (rows - 1) * 30 + 30 - off == view
if off == 0:
    assert ty == top, ty
print("GUI_CONTACTS_GROUPS_OK %s groups=%d view_h=%d content_h=%d "
      "max_off=%d offset=%d search_y=%d list_top=%d thumb=%d+%d"
      % (tag, groups, view, content, max_off, off, search_y, list_top, ty, th))
PYEOF
}
wheel_groups() { # $1 button $2 notches (natural: 4=down 5=up)
    i=0
    while [ $i -lt "$2" ]; do
        xdotool mousemove $(($WX + 120)) $(($WY + 150)) click "$1"
        sleep 0.3; i=$((i + 1))
    done
    sleep 1
}
click_last_group() { # last group row at max offset
    log_vars
    click_rel 120 $((S_TOP + S_VIEW_H - 17)) 1
}

# Light, default text: list overflow + scrolling,
# search/list/buttons fixed below it.
rm -f "$CFG/metrics.toml"
start_session light
start_contacts
check_groups light-top 0 14
shot light-groups-top.png
wheel_groups 4 3
grep -q "CONTACTS_GROUPS_SCROLL" "$TMPDIR/contacts.log" || fail "wheel did not scroll list"
check_groups light-bottom -1 14
shot light-groups-scrolled.png
# Select the last group: its long name ellipsises
# clear of the count, and the list filters to its
# one member (Zulu 14).
click_last_group
grep -q "CONTACTS_GROUP_SELECT name=Group 14 Extremely Long" "$TMPDIR/contacts.log" \
    || fail "last group select did not fire"
check_groups light-selected -1 14
shot light-groups-selected.png
echo "GUI_CONTACTS_SELECT_OK"
# Wheel back to top, then PageDown/PageUp page the
# list by one viewport, clamped at both ends.
wheel_groups 5 3
check_groups light-back-top 0 14
xdotool windowactivate --sync "$WID" 2>/dev/null || true
click_rel 120 49 1
grep -q "CONTACTS_GROUP_SELECT name=$" "$TMPDIR/contacts.log" \
    || fail "All Contacts select did not fire"
xdotool key Next; sleep 1
check_groups light-key-end -1 14
xdotool key Next; sleep 1
check_groups light-key-clamped -1 14
xdotool key Prior; sleep 1
check_groups light-key-top 0 14
echo "GUI_CONTACTS_GROUPS_KEY_OK"
# Thumb drag: grab the thumb, drag to mid-viewport.
log_vars
xdotool mousemove $(($WX + S_TRACK_X + 3)) $(($WY + S_THUMB_Y + S_THUMB_H / 2)) mousedown 1
sleep 0.5
xdotool mousemove $(($WX + S_TRACK_X + 3)) $(($WY + S_TOP + S_VIEW_H / 2))
sleep 0.5
xdotool mouseup 1
sleep 1
grep -q "CONTACTS_GROUPS_SB_DRAG_END" "$TMPDIR/contacts.log" || fail "thumb drag did not end"
log_vars
[ "$S_OFFSET" -gt 0 ] && [ "$S_OFFSET" -lt "$S_MAX_OFF" ] \
    || fail "thumb drag did not scroll mid-list (offset=$S_OFFSET)"
echo "GUI_CONTACTS_GROUPS_DRAG_OK offset=$S_OFFSET max=$S_MAX_OFF"
shot light-groups-drag.png
# Track click above the thumb pages back up.
click_rel $((S_TRACK_X + 3)) $((S_TOP + 4)) 1
grep -q "CONTACTS_GROUPS_SB_TRACK" "$TMPDIR/contacts.log" || fail "track click did not page"
check_groups light-track-top 0 14
echo "GUI_CONTACTS_GROUPS_TRACK_OK"
# Create a group: it lands last, past the fold,
# and its row is revealed.
click_rel 240 19 1
xdotool type "Zzz Archive"; sleep 0.5
xdotool key Return; sleep 1
grep -q "CONTACTS_GROUP_NEW name=Zzz Archive" "$TMPDIR/contacts.log" \
    || fail "group create failed"
grep -q "CONTACTS_GROUPS_REVEAL index=15" "$TMPDIR/contacts.log" \
    || fail "create did not reveal the new group row"
check_groups light-created -1 15
echo "GUI_CONTACTS_CREATE_REVEAL_OK"
shot light-groups-created.png
stop_app
seed

# Light, font_size 17: overflow + bottom rows.
printf 'font_size = 17.0\n' > "$CFG/metrics.toml"
start_contacts
check_groups light-large-top 0 14
shot light-groups-large.png
wheel_groups 4 3
check_groups light-large-bottom -1 14
shot light-groups-large-scrolled.png
stop_app
rm -f "$CFG/metrics.toml"
stop_session

# Dark, default: scrolled list + last select.
start_session dark
start_contacts
wheel_groups 4 3
check_groups dark-bottom -1 14
shot dark-groups-scrolled.png
click_last_group
grep -q "CONTACTS_GROUP_SELECT name=Group 14 Extremely Long" "$TMPDIR/contacts.log" \
    || fail "dark last group select did not fire"
shot dark-groups-selected.png
stop_app
seed

# Dark, font_size 17: list top with thumb.
printf 'font_size = 17.0\n' > "$CFG/metrics.toml"
start_contacts
check_groups dark-large-top 0 14
shot dark-groups-large.png
stop_app
rm -f "$CFG/metrics.toml"
stop_session

python3 - <<'PYEOF' || fail "screenshots missing/identical"
import glob, hashlib
files = sorted(glob.glob("docs/screenshots/v0.0.171/*.png"))
assert len(files) == 10, files
hashes = {hashlib.md5(open(f, "rb").read()).hexdigest() for f in files}
assert len(hashes) == 10, "duplicate screenshots"
print("V171_SHOTS_OK", len(files))
PYEOF
python3 scripts/audit-broken-spaces.py "$OUT" || fail "broken spaces audit"
echo "V171_PROOF_OK"
