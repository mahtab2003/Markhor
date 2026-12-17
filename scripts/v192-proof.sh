#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# v192-proof.sh — v0.0.192 proof. The Contacts
# No Contacts state used the fixed 600 px box
# centred at (sw+w)/2, so at narrow 700 it
# clipped over the sidebar and past the window
# edge (box 196..796 against the 320..672
# editor pane; at the default 980 width the old
# centre already was the pane centre, cx 636).
# Now the box is pane-bounded
# (contacts_empty_max_width) and centred on
# the editor pane, the Groups/New Group header
# and footer rows are bounded inside their
# pane, and neighbour widths clamp at 0.
#
# Deterministic gate: GUI under Xvfb 1280x720,
# seeded scratch HOME, light+dark, default +
# font_size 17, Contacts 980 wide + real resize
# to narrow 700, real clicks on a contact row /
# the search field (typed) / New (typed into
# the editor). The No Contacts state is reached
# for real from an empty contacts store.
# CONTACTS_EMPTY geometry is machine-checked at
# every capture. Captures
# docs/screenshots/v0.0.192/. PID-scoped
# cleanup.
set -e
cd "$(dirname "$0")/.."
export PATH="$HOME/.cargo/bin:$PWD/target/apt-tools/root/usr/bin:$PATH"
export LD_LIBRARY_PATH="$PWD/target/apt-tools/root/usr/lib/x86_64-linux-gnu${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}"
export CARGO_BUILD_JOBS=2 LIBRARY_PATH="$PWD/tools/lib"
export TMPDIR="$PWD/target/tmp-build"; mkdir -p "$TMPDIR"
cargo build 2>/dev/null
cargo build --examples 2>/dev/null
export PATH="$PWD/target/debug:$PATH"
OUT=docs/screenshots/v0.0.192
mkdir -p "$OUT"; rm -f "$OUT"/*.png "$OUT"/exclusions.json
. "$(dirname "$0")/proof-common.sh"
export HOME="$PWD/target/v192-home-$RUN_ID"
export TMPDIR="$PWD/target/v192-tmp-$RUN_ID"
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
    echo "V192_FAIL: $1"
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
    if [ -z "${V192_KEEP:-}" ]; then
        rm -rf "$LOCKDIR" "$HOME" "$TMPDIR" 2>/dev/null || true
    else
        echo "V192_KEEP tmp=$TMPDIR home=$HOME"
        rm -rf "$LOCKDIR" 2>/dev/null || true
    fi
}
trap cleanup EXIT

seed() { # $1 count (3 or 0)
python3 - "$1" <<'PYEOF' || fail "seed contacts"
import json, os, sys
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
][:int(sys.argv[1])]
store = {"groups": [], "sort": "first", "contacts": contacts}
path = os.path.join(os.environ["HOME"],
                    ".local/share/markhor/contacts.json")
with open(path, "w") as f:
    json.dump(store, f)
print("seeded %d contacts" % len(contacts))
PYEOF
}
seed 3
markhor-contacts --list | grep -q "CONTACTS_LIST_OK count=3" || fail "contacts store unreadable"
echo "V192_SEED_OK contacts=3"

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
    while [ $i -lt 60 ]; do
        grep -q "$2" "$1" 2>/dev/null && return 0
        sleep 0.5; i=$((i + 1))
    done
    fail "$3"
}
click_rel() { xdotool mousemove $(($WX + $1)) $(($WY + $2)) click 1; sleep "${3:-1}"; }
start_contacts() { # $1 geometry $2 count
    : > "$TMPDIR/contacts.log"
    MARKHOR_CONTACTS_GEOMETRY=$1 markhor-contacts >"$TMPDIR/contacts.log" 2>&1 &
    APP_PID=$!
    wait_log "$TMPDIR/contacts.log" "CONTACTS_READY count=$2" "contacts did not start"
    wait_log "$TMPDIR/contacts.log" "CONTACTS_EMPTY " "geometry did not paint"
    sleep 1
    win_xy
}
resize_contacts() { # $1 width
    xdotool windowsize "$WID" "$1" 620
    sleep 1.5
    win_xy
}

# Machine-check the last CONTACTS_EMPTY line:
# box capped at contacts_empty_max_width (600),
# centred on the editor pane, inside it; the
# New Group button and sidebar footer inside
# the sidebar, heading clear of the button.
# exact/exact-large = 980 wide; bounded = 700.
check_empty() { # $1 tag $2 mode $3 shown
    python3 - "$TMPDIR/contacts.log" "$1" "$2" "$3" <<'PYEOF' || fail "empty ($1)"
import re, sys
rows = []
for l in open(sys.argv[1], errors="replace"):
    if l.startswith("CONTACTS_EMPTY "):
        rows.append(dict(re.findall(r"(\w+)=(-?\w+)", l)))
assert rows, "no CONTACTS_EMPTY line"
m = rows[-1]
ex, ew, cx, w = (int(m[k]) for k in ("ex", "ew", "cx", "w"))
assert int(m["shown"]) == int(sys.argv[4]), m
assert w == min(600, ew), m
assert cx == ex + ew // 2, m
assert cx - w // 2 >= ex and cx + w // 2 <= ex + ew, m
ng_x, ng_w = int(m["ng_x"]), int(m["ng_w"])
assert ng_x >= 0 and ng_w > 0 and ng_x + ng_w <= 292, m
assert int(m["label_max"]) >= 0, m
assert 14 + int(m["label_max"]) <= ng_x, m
assert int(m["side_avail"]) == 268, m
assert int(m["side_right"]) <= 280, m
assert int(m["side_gap"]) == 8, m
mode = sys.argv[3]
if mode in ("exact", "exact-large"):
    assert (ex, ew, cx, w) == (320, 632, 636, 600), m
elif mode == "bounded":
    assert (ex, ew, cx, w) == (320, 352, 496, 352), m
else:
    raise AssertionError(mode)
print("GUI_CONTACTS_EMPTY_OK %s mode=%s shown=%s ex=%d ew=%d cx=%d w=%d ng=%d+%d label_max=%d side_right=%d"
      % (sys.argv[2], mode, m["shown"], ex, ew, cx, w,
         ng_x, ng_w, int(m["label_max"]), int(m["side_right"])))
PYEOF
}

# Contacts, light, default text, seeded, 980
# wide: exact 600 box centred on the pane.
rm -f "$CFG/metrics.toml"
start_session light
seed 3
start_contacts 150,50,980,620 3
shot contacts-light.png
check_empty contacts-light exact 0
stop_app

# Light, font_size 17, 980 wide: exact box;
# real resize to narrow 700: pane-bounded.
printf 'font_size = 17.0\n' > "$CFG/metrics.toml"
seed 3
start_contacts 150,50,980,620 3
check_empty contacts-light-large exact-large 0
resize_contacts 700
shot contacts-light-large-narrow.png
check_empty contacts-light-large-narrow bounded 0
# Real clicks: Grace row, search field typed
# (No Results), New, typed into the editor.
click_rel 120 187 1
click_rel 146 84 1
xdotool type --delay 5 "zzz"
sleep 1
click_rel 44 593 1
xdotool type --delay 5 "Ada"
sleep 1
shot contacts-light-large-narrow-actions.png
check_empty contacts-light-large-narrow-actions bounded 0
echo "GUI_CONTACTS_CLICKS_OK"
stop_app

# Real No Contacts (empty store), light,
# font_size 17, narrow 700 bounded, then real
# resize to 980 exact.
seed 0
start_contacts 150,50,700,620 0
shot contacts-light-large-narrow-empty.png
check_empty contacts-light-large-narrow-empty bounded 1
resize_contacts 980
shot contacts-light-large-empty.png
check_empty contacts-light-large-empty exact-large 1
stop_app
stop_session

# Dark, font_size 17, narrow 700: bounded;
# real empty state in dark at narrow too.
start_session dark
seed 3
start_contacts 290,50,700,620 3
shot contacts-dark-large-narrow.png
check_empty contacts-dark-large-narrow bounded 0
stop_app
seed 0
start_contacts 290,50,700,620 0
shot contacts-dark-large-narrow-empty.png
check_empty contacts-dark-large-narrow-empty bounded 1
stop_app
rm -f "$CFG/metrics.toml"
stop_session

# Dark, default text, seeded, 980 wide: exact.
start_session dark
seed 3
start_contacts 150,50,980,620 3
shot contacts-dark.png
check_empty contacts-dark exact 0
stop_app
stop_session

python3 - <<'PYEOF' || fail "screenshots missing/identical"
import glob, hashlib
files = sorted(glob.glob("docs/screenshots/v0.0.192/*.png"))
assert len(files) == 8, files
hashes = {hashlib.md5(open(f, "rb").read()).hexdigest() for f in files}
assert len(hashes) == 8, "duplicate screenshots"
print("V192_SHOTS_OK", len(files))
PYEOF
python3 scripts/audit-broken-spaces.py "$OUT" || fail "broken spaces audit"
echo "V192_PROOF_OK"
