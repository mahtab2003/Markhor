#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# v092-proof.sh — v0.0.92 proof: Moonlight results
# scrollbar.
#
# Audit: spot_draw painted spot_results .take(8) while
# markhor-search can return more (up to 6 apps + 3 notes +
# contacts + 5 files), so every result past the 8th was
# unreachable — no scroll, and Enter always activated
# the first row. v0.0.92 scrolls the same 8-row viewport
# in row units: painted thumb (scrollbar_visibility
# token) in the card gutter right of the row bubbles
# (track x=pw-14=666, clear of the bubble ending at
# pw-16=664 and inside the card edge pw-6=674), shared
# appkit scrollbar math, one spot_scrollbar geometry
# helper for paint + hit-test, press-on-thumb drag (grab
# offset preserved, no jump), track click pages/jumps
# per scrollbar_click checked before the row hits,
# wheel over the results scrolls results only (wheel
# over the header/outside scrolls nothing and never
# activates), clamped at both ends. Rows carry their
# absolute result index, Up/Down move the selection
# with the scroll following, Enter activates the
# selection, and a query change resets offset/selection.
#
# Deterministic gate: GUI under Xvfb with 12 seeded
# results for the query "zqx" in the proof HOME — 6 apps
# (.desktop in ~/.local/share/applications, the markhor-search
# app cap), 3 notes, 2 contacts, 1 file
# (Documents/zqxfile99.txt, always the last result).
# 8 visible rows, max offset 4, page = 8 rows, track
# x=666..672 y=66 h=444 (card coords), thumb h=296
# (444*8/12), travel 148, thumb centre y=214 at offset
# 0, y=288 at offset 2, y=362 at 4. Panel height stays
# capped at 8 rows (522 px card). xdotool real
# press-move-release drags: drag thumb centre +74 px
# (offset 2), plain thumb click (no jump), motion after
# release (no scroll), track click below pages to the
# end (4; zqxfile99.txt, previously hidden by the
# .take(8) cap, is the last row), track click above
# pages back (0), wheel over header/outside scrolls
# nothing, wheel over results scrolls 3 rows/notch
# clamped at both ends, Down x11 selects the last
# result with the scroll following and Enter activates
# exactly it (SPOTLIGHT_ACTIVATE log + xdg-open shim
# records the exact path), query change resets
# offset/selection, and clicking the scrolled-to last
# row activates that exact result again.
# (Wheel direction: scroll_direction defaults to
# natural, so button 4 scrolls on and button 5 back —
# the same scroll_factor formula the other lists use.)
# Dark run repeats the drag.
# Captures docs/screenshots/v0.0.92/ (light + dark).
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
OUT=docs/screenshots/v0.0.92
mkdir -p "$OUT"; rm -f "$OUT"/*.png "$OUT"/exclusions.json
. "$(dirname "$0")/proof-common.sh"
export HOME="$PWD/target/v092-home-$RUN_ID"
export TMPDIR="$PWD/target/v092-tmp-$RUN_ID"
rm -rf "$HOME" "$TMPDIR"
mkdir -p "$HOME/.config/markhor" "$HOME/Desktop" "$HOME/Documents" \
  "$HOME/Downloads" "$HOME/Pictures" "$HOME/Music" "$TMPDIR" \
  "$HOME/.local/share/applications" "$HOME/.local/share/markhor/notes" \
  "$TMPDIR/bin"
printf 'comp_mode = "on"\n' > "$HOME/.config/markhor/wm.toml"
# Seed exactly 12 results for "zqx": 6 apps + 3 notes +
# 2 contacts + 1 file (last). Nothing else in the proof
# HOME matches, and the system apps do not contain "zqx".
python3 - <<'PYEOF' || { echo "V092_FAIL: seeding"; exit 1; }
import json, os
home = os.environ["HOME"]
for i in range(1, 7):
    name = "Zqxapp%02d" % i
    open(os.path.join(home, ".local/share/applications",
                      "zqxapp%02d.desktop" % i), "w").write(
        "[Desktop Entry]\nType=Application\nName=%s\n"
        "Exec=/bin/true\nIcon=utilities-terminal\n"
        "Categories=Utility;\nTerminal=false\n" % name)
for i in range(1, 4):
    open(os.path.join(home, ".local/share/markhor/notes",
                      "zqxnote%02d.txt" % i), "w").write("note\n")
contacts = {"contacts": [
    {"name": "zqxcontact01", "phone": "111"},
    {"name": "zqxcontact02", "phone": "222"}]}
open(os.path.join(home, ".local/share/markhor/contacts.json"),
     "w").write(json.dumps(contacts))
open(os.path.join(home, "Documents/zqxfile99.txt"), "w").write("file\n")
print("V092_SEED_OK results=12 last=zqxfile99.txt")
PYEOF
# xdg-open shim: records the exact path Moonlight
# activates instead of launching a real editor.
cat > "$TMPDIR/bin/xdg-open" <<EOF
#!/bin/sh
echo "\$@" >> "$TMPDIR/xdg-open.log"
EOF
chmod +x "$TMPDIR/bin/xdg-open"
export PATH="$TMPDIR/bin:$PATH"
export XDG_RUNTIME_DIR="$TMPDIR/run"; mkdir -p "$XDG_RUNTIME_DIR"; chmod 700 "$XDG_RUNTIME_DIR"
export SDL_AUDIODRIVER=dummy

fail() {
    echo "V092_FAIL: $1"
    tail -30 "$TMPDIR/session.log" 2>/dev/null || true
    exit 1
}
kill_pid() { [ -n "${1:-}" ] && kill "$1" 2>/dev/null || true; }
stop_session() {
    if [ -n "${SES_PID:-}" ]; then
        for c in $(pgrep -P "$SES_PID" 2>/dev/null || true); do kill_pid "$c"; done
        kill_pid "$SES_PID"; SES_PID=""
    fi
    sleep 1
}
cleanup() {
    stop_session
    kill_pid "${_XV:-}"; kill_pid "${DBUS_PID:-}"
    if [ -z "${V092_KEEP:-}" ]; then
        rm -rf "$LOCKDIR" "$HOME" "$TMPDIR" 2>/dev/null || true
    else
        echo "V092_KEEP tmp=$TMPDIR home=$HOME"
        rm -rf "$LOCKDIR" 2>/dev/null || true
    fi
}
trap cleanup EXIT

Xvfb $DISP -screen 0 1280x800x24 >/dev/null 2>&1 &
_XV=$!; sleep 1; export DISPLAY=$DISP
eval "$(dbus-daemon --session --fork --print-address=1 --print-pid=1 | awk 'NR==1{print "DBUS_SESSION_BUS_ADDRESS="$1} NR==2{print "DBUS_PID="$1}')"
export DBUS_SESSION_BUS_ADDRESS

# Card coords: pw=680, track x=666..672 (centre 669),
# track y=66 h=444, thumb h=296, centre y=214 (offset
# 0) / 288 (2) / 362 (4); last row centre y=484.
# CX/CY = card origin on screen, derived from the
# window geometry (window = card + 2*margin).
refresh_geo() {
    SWID=$(xdotool search --name "markhor-spotlight" | head -1)
    [ -n "$SWID" ] || fail "spotlight window not found"
    eval "$(xwininfo -id "$SWID" | awk '
        /Absolute upper-left X/ {print "WX="$4}
        /Absolute upper-left Y/ {print "WY="$4}
        /Width:/ {print "WW="$2}
        /Height:/ {print "WH="$2}')"
    MG=$(( (WW - 680) / 2 ))
    CX=$((WX + MG)); CY=$((WY + MG))
    echo "SPOTLIGHT_WINDOW x=$WX y=$WY w=$WW h=$WH card_x=$CX card_y=$CY margin=$MG"
}
click_card() { xdotool mousemove $(($CX + $1)) $(($CY + $2)) click 1; sleep "${3:-1}"; }
drag_y() {
    xdotool mousemove $(($CX + 669)) $(($CY + $1)) mousedown 1; sleep 0.5
    shift
    for _y in "$@"; do
        xdotool mousemove $(($CX + 669)) $(($CY + _y)); sleep 0.4
    done
}
release_y() { xdotool mousemove $(($CX + 669)) $(($CY + $1)) mouseup 1; sleep "${2:-1}"; }
last_offset() {
    grep "$2" "$1" | tail -1 | sed -n 's/.*offset=\([0-9]*\).*/\1/p'
}
open_spotlight() {
    _before=$(grep -c "SPOTLIGHT_SHOWN" "$TMPDIR/session.log" 2>/dev/null || true)
    markhorctl launcher spotlight >/dev/null 2>&1 || true
    sleep 1.2
    _now=$(grep -c "SPOTLIGHT_SHOWN" "$TMPDIR/session.log" 2>/dev/null || true)
    [ "$_now" -gt "$_before" ] || fail "spotlight did not open"
    xdotool type --delay 60 "zqx"; sleep 1
    refresh_geo
    # Panel height capped at 8 rows: card 522 px.
    [ "$WH" -eq $((522 + 2 * MG)) ] \
      || fail "panel not capped at 8 rows (window h=$WH margin=$MG)"
}

start_session() { # $1 mode
    printf 'mode = "%s"\n' "$1" > "$HOME/.config/markhor/theme.toml"
    : > "$TMPDIR/session.log"
    markhor-session >"$TMPDIR/session.log" 2>&1 &
    SES_PID=$!
    sleep 5
    grep -q "SESSION_STARTED" "$TMPDIR/session.log" || fail "session did not start ($1)"
    open_spotlight
}

run_light() {
    start_session light
    sh scripts/ov-capture.sh "$OUT/light-spotlight-default.png" \
      || fail "capture default"

    # --- Drag thumb centre +74 px (offset 2). ---
    drag_y 214 251 288
    sleep 0.4
    grep -q "SPOTLIGHT_SB_DRAG_BEGIN offset=0 max=4 " "$TMPDIR/session.log" \
      || fail "drag begin at 0 (no jump on grab)"
    STEPS=$(grep -c "^SPOTLIGHT_SB_DRAG offset=" "$TMPDIR/session.log")
    [ "$STEPS" -ge 1 ] || fail "drag steps ($STEPS)"
    MID=$(last_offset "$TMPDIR/session.log" "^SPOTLIGHT_SB_DRAG offset=")
    [ "$MID" = "2" ] || fail "drag offset ($MID of 4)"
    sh scripts/ov-capture.sh "$OUT/light-spotlight-dragging.png" \
      || fail "capture dragging"
    release_y 288 1
    grep -q "^SPOTLIGHT_SB_DRAG_END offset=2 max=4" "$TMPDIR/session.log" \
      || fail "drag end at 2"
    echo "GUI_SPOTLIGHT_SB_DRAG_OK steps=$STEPS offset=2 max=4"

    # --- Plain click on the thumb: no jump. Motion after
    # release: no scroll (drag really ended). Thumb at
    # offset 2 spans y=140..436, centre 288. ---
    click_card 669 288 1
    ENDS=$(grep -c "^SPOTLIGHT_SB_DRAG_END offset=2 " "$TMPDIR/session.log")
    [ "$ENDS" -eq 2 ] || fail "plain click no jump (ends=$ENDS)"
    BEFORE=$(grep -c "^SPOTLIGHT_SB_DRAG offset=" "$TMPDIR/session.log")
    xdotool mousemove $(($CX + 669)) $(($CY + 120)); sleep 0.6
    xdotool mousemove $(($CX + 340)) $(($CY + 200)); sleep 0.6
    AFTER=$(grep -c "^SPOTLIGHT_SB_DRAG offset=" "$TMPDIR/session.log")
    [ "$BEFORE" = "$AFTER" ] || fail "scroll after release ($BEFORE -> $AFTER)"
    echo "GUI_SPOTLIGHT_SB_CLICK_OK no-jump release-ends-drag"

    # --- Track click below the thumb: page on one screen
    # (8 rows: 2->4 clamped; zqxfile99.txt, previously
    # hidden by the .take(8) cap, is the last row). ---
    click_card 669 500 1
    TARGET=$(last_offset "$TMPDIR/session.log" "^SPOTLIGHT_SB_TRACK offset=")
    [ "$TARGET" = "4" ] || fail "track page to end (2 -> $TARGET)"
    sh scripts/ov-capture.sh "$OUT/light-spotlight-end.png" \
      || fail "capture end"
    echo "GUI_SPOTLIGHT_SB_TRACK_OK page-to-end 2->4"

    # --- Track click above the thumb: page back. Thumb
    # at offset 4 spans y=214..510. ---
    click_card 669 70 1
    TARGET2=$(last_offset "$TMPDIR/session.log" "^SPOTLIGHT_SB_TRACK offset=")
    [ "$TARGET2" = "0" ] || fail "track page back (4 -> $TARGET2)"
    echo "GUI_SPOTLIGHT_SB_TRACK_OK page-back 4->0"

    # --- Wheel over the header / outside the panel
    # scrolls nothing; wheel over the results scrolls
    # 3 rows/notch clamped at both ends. ---
    BEFORE=$(grep -c "^SPOTLIGHT_SCROLL " "$TMPDIR/session.log" || true)
    xdotool mousemove $(($CX + 340)) $(($CY + 30))
    xdotool click --repeat 3 --delay 60 4; sleep 0.5
    xdotool mousemove 60 60
    xdotool click --repeat 3 --delay 60 4; sleep 0.5
    AFTER=$(grep -c "^SPOTLIGHT_SCROLL " "$TMPDIR/session.log" || true)
    [ "$BEFORE" = "$AFTER" ] || fail "wheel outside results scrolled them ($BEFORE -> $AFTER)"
    xdotool mousemove $(($CX + 340)) $(($CY + 200))
    xdotool click --repeat 2 --delay 60 4; sleep 0.5
    WOFF=$(last_offset "$TMPDIR/session.log" "^SPOTLIGHT_SCROLL offset=")
    [ "$WOFF" = "4" ] || fail "wheel over results clamps at end (offset=$WOFF)"
    xdotool click --repeat 2 --delay 60 5; sleep 0.5
    WTOP=$(last_offset "$TMPDIR/session.log" "^SPOTLIGHT_SCROLL offset=")
    [ "$WTOP" = "0" ] || fail "wheel clamps at top (offset=$WTOP)"
    echo "GUI_SPOTLIGHT_SB_WHEEL_OK results-only clamped"

    # --- Keyboard: Down x11 selects the last result,
    # scroll follows to offset 4; Enter activates
    # exactly it. ---
    i=0; while [ $i -lt 11 ]; do xdotool key Down; sleep 0.15; i=$((i + 1)); done
    sleep 0.5
    grep -q "^SPOTLIGHT_SELECT sel=11 offset=4 max=4" "$TMPDIR/session.log" \
      || fail "Down x11 did not select last with scroll following"
    sh scripts/ov-capture.sh "$OUT/light-spotlight-keyboard.png" \
      || fail "capture keyboard"
    xdotool key Return; sleep 1
    grep -q "^SPOTLIGHT_ACTIVATE idx=11 kind=file title=zqxfile99.txt" "$TMPDIR/session.log" \
      || fail "Enter did not activate the last result"
    grep -q "Documents/zqxfile99.txt" "$TMPDIR/xdg-open.log" \
      || fail "xdg-open did not receive the last file path"
    echo "GUI_SPOTLIGHT_KEYBOARD_OK sel=11 offset=4 enter-activates-last"

    # --- Reopen: query change resets offset/selection;
    # then track-page to the end and click the last row
    # to activate that exact result again. ---
    open_spotlight
    i=0; while [ $i -lt 11 ]; do xdotool key Down; sleep 0.15; i=$((i + 1)); done
    sleep 0.5
    grep -q "^SPOTLIGHT_SELECT sel=11 offset=4 max=4" "$TMPDIR/session.log" \
      || fail "selection after reopen"
    xdotool type --delay 60 "9"; sleep 0.8
    grep -q "^SPOTLIGHT_RESET offset=4 sel=11" "$TMPDIR/session.log" \
      || fail "query change did not reset offset/selection"
    xdotool key BackSpace; sleep 0.8
    refresh_geo
    [ "$WH" -eq $((522 + 2 * MG)) ] \
      || fail "panel height after query restore (window h=$WH)"
    click_card 669 500 1
    TARGET3=$(last_offset "$TMPDIR/session.log" "^SPOTLIGHT_SB_TRACK offset=")
    [ "$TARGET3" = "4" ] || fail "track page to end after reset (0 -> $TARGET3)"
    click_card 340 484 1
    ACTS=$(grep -c "^SPOTLIGHT_ACTIVATE idx=11 kind=file title=zqxfile99.txt" "$TMPDIR/session.log")
    [ "$ACTS" -eq 2 ] || fail "click on last row activations ($ACTS)"
    OPENS=$(grep -c "Documents/zqxfile99.txt" "$TMPDIR/xdg-open.log")
    [ "$OPENS" -eq 2 ] || fail "xdg-open last file count ($OPENS)"
    echo "GUI_SPOTLIGHT_RESET_OK query-change offset=0 sel=0 last-row-click-activates"

    stop_session
}
run_light

# Dark run: repeat the drag.
run_dark() {
    start_session dark
    drag_y 214 251 288
    sleep 0.4
    grep -q "SPOTLIGHT_SB_DRAG_BEGIN offset=0 max=4 " "$TMPDIR/session.log" \
      || fail "drag begin (dark)"
    MID=$(last_offset "$TMPDIR/session.log" "^SPOTLIGHT_SB_DRAG offset=")
    [ "$MID" = "2" ] || fail "drag offset dark ($MID of 4)"
    sh scripts/ov-capture.sh "$OUT/dark-spotlight-dragging.png" \
      || fail "capture dragging (dark)"
    release_y 288 1
    grep -q "^SPOTLIGHT_SB_DRAG_END offset=2 max=4" "$TMPDIR/session.log" \
      || fail "drag end (dark)"
    xdotool key Escape; sleep 0.5
    echo "GUI_SPOTLIGHT_SB_DRAG_OK dark offset=2 max=4"
    stop_session
}
run_dark

python3 - <<'PYEOF' || fail "screenshots missing/identical"
import glob, hashlib
files = sorted(glob.glob("docs/screenshots/v0.0.92/*.png"))
assert len(files) == 5, files
hashes = {hashlib.md5(open(f, "rb").read()).hexdigest() for f in files}
assert len(hashes) == 5, "duplicate screenshots"
print("V092_SHOTS_OK", len(files))
PYEOF
python3 scripts/audit-broken-spaces.py "$OUT" || fail "broken spaces audit"
echo "V092_PROOF_OK"
