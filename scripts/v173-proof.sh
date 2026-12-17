#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# v173-proof.sh — v0.0.173 proof. Menu height was
# unbounded on both menu surfaces: the appkit context
# menu (Contacts Groups add-to-group submenu: 40 groups
# = 1040 px content) and the panel menubar dropdown
# (Contacts Group menu 1153 px, Card menu ~1197 px)
# clamped to the screen top with the rest off-screen
# and unreachable on a 720 px display. Now both cap
# the card to the screen (shared appkit menu_view),
# scroll the overflow (wheel + Up/Down/PageUp/
# PageDown/Home/End, shared scrollbar thumb), and
# hit-test under the scroll offset; short menus are
# unchanged (max_scroll=0).
#
# Deterministic gate: GUI under Xvfb 1280x720, seeded
# scratch HOME with 40 real groups, light+dark,
# default + font_size 17. Real interactions: panel
# Group menu capped + wheel to the end + End/Return
# selects Group 40; Card menu capped; context Groups
# submenu capped + wheel + End/Return toggles Group 40
# membership; short View menu unchanged. Captures
# docs/screenshots/v0.0.173/. PID-scoped cleanup.
# Natural scrolling default: wheel button 4 = down.
set -e
cd "$(dirname "$0")/.."
export PATH="$HOME/.cargo/bin:$PWD/target/apt-tools/root/usr/bin:$PATH"
export LD_LIBRARY_PATH="$PWD/target/apt-tools/root/usr/lib/x86_64-linux-gnu${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}"
export CARGO_BUILD_JOBS=2 LIBRARY_PATH="$PWD/tools/lib"
export TMPDIR="$PWD/target/tmp-build"; mkdir -p "$TMPDIR"
cargo build 2>/dev/null
cargo build --examples 2>/dev/null
export PATH="$PWD/target/debug:$PATH"
OUT=docs/screenshots/v0.0.173
mkdir -p "$OUT"; rm -f "$OUT"/*.png "$OUT"/exclusions.json
. "$(dirname "$0")/proof-common.sh"
export HOME="$PWD/target/v173-home-$RUN_ID"
export TMPDIR="$PWD/target/v173-tmp-$RUN_ID"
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
    echo "V173_FAIL: $1"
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
    if [ -z "${V173_KEEP:-}" ]; then
        rm -rf "$LOCKDIR" "$HOME" "$TMPDIR" 2>/dev/null || true
    else
        echo "V173_KEEP tmp=$TMPDIR home=$HOME"
        rm -rf "$LOCKDIR" 2>/dev/null || true
    fi
}
trap cleanup EXIT

seed() {
python3 - <<'PYEOF' || fail "seed groups"
import json, os
groups = [{"name": "Group %02d" % i, "members": []}
          for i in range(1, 41)]
groups[0]["members"] = ["c-ada"]
groups[39]["members"] = ["c-zulu"]
contacts = [
    {"id": "c-ada", "first": "Ada", "last": "Lovelace",
     "phones": ["555-0102"], "emails": [], "address": "",
     "birthday": "", "org": "", "notes": ""},
    {"id": "c-grace", "first": "Grace", "last": "Hopper",
     "phones": ["555-0103"], "emails": [], "address": "",
     "birthday": "", "org": "", "notes": ""},
    {"id": "c-zulu", "first": "Zulu", "last": "Zed",
     "phones": ["555-0140"], "emails": [], "address": "",
     "birthday": "", "org": "", "notes": ""},
]
store = {"groups": groups, "sort": "first", "contacts": contacts}
path = os.path.join(os.environ["HOME"],
                    ".local/share/markhor/contacts.json")
with open(path, "w") as f:
    json.dump(store, f)
print("seeded 40 groups, 3 contacts")
PYEOF
}
seed
markhor-contacts --list | grep -q "CONTACTS_LIST_OK count=3" || fail "contacts store unreadable"
echo "V173_SEED_OK groups=40 contacts=3"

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
start_contacts() {
    : > "$TMPDIR/contacts.log"
    MARKHOR_CONTACTS_GEOMETRY=190,60,900,572 markhor-contacts >"$TMPDIR/contacts.log" 2>&1 &
    APP_PID=$!
    wait_log "$TMPDIR/contacts.log" "CONTACTS_READY count=3" "contacts did not start"
    sleep 1
    win_xy
    # Focus Contacts so the panel shows its menus, and
    # select Ada (first row below the capped groups list:
    # list_top 306, pitch 52).
    xdotool mousemove $(($WX + 120)) $(($WY + 329)) click 1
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
# Panel dropdown capped: card bottom on screen, content
# taller than the viewport, max_scroll = overflow.
check_panel_menu() { # $1 tag $2 min content
    log_vars "$TMPDIR/session.log" "PANEL_MENU_GEOM " P
    python3 - "$1" "$2" "$P_CARD_Y" "$P_CARD_H" "$P_CONTENT_H" \
        "$P_VIEW_H" "$P_MAX_SCROLL" <<'PYEOF' || fail "panel menu geometry ($1)"
import sys
tag, min_content = sys.argv[1], int(sys.argv[2])
card_y, card_h, content, view, max_scroll = (
    int(sys.argv[i]) for i in range(3, 8))
assert content >= min_content, (content, min_content)
assert card_y + card_h <= 720 - 4, (card_y, card_h)
assert view == card_h - 10, (view, card_h)
assert max_scroll == content - view and max_scroll > 0, \
    (max_scroll, content, view)
print("GUI_PANEL_MENU_OK %s card_y=%d card_h=%d content_h=%d "
      "view_h=%d max_scroll=%d" % (tag, card_y, card_h,
      content, view, max_scroll))
PYEOF
}
check_panel_scroll_end() { # $1 tag
    log_vars "$TMPDIR/session.log" "PANEL_MENU_SCROLL " S
    log_vars "$TMPDIR/session.log" "PANEL_MENU_GEOM " P
    [ "$S_SCROLL" -eq "$P_MAX_SCROLL" ] \
        || fail "panel menu not at scroll end ($1: $S_SCROLL/$P_MAX_SCROLL)"
    echo "GUI_PANEL_MENU_SCROLL_OK $1 scroll=$S_SCROLL max=$S_MAX_SCROLL hover=$S_HOVER"
}
# Appkit menu level capped (last MENU_GEOM in contacts log).
check_ctx_menu() { # $1 tag $2 min content $3 expect max_scroll>0 (1/0)
    log_vars "$TMPDIR/contacts.log" "MENU_GEOM " M
    python3 - "$1" "$2" "$3" "$M_CARD_Y" "$M_CARD_H" \
        "$M_CONTENT_H" "$M_VIEW_H" "$M_MAX_SCROLL" <<'PYEOF' || fail "context menu geometry ($1)"
import sys
tag, min_content, want_scroll = sys.argv[1], int(sys.argv[2]), int(sys.argv[3])
card_y, card_h, content, view, max_scroll = (
    int(sys.argv[i]) for i in range(4, 9))
assert content >= min_content, (content, min_content)
assert card_y >= 4 and card_y + card_h <= 720 - 4, (card_y, card_h)
assert view == card_h - 10, (view, card_h)
if want_scroll:
    assert max_scroll == content - view and max_scroll > 0, \
        (max_scroll, content, view)
else:
    assert max_scroll == 0 and card_h == content + 10, \
        (max_scroll, card_h, content)
print("GUI_CTX_MENU_OK %s card_y=%d card_h=%d content_h=%d "
      "view_h=%d max_scroll=%d" % (tag, card_y, card_h,
      content, view, max_scroll))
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
# Panel menu titles (1280 wide, default text, measured
# from the first capture): Card ~250, Group ~305,
# View ~355; font_size 17 pushes Group to ~380.
click_panel() { xdotool mousemove "$1" 14 click 1; sleep 1; }

# Light, default text.
rm -f "$CFG/metrics.toml"
start_session light
start_contacts
shot light-contacts.png

# Group menu: 5 + 40 items, capped, wheel to the end,
# End+Return selects Group 40 (filters to Zulu).
click_panel 305
check_panel_menu light-group 1100
shot light-group-capped.png
wheel_at 350 300 4 8
check_panel_scroll_end light-group-wheel
shot light-group-scrolled.png
xdotool key End; sleep 1
shot light-group-end.png
xdotool key Return; sleep 1
grep -q "CONTACTS_GROUP_SELECT name=Group 40" "$TMPDIR/contacts.log" \
    || fail "Group 40 select did not fire"
echo "GUI_PANEL_GROUP_SELECT_OK"

# Card menu: add-to-group rows for all 40 groups, capped;
# PageDown pages the selection, Escape closes.
click_panel 250
check_panel_menu light-card 1100
shot light-card-capped.png
xdotool key Next; sleep 1
log_vars "$TMPDIR/session.log" "PANEL_MENU_KEY " S
# PageDown from no selection lands a viewport of rows
# down (view 674 / item 26 = 25 rows, skipping seps).
[ "$S_HOVER" -ge 24 ] && [ "$S_HOVER" -le 27 ] \
    || fail "Card PageDown hover wrong ($S_HOVER)"
echo "GUI_PANEL_CARD_PAGE_OK scroll=$S_SCROLL hover=$S_HOVER"
xdotool key Escape; sleep 1

# Short menu unchanged: View (4 items, no scroll).
click_panel 355
log_vars "$TMPDIR/session.log" "PANEL_MENU_GEOM " P
[ "$P_MAX_SCROLL" -eq 0 ] || fail "short View menu scrolls"
[ "$P_CARD_H" -eq $(($P_CONTENT_H + 10)) ] \
    || fail "short View menu height changed"
echo "GUI_PANEL_SHORT_OK card_h=$P_CARD_H content_h=$P_CONTENT_H"
shot light-view-short.png
xdotool key Escape; sleep 1

# Context menu on Ada: short root menu unchanged, Groups
# submenu (40 checked rows) capped; wheel to the end,
# End+Return toggles Ada into Group 40.
seed
stop_app
start_contacts
xdotool mousemove $(($WX + 120)) $(($WY + 329)) click 3
sleep 1
grep -q "CONTACTS_MENU id=c-ada" "$TMPDIR/contacts.log" \
    || fail "contact context menu did not open"
check_ctx_menu light-ctx-root 200 0
# Hover the Groups row (index 4: card top = click y,
# row centre +5+4*26+13).
xdotool mousemove $(($WX + 220)) $(($WY + 329 + 122))
sleep 1
check_ctx_menu light-ctx-submenu 1000 1
shot light-submenu-capped.png
wheel_at 650 300 4 8
log_vars "$TMPDIR/contacts.log" "MENU_SCROLL " S
log_vars "$TMPDIR/contacts.log" "MENU_GEOM " M
[ "$S_SCROLL" -eq "$M_MAX_SCROLL" ] \
    || fail "submenu not at scroll end ($S_SCROLL/$M_MAX_SCROLL)"
echo "GUI_CTX_SUBMENU_SCROLL_OK scroll=$S_SCROLL max=$S_MAX_SCROLL"
shot light-submenu-scrolled.png
xdotool key End; sleep 1
xdotool key Return; sleep 1
grep -q "CONTACTS_GROUP_MEMBER group=Group 40 contact=c-ada member=true" \
    "$TMPDIR/contacts.log" || fail "Group 40 toggle did not fire"
echo "GUI_CTX_SUBMENU_TOGGLE_OK"
stop_app

# Light, font_size 17: Group menu still capped.
printf 'font_size = 17.0\n' > "$CFG/metrics.toml"
seed
start_contacts
click_panel 380
check_panel_menu light-large-group 1100
shot light-large-group-capped.png
wheel_at 380 300 4 8
check_panel_scroll_end light-large-group-wheel
shot light-large-group-scrolled.png
xdotool key Escape; sleep 1
stop_app
rm -f "$CFG/metrics.toml"
stop_session

# Dark, default: Group menu capped + scrolled.
start_session dark
seed
start_contacts
click_panel 305
check_panel_menu dark-group 1100
shot dark-group-capped.png
wheel_at 350 300 4 8
check_panel_scroll_end dark-group-wheel
shot dark-group-scrolled.png
xdotool key Escape; sleep 1
stop_app
stop_session

python3 - <<'PYEOF' || fail "screenshots missing/identical"
import glob, hashlib
files = sorted(glob.glob("docs/screenshots/v0.0.173/*.png"))
assert len(files) == 12, files
hashes = {hashlib.md5(open(f, "rb").read()).hexdigest() for f in files}
assert len(hashes) == 12, "duplicate screenshots"
print("V173_SHOTS_OK", len(files))
PYEOF
python3 scripts/audit-broken-spaces.py "$OUT" || fail "broken spaces audit"
echo "V173_PROOF_OK"
