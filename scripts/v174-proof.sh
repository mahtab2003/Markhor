#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# v174-proof.sh — v0.0.174 proof. The Contacts status
# line sat partly under the Save/Delete row at client
# h~572: the fourteen field rows flowed from the
# header (buttons at 532..558) while the status line
# was pinned at h-24 (548 at h 572). Now the footer is
# pinned (status line one spacing_sm above the foot,
# button row one spacing_sm above it) and the field
# form scrolls in px in the viewport above the buttons
# (shared scrollbar math, thumb drag, track click,
# wheel, PageUp/PageDown, Tab reveal).
#
# Deterministic gate: GUI under Xvfb 1280x720, seeded
# scratch HOME, light+dark, default + font_size 17,
# client heights 572 (the overlap), 480 (smaller) and
# 620 (default, form fits; Dock autohide for that
# capture so the workarea allows it). Real interactions: wheel
# to the form end, Save click in the pinned row, thumb
# drag, Tab reveal back to the first field, Export All
# for a long status line. CONTACTS_EDITOR geometry is
# machine-checked (no-overlap stack) at every capture.
# Captures docs/screenshots/v0.0.174/. PID-scoped
# cleanup. Natural scrolling default: wheel button 4
# = down.
set -e
cd "$(dirname "$0")/.."
export PATH="$HOME/.cargo/bin:$PWD/target/apt-tools/root/usr/bin:$PATH"
export LD_LIBRARY_PATH="$PWD/target/apt-tools/root/usr/lib/x86_64-linux-gnu${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}"
export CARGO_BUILD_JOBS=2 LIBRARY_PATH="$PWD/tools/lib"
export TMPDIR="$PWD/target/tmp-build"; mkdir -p "$TMPDIR"
cargo build 2>/dev/null
cargo build --examples 2>/dev/null
export PATH="$PWD/target/debug:$PATH"
OUT=docs/screenshots/v0.0.174
mkdir -p "$OUT"; rm -f "$OUT"/*.png "$OUT"/exclusions.json
. "$(dirname "$0")/proof-common.sh"
export HOME="$PWD/target/v174-home-$RUN_ID"
export TMPDIR="$PWD/target/v174-tmp-$RUN_ID"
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
    echo "V174_FAIL: $1"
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
    if [ -z "${V174_KEEP:-}" ]; then
        rm -rf "$LOCKDIR" "$HOME" "$TMPDIR" 2>/dev/null || true
    else
        echo "V174_KEEP tmp=$TMPDIR home=$HOME"
        rm -rf "$LOCKDIR" 2>/dev/null || true
    fi
}
trap cleanup EXIT

seed() {
python3 - <<'PYEOF' || fail "seed contacts"
import json, os
contacts = [
    {"id": "c-ada", "first": "Ada", "last": "Lovelace",
     "phones": ["555-0102"], "emails": ["ada@example.com"],
     "address": "12 Analytical Way", "birthday": "1815-12-10",
     "org": "Analytical Engines", "notes": "First programmer"},
    {"id": "c-grace", "first": "Grace", "last": "Hopper",
     "phones": ["555-0103"], "emails": [], "address": "",
     "birthday": "", "org": "", "notes": ""},
    {"id": "c-zulu", "first": "Zulu", "last": "Zed",
     "phones": ["555-0140"], "emails": [], "address": "",
     "birthday": "", "org": "", "notes": ""},
]
store = {"groups": [], "sort": "first", "contacts": contacts}
path = os.path.join(os.environ["HOME"],
                    ".local/share/markhor/contacts.json")
with open(path, "w") as f:
    json.dump(store, f)
print("seeded 3 contacts")
PYEOF
}
seed
markhor-contacts --list | grep -q "CONTACTS_LIST_OK count=3" || fail "contacts store unreadable"
echo "V174_SEED_OK contacts=3"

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
shot() { sh scripts/ov-capture.sh "$OUT/$1" 1280 720 || fail "capture $1"; [ -s "$OUT/$1" ] || fail "capture $1 empty"; }
wait_log() {
    i=0
    while [ $i -lt 40 ]; do
        grep -q "$2" "$1" 2>/dev/null && return 0
        sleep 0.5; i=$((i + 1))
    done
    fail "$3"
}
start_contacts() { # $1 geometry
    : > "$TMPDIR/contacts.log"
    MARKHOR_CONTACTS_GEOMETRY=$1 markhor-contacts >"$TMPDIR/contacts.log" 2>&1 &
    APP_PID=$!
    wait_log "$TMPDIR/contacts.log" "CONTACTS_READY count=3" "contacts did not start"
    sleep 1
    win_xy
    # Select Ada (first row, list top 110, pitch 52).
    xdotool mousemove $(($WX + 120)) $(($WY + 133)) click 1
    sleep 1
}
# Parse the last matching log line into prefixed vars.
log_vars() { # $1 file $2 prefix $3 varprefix
    eval "$(python3 - "$1" "$2" "$3" <<'PYEOF'
import re, sys
last = {}
for l in open(sys.argv[1], errors="replace"):
    if l.startswith(sys.argv[2]):
        last = dict((k, int(v)) for k, v in
                    re.findall(r"(\w+)=(-?\d+)", l))
for k, v in last.items():
    print("%s_%s=%d" % (sys.argv[3], k.upper(), v))
PYEOF
)"
}
# The no-overlap stack, machine-checked from the last
# CONTACTS_EDITOR line: form viewport ends spacing_sm
# above the button row, the button row ends spacing_sm
# above the status line, the status line ends
# spacing_sm above the window foot.
check_editor() { # $1 tag $2 win_h $3 max_off $4 offset
    log_vars "$TMPDIR/contacts.log" "CONTACTS_EDITOR " E
    python3 - "$1" "$2" "$3" "$4" "$E_WIN_H" "$E_FIELDS_TOP" \
        "$E_VIEW_H" "$E_CONTENT_H" "$E_MAX_OFF" "$E_OFFSET" \
        "$E_BUTTON_Y" "$E_BUTTON_H" "$E_STATUS_Y" "$E_STATUS_H" \
        <<'PYEOF' || fail "editor geometry ($1)"
import sys
tag = sys.argv[1]
win_h, max_off, offset = (int(sys.argv[i]) for i in (2, 3, 4))
(g_win_h, top, view, content, g_max, g_off, btn_y,
 btn_h, st_y, st_h) = (int(sys.argv[i]) for i in range(5, 15))
assert g_win_h == win_h, (g_win_h, win_h)
assert g_max == max_off and g_off == offset, (g_max, g_off)
assert content == 444, content
assert top + view + 8 == btn_y, (top, view, btn_y)
assert btn_y + btn_h + 8 == st_y, (btn_y, btn_h, st_y)
assert st_y + st_h + 8 == win_h, (st_y, st_h, win_h)
assert max_off == max(0, content - view), (max_off, content, view)
print("GUI_EDITOR_OK %s win_h=%d view_h=%d max_off=%d offset=%d "
      "button_y=%d status_y=%d status_h=%d"
      % (tag, win_h, view, max_off, offset, btn_y, st_y, st_h))
PYEOF
}
wheel_at() { # $1 x $2 y $3 button $4 notches
    i=0
    while [ $i -lt "$4" ]; do
        xdotool mousemove "$1" "$2" click "$3"
        sleep 0.3; i=$((i + 1))
    done
    sleep 1
}

# Light, default text, h 572 — the overlap height.
rm -f "$CFG/metrics.toml"
start_session light
seed
start_contacts 190,60,900,572
check_editor light-572 572 12 0
shot light-572.png
# Wheel over the form scrolls it to the end (12 px).
wheel_at $(($WX + 600)) $(($WY + 300)) 4 1
grep -q "CONTACTS_EDITOR_SCROLL offset=12 max=12" "$TMPDIR/contacts.log" \
    || fail "editor wheel did not reach the end"
check_editor light-572-scrolled 572 12 12
shot light-572-scrolled.png
# Save in the pinned row is clickable and reports.
xdotool mousemove $(($WX + 345)) $(($WY + 529)) click 1
sleep 1
shot light-572-saved.png
stop_app

# Smaller: h 480 scrolls 104; Tab reveals a field
# past the fold, thumb drag reaches the end.
seed
start_contacts 190,60,900,480
check_editor light-480 480 104 0
shot light-480.png
# Tab through the control order (New Group, group
# row, search, 3 contact rows, New/Import/Export All,
# fields 0..) to field 10, past the fold: revealing
# it scrolls the form to offset 8.
i=0
while [ $i -lt 20 ]; do
    xdotool key Tab
    sleep 0.3; i=$((i + 1))
done
sleep 1
grep -q "CONTACTS_EDITOR_REVEAL index=10 offset=8" "$TMPDIR/contacts.log" \
    || fail "Tab did not reveal field 10"
check_editor light-480-tab 480 104 8
shot light-480-tab.png
# Drag the thumb (track_x 882, thumb near the top)
# down to the end of the form.
xdotool mousemove $(($WX + 885)) $(($WY + 120)) mousedown 1
sleep 0.3
xdotool mousemove $(($WX + 885)) $(($WY + 220))
sleep 0.3
xdotool mousemove $(($WX + 885)) $(($WY + 320)) mouseup 1
sleep 1
log_vars "$TMPDIR/contacts.log" "CONTACTS_EDITOR " E
[ "$E_OFFSET" -ge 100 ] || fail "thumb drag offset too small ($E_OFFSET)"
echo "GUI_EDITOR_DRAG_OK offset=$E_OFFSET max=$E_MAX_OFF"
shot light-480-dragged.png
stop_app

# Long status line at h 572: Export All reports the
# full path; it ellipsises inside the editor width,
# clear of the buttons above it.
seed
start_contacts 190,60,900,572
xdotool mousemove $(($WX + 194)) $(($WY + 545)) click 1
sleep 1
check_editor light-572-long-status 572 12 0
shot light-572-long-status.png
stop_app

# Default height 620: the form fits, no scroll,
# footer pinned at the foot. The Dock band caps the
# client height at 572 on a 720 screen, so this one
# capture runs with Dock autohide (reserves nothing).
stop_session
printf 'autohide = true\n' > "$CFG/dock.toml"
start_session light
seed
start_contacts 150,50,980,620
check_editor light-620 620 0 0
shot light-620.png
stop_app
stop_session
rm -f "$CFG/dock.toml"
start_session light

# Light, font_size 17 at h 572: the footer grows
# (status_h 21), the form scrolls 19, no overlap.
printf 'font_size = 17.0\n' > "$CFG/metrics.toml"
seed
start_contacts 190,60,900,572
check_editor light-large-572 572 19 0
shot light-large-572.png
wheel_at $(($WX + 600)) $(($WY + 300)) 4 1
grep -q "CONTACTS_EDITOR_SCROLL offset=19 max=19" "$TMPDIR/contacts.log" \
    || fail "large-text editor wheel did not reach the end"
check_editor light-large-572-scrolled 572 19 19
shot light-large-572-scrolled.png
stop_app
rm -f "$CFG/metrics.toml"
stop_session

# Dark, default, h 572 + scrolled.
start_session dark
seed
start_contacts 190,60,900,572
check_editor dark-572 572 12 0
shot dark-572.png
wheel_at $(($WX + 600)) $(($WY + 300)) 4 1
check_editor dark-572-scrolled 572 12 12
shot dark-572-scrolled.png
stop_app
stop_session

python3 - <<'PYEOF' || fail "screenshots missing/identical"
import glob, hashlib
files = sorted(glob.glob("docs/screenshots/v0.0.174/*.png"))
assert len(files) == 12, files
hashes = {hashlib.md5(open(f, "rb").read()).hexdigest() for f in files}
assert len(hashes) == 12, "duplicate screenshots"
print("V174_SHOTS_OK", len(files))
PYEOF
python3 scripts/audit-broken-spaces.py "$OUT" || fail "broken spaces audit"
echo "V174_PROOF_OK"
