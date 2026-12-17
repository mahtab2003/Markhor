#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# v172-proof.sh — v0.0.172 proof. The Contacts editor
# heading (the selected contact's display name) was
# drawn with the unbounded appkit heading(), so a long
# name ran past the editor pane and off the window.
# Now it ellipsises inside the width beside the detail
# avatar (appkit heading_box, also used for the
# Podcasts feed title and the Fonts family name), and
# CONTACTS_HEADING logs x/max_w/used/right so the
# bound is machine-checked, not eyeballed.
#
# Deterministic gate: GUI under Xvfb 1280x720, seeded
# scratch HOME (one very-long-name contact, two short
# ones, one long-title podcast feed), light+dark,
# default + font_size 17, plus a narrow Contacts
# window. Captures docs/screenshots/v0.0.172/.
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
OUT=docs/screenshots/v0.0.172
mkdir -p "$OUT"; rm -f "$OUT"/*.png "$OUT"/exclusions.json
. "$(dirname "$0")/proof-common.sh"
export HOME="$PWD/target/v172-home-$RUN_ID"
export TMPDIR="$PWD/target/v172-tmp-$RUN_ID"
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
    echo "V172_FAIL: $1"
    tail -30 "$TMPDIR/session.log" 2>/dev/null || true
    tail -30 "$TMPDIR/contacts.log" 2>/dev/null || true
    tail -30 "$TMPDIR/podcasts.log" 2>/dev/null || true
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
    if [ -z "${V172_KEEP:-}" ]; then
        rm -rf "$LOCKDIR" "$HOME" "$TMPDIR" 2>/dev/null || true
    else
        echo "V172_KEEP tmp=$TMPDIR home=$HOME"
        rm -rf "$LOCKDIR" 2>/dev/null || true
    fi
}
trap cleanup EXIT

seed() {
python3 - <<'PYEOF' || fail "seed contacts/podcasts"
import json, os
contacts = [
    {"id": "c-long", "first": "Aaliyah",
     "last": "Alexandra Extremely Long Surname That Overflows "
             "The Editor Pane Completely And Then Some",
     "phones": ["555-0101"], "emails": [], "address": "",
     "birthday": "", "org": "", "notes": ""},
    {"id": "c-ada", "first": "Ada", "last": "Lovelace",
     "phones": ["555-0102"], "emails": [], "address": "",
     "birthday": "", "org": "", "notes": ""},
    {"id": "c-grace", "first": "Grace", "last": "Hopper",
     "phones": ["555-0103"], "emails": [], "address": "",
     "birthday": "", "org": "", "notes": ""},
]
store = {"groups": [], "sort": "first", "contacts": contacts}
base = os.path.join(os.environ["HOME"], ".local/share/markhor")
with open(os.path.join(base, "contacts.json"), "w") as f:
    json.dump(store, f)
pods = {"feeds": [{"title": "An Extremely Long Podcast Feed Title "
                             "That Would Run Under The Search Field",
                    "url": "file:///nonexistent/feed.xml"}],
        "progress": {}, "speed": 1.0, "volume": 80,
        "downloads": {}, "played": []}
with open(os.path.join(base, "podcasts.json"), "w") as f:
    json.dump(pods, f)
print("seeded 3 contacts, 1 podcast feed")
PYEOF
}
seed
markhor-contacts --list | grep -q "CONTACTS_LIST_OK count=3" || fail "contacts store unreadable"
echo "V172_SEED_OK contacts=3 feeds=1"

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
win_xy() { # $1 class
    WID=$(xdotool search --class "$1" | head -1)
    [ -n "$WID" ] || fail "window $1 not found"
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
start_contacts() { # $1 geometry
    : > "$TMPDIR/contacts.log"
    MARKHOR_CONTACTS_GEOMETRY=$1 markhor-contacts >"$TMPDIR/contacts.log" 2>&1 &
    APP_PID=$!
    wait_log "$TMPDIR/contacts.log" "CONTACTS_READY count=3" "contacts did not start"
    sleep 1
    win_xy Markhor-contacts
}
# Parse the last CONTACTS_HEADING line into H_* vars.
heading_vars() {
    eval "$(python3 - "$TMPDIR/contacts.log" <<'PYEOF'
import re, sys
last = {}
for l in open(sys.argv[1], errors="replace"):
    if l.startswith("CONTACTS_HEADING "):
        last = dict((k, int(v)) for k, v in re.findall(r"(\w+)=(-?\d+)", l))
for k, v in last.items():
    print("H_%s=%d" % (k.upper(), v))
PYEOF
)"
}
check_heading() { # $1 tag $2 win_w $3 kind (long|short)
    heading_vars
    python3 - "$1" "$2" "$3" "$H_X" "$H_MAX_W" "$H_USED" "$H_RIGHT" "$H_WIN_W" <<'PYEOF' || fail "heading geometry ($1)"
import sys
tag, win_w, kind = sys.argv[1], int(sys.argv[2]), sys.argv[3]
x, max_w, used, right, logged_w = (int(sys.argv[i]) for i in range(4, 9))
assert logged_w == win_w, (logged_w, win_w)
# Sidebar 292 + pad 28 + avatar 56 + spacing_md 12.
assert x == 388, x
# Right edge of the box is the pane pad edge.
assert x + max_w == win_w - 28, (x, max_w, win_w)
assert 0 < used <= max_w, (used, max_w)
assert right == x + used and right <= win_w - 28, (right, win_w)
if kind == "long":
    # Ellipsised: fills (nearly) the whole box.
    assert used >= max_w - 40, (used, max_w)
else:
    # Short name: natural width, well inside the box.
    assert used < max_w // 2, (used, max_w)
print("GUI_CONTACTS_HEADING_OK %s x=%d max_w=%d used=%d right=%d win_w=%d"
      % (tag, x, max_w, used, right, win_w))
PYEOF
}
# Contact rows: no groups -> list top 110, pitch 52,
# row hit height 46. Sorted by first name: Aaliyah
# (long), Ada, Grace.
click_long() { click_rel 120 133 1; }
click_ada() { click_rel 120 185 1; }

# Light, default text: long heading ellipsised inside
# the pane; short heading unchanged.
rm -f "$CFG/metrics.toml"
start_session light
start_contacts 190,60,900,572
click_long
check_heading light-long 900 long
shot light-heading-long.png
click_ada
check_heading light-short 900 short
shot light-heading-short.png
stop_app

# Narrow window: the box shrinks with the pane.
start_contacts 290,60,700,572
click_long
check_heading light-narrow 700 long
shot light-heading-narrow.png
stop_app

# Light, font_size 17 (title 24): still bounded.
printf 'font_size = 17.0\n' > "$CFG/metrics.toml"
start_contacts 190,60,900,572
click_long
check_heading light-large 900 long
shot light-heading-large.png
stop_app
rm -f "$CFG/metrics.toml"

# Podcasts: long feed title ellipsises clear of the
# search field (same heading_box).
: > "$TMPDIR/podcasts.log"
MARKHOR_PODCASTS_GEOMETRY=180,60,920,600 markhor-podcasts >"$TMPDIR/podcasts.log" 2>&1 &
APP_PID=$!
wait_log "$TMPDIR/podcasts.log" "PODCASTS_READY feeds=1" "podcasts did not start"
sleep 2
win_xy Markhor-podcasts
shot light-podcasts-title.png
echo "GUI_PODCASTS_TITLE_OK"
stop_app
stop_session

# Dark, default + font_size 17.
start_session dark
start_contacts 190,60,900,572
click_long
check_heading dark-long 900 long
shot dark-heading-long.png
stop_app
printf 'font_size = 17.0\n' > "$CFG/metrics.toml"
start_contacts 190,60,900,572
click_long
check_heading dark-large 900 long
shot dark-heading-large.png
stop_app
rm -f "$CFG/metrics.toml"
stop_session

python3 - <<'PYEOF' || fail "screenshots missing/identical"
import glob, hashlib
files = sorted(glob.glob("docs/screenshots/v0.0.172/*.png"))
assert len(files) == 7, files
hashes = {hashlib.md5(open(f, "rb").read()).hexdigest() for f in files}
assert len(hashes) == 7, "duplicate screenshots"
print("V172_SHOTS_OK", len(files))
PYEOF
python3 scripts/audit-broken-spaces.py "$OUT" || fail "broken spaces audit"
echo "V172_PROOF_OK"
