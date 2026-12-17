#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# v176-proof.sh — v0.0.176 proof. The Contacts editor
# footer button row (Save/Delete/Export vCard/Add
# Photo) was placed at measured widths unbounded, so
# at 560 wide / font_size 17 "Export vCard" ran half
# off the window edge and Add Photo entirely off it;
# the sidebar footer row (New/Import/Export All) ran
# past the sidebar edge at font_size 17. Both now use
# appkit bounded_button_row: a fitting row keeps its
# exact measured widths, an overflowing row shrinks
# proportionally inside its pane (labels ellipsise
# in-button, button_min_width floor while affordable).
#
# Deterministic gate: GUI under Xvfb 1280x720, seeded
# scratch HOME, light+dark, default + font_size 17,
# Contacts 900 wide (exact) + narrow 560 (bounded),
# with a real click on the bounded Export vCard
# button proving it is reachable. CONTACTS_FOOTER /
# CONTACTS_SIDEBAR_FOOTER geometry is machine-checked
# at every capture. Captures docs/screenshots/v0.0.176/.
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
OUT=docs/screenshots/v0.0.176
mkdir -p "$OUT"; rm -f "$OUT"/*.png "$OUT"/exclusions.json
. "$(dirname "$0")/proof-common.sh"
export HOME="$PWD/target/v176-home-$RUN_ID"
export TMPDIR="$PWD/target/v176-tmp-$RUN_ID"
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
    echo "V176_FAIL: $1"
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
    if [ -z "${V176_KEEP:-}" ]; then
        rm -rf "$LOCKDIR" "$HOME" "$TMPDIR" 2>/dev/null || true
    else
        echo "V176_KEEP tmp=$TMPDIR home=$HOME"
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
echo "V176_SEED_OK contacts=3"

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

# Machine-check the last footer log lines: the row
# ends inside its pane (right <= start + avail), the
# widths + gaps fill at most avail, exact mode keeps
# natural widths, bounded mode shrank a row that
# genuinely overflowed.
check_footer() { # $1 tag $2 mode(exact|bounded) $3 win_w
    log_vars "$TMPDIR/contacts.log" "CONTACTS_FOOTER " F
    log_vars "$TMPDIR/contacts.log" "CONTACTS_SIDEBAR_FOOTER " S
    python3 - "$1" "$2" "$3" "$F_BUTTONS" "$F_AVAIL" "$F_NATURAL" \
        "$F_TOTAL" "$F_RIGHT" "$S_AVAIL" "$S_NATURAL" "$S_TOTAL" "$S_RIGHT" <<'PYEOF' || fail "footer ($1)"
import sys
tag, mode, win_w = sys.argv[1], sys.argv[2], int(sys.argv[3])
fb, favail, fnat, ftot, fright = (int(sys.argv[i]) for i in range(4, 9))
savail, snat, stot, sright = (int(sys.argv[i]) for i in range(9, 13))
assert fb == 4, fb
assert ftot + 8 * (fb - 1) <= favail, (ftot, favail)
assert fright <= win_w - 28, (fright, win_w)  # ex+ew = w-pad, pad=28
assert stot + 16 <= savail, (stot, savail)
assert sright <= 12 + savail, (sright, savail)
if mode == "exact":
    assert ftot == fnat, (ftot, fnat)
    # Sidebar row: exact when it fits, bounded when
    # font_size 17 pushes it past the sidebar.
    if snat + 16 <= savail:
        assert stot == snat, (stot, snat)
    else:
        assert stot + 16 == savail, (stot, savail)
elif mode == "bounded":
    assert fnat + 24 > favail, (fnat, favail)  # genuinely overflowed
    assert ftot + 24 == favail, (ftot, favail)  # shrunk to fill pane
    assert stot <= snat, (stot, snat)
else:
    raise AssertionError(mode)
print("GUI_FOOTER_OK %s mode=%s editor natural=%d total=%d avail=%d right=%d sidebar natural=%d total=%d avail=%d"
      % (tag, mode, fnat, ftot, favail, fright, snat, stot, savail))
PYEOF
}

# Contacts, light, default text, 900 wide: exact.
rm -f "$CFG/metrics.toml"
start_session light
seed
start_contacts 190,60,900,572
check_footer contacts-light exact 900
shot contacts-light.png
stop_app

# Contacts, light, font_size 17, 900 wide: measured
# row still fits the editor pane exactly.
printf 'font_size = 17.0\n' > "$CFG/metrics.toml"
seed
start_contacts 190,60,900,572
check_footer contacts-light-large exact 900
shot contacts-light-large.png
stop_app

# Contacts, light, font_size 17, narrow 560: row
# bounded inside the pane; click the bounded
# Export vCard button (3rd) and prove the export
# really happens (button reachable, not clipped).
seed
start_contacts 190,60,560,572
check_footer contacts-light-large-narrow bounded 560
log_vars "$TMPDIR/contacts.log" "CONTACTS_FOOTER " F
# ex = sidebar 292 + pad 28 = 320; button_y from editor log.
log_vars "$TMPDIR/contacts.log" "CONTACTS_EDITOR " E
EXPCX=$(($WX + 320 + $F_W0 + 8 + $F_W1 + 8 + $F_W2 / 2))
EXPCY=$(($WY + $E_BUTTON_Y + 13))
shot contacts-light-large-narrow.png
xdotool mousemove $EXPCX $EXPCY click 1
sleep 1
[ -s "$HOME/Documents/ada-lovelace.vcf" ] || fail "bounded Export vCard click did not export"
grep -q "Ada" "$HOME/Documents/ada-lovelace.vcf" || fail "exported vCard lacks Ada"
echo "GUI_FOOTER_CLICK_OK export-vcard x=$EXPCX y=$EXPCY"
stop_app
rm -f "$CFG/metrics.toml"
stop_session

# Dark, font_size 17, narrow 560: bounded identically.
printf 'font_size = 17.0\n' > "$CFG/metrics.toml"
start_session dark
seed
start_contacts 190,60,560,572
check_footer contacts-dark-large-narrow bounded 560
shot contacts-dark-large-narrow.png
stop_app
rm -f "$CFG/metrics.toml"
stop_session

# Dark, default text, 900 wide: exact.
start_session dark
seed
start_contacts 190,60,900,572
check_footer contacts-dark exact 900
shot contacts-dark.png
stop_app
stop_session

python3 - <<'PYEOF' || fail "screenshots missing/identical"
import glob, hashlib
files = sorted(glob.glob("docs/screenshots/v0.0.176/*.png"))
assert len(files) == 5, files
hashes = {hashlib.md5(open(f, "rb").read()).hexdigest() for f in files}
assert len(hashes) == 5, "duplicate screenshots"
print("V176_SHOTS_OK", len(files))
PYEOF
python3 scripts/audit-broken-spaces.py "$OUT" || fail "broken spaces audit"
echo "V176_PROOF_OK"
