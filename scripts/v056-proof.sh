#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# v056-proof.sh — v0.0.56 proof: the two failures deferred in
# v0.0.55, each audited to root cause:
#  1. phase3 "did not navigate into Projects": harness drift.
#     The tab bar moved Files content_top to y=112 (cell row 0
#     hit y=114..232); the proof double-clicked y=102, on the
#     tab strip. Product double-click navigation verified
#     working at the real cell centre; phase3-proof coordinates
#     corrected (cells, Trash sidebar row) + FILES_TITLE assert.
#     Here: double-click Projects, FILES_NAV + FILES_TITLE
#     asserted, light + dark screenshots.
#  2. customize Markpad wheel pagination: product bug, not
#     the wheel. markhor-launcher cached the app scan behind a 60 s
#     TTL, so apps installed seconds before reopening Markpad
#     were invisible (1 page, no dots; the proof's dot click
#     dismissed Markpad to the desktop and the wheel then did
#     nothing). Fix: scan_stamp invalidation in markhor-core
#     (install/edit/remove of a .desktop file), APPS_RESCAN log.
#     Here: open+close Markpad, install 40 apps, reopen
#     immediately, APPS_RESCAN count asserted, dot-click pages
#     (Markpad still open asserted), natural wheel-down
#     returns to page 1, traditional wheel-down advances.
# Captures docs/screenshots/v0.0.56/ (light + dark).
# Cleanup is PID-scoped only (no name-based pkill).
set -e
cd "$(dirname "$0")/.."
export PATH="$HOME/.cargo/bin:$PATH"
export CARGO_BUILD_JOBS=2 LIBRARY_PATH="$PWD/tools/lib"
export TMPDIR="$PWD/target/tmp-build"; mkdir -p "$TMPDIR"
cargo build 2>/dev/null
cargo build --examples 2>/dev/null
export PATH="$PWD/target/debug:$PATH"
OUT=docs/screenshots/v0.0.56
mkdir -p "$OUT"; rm -f "$OUT"/*.png "$OUT"/exclusions.json
. "$(dirname "$0")/proof-common.sh"
export HOME="$PWD/target/v056-home-$RUN_ID"
export TMPDIR="$PWD/target/v056-tmp-$RUN_ID"
rm -rf "$HOME" "$TMPDIR"
mkdir -p "$HOME/.config/markhor" "$HOME/Desktop" "$HOME/Documents" \
  "$HOME/Downloads" "$HOME/Pictures" "$HOME/Music" "$TMPDIR"
printf 'comp_mode = "on"\n' > "$HOME/.config/markhor/wm.toml"
export XDG_RUNTIME_DIR="$TMPDIR/run"; mkdir -p "$XDG_RUNTIME_DIR"; chmod 700 "$XDG_RUNTIME_DIR"
FIX="$HOME/fixture"; mkdir -p "$FIX/Projects"
echo "quarterly numbers" > "$FIX/Quarterly Report.txt"
echo "notes" > "$FIX/Projects/notes.txt"
convert -size 96x72 plasma:fractal "$FIX/chart.png" 2>/dev/null || true
fail() {
    echo "V056_FAIL: $1"
    tail -20 "$TMPDIR/session.log" 2>/dev/null || true
    tail -20 "$TMPDIR/files.log" 2>/dev/null || true
    exit 1
}
kill_pid() { [ -n "${1:-}" ] && kill "$1" 2>/dev/null || true; }
stop_session() {
    if [ -n "${SES_PID:-}" ]; then
        for c in $(pgrep -P "$SES_PID" 2>/dev/null || true); do kill_pid "$c"; done
        kill_pid "$SES_PID"; SES_PID=""
    fi
    kill_pid "${FILES_PID:-}"; FILES_PID=""
    sleep 1
}
cleanup() {
    stop_session
    kill_pid "${_XV:-}"
    if [ -z "${V056_KEEP:-}" ]; then
        rm -rf "$LOCKDIR" "$HOME" "$TMPDIR" 2>/dev/null || true
    else
        echo "V056_KEEP tmp=$TMPDIR home=$HOME"
        rm -rf "$LOCKDIR" 2>/dev/null || true
    fi
}
trap cleanup EXIT
Xvfb $DISP -screen 0 1280x800x24 >/dev/null 2>&1 &
_XV=$!; sleep 1; export DISPLAY=$DISP
eval "$(dbus-daemon --session --fork --print-address=1 --print-pid=1 | awk 'NR==1{print "DBUS_SESSION_BUS_ADDRESS="$1} NR==2{print "DBUS_PID="$1}')"
export DBUS_SESSION_BUS_ADDRESS
grid_sig() { convert "$OUT/$1" -crop 880x560+200+110 +repage -format "%#" info:; }
lp_open() { [ -n "$(xdotool search --onlyvisible --name markhor-launcher 2>/dev/null)" ]; }

run_mode() {
    mode=$1
    printf 'mode = "%s"\n' "$mode" > "$HOME/.config/markhor/theme.toml"
    : > "$TMPDIR/session.log"
    markhor-session >"$TMPDIR/session.log" 2>&1 &
    SES_PID=$!
    sleep 5
    grep -q "SESSION_STARTED" "$TMPDIR/session.log" || fail "session did not start ($mode)"

    # --- Files double-click navigation (real cell centre).
    MARKHOR_FILES_GEOMETRY=140,90,900,560 markhor-files "$FIX" >"$TMPDIR/files.log" 2>&1 &
    FILES_PID=$!
    sleep 3
    grep -q "FILES_READY" "$TMPDIR/files.log" || fail "files did not start ($mode)"
    FWID=$(xdotool search --class Markhor-files | head -1)
    X=$(xwininfo -id "$FWID" | awk '/Absolute upper-left X/ {print $4}')
    Y=$(xwininfo -id "$FWID" | awk '/Absolute upper-left Y/ {print $4}')
    # Cell 0 (Projects) centre: grid x0=206, cell 128, content_top=112.
    xdotool mousemove $((X + 266)) $((Y + 173)) click --repeat 2 1
    sleep 1
    grep -q "FILES_NAV path=$FIX/Projects" "$TMPDIR/files.log" \
      || fail "double-click did not navigate into Projects ($mode)"
    grep -q "FILES_TITLE Projects" "$TMPDIR/files.log" \
      || fail "title did not become Projects ($mode)"
    sh scripts/ov-capture.sh "$OUT/$mode-files-projects.png" \
      || fail "capture files $mode"
    echo "FILES_DCLICK_NAV_OK $mode"
    kill_pid "$FILES_PID"; FILES_PID=""; sleep 0.5

    if [ "$mode" = "light" ]; then
        # --- Fresh-install visibility: scan, install, reopen at once.
        markhorctl launcher launchpad >/dev/null; sleep 3
        lp_open || fail "launchpad did not open (pre-install)"
        markhorctl launcher launchpad >/dev/null; sleep 1
        mkdir -p "$HOME/.local/share/applications"
        for i in $(seq -w 1 40); do
            printf '[Desktop Entry]\nType=Application\nName=Proof App %s\nExec=/bin/true\nIcon=utilities-terminal\nTerminal=false\n' "$i" \
              > "$HOME/.local/share/applications/nxproof-$i.desktop"
        done
    fi
    markhorctl launcher launchpad >/dev/null; sleep 3
    lp_open || fail "launchpad did not open ($mode)"
    if [ "$mode" = "light" ]; then
        grep -qE "APPS_RESCAN count=(4[1-9]|[5-9][0-9]|[0-9]{3,})" "$TMPDIR/session.log" \
          || fail "freshly installed apps not rescanned on reopen"
        echo "APPS_FRESH_RESCAN_OK $(grep -o 'APPS_RESCAN count=[0-9]*' "$TMPDIR/session.log" | tail -1)"
    fi
    sh scripts/ov-capture.sh "$OUT/$mode-launchpad-page1.png" || fail "capture lp p1 $mode"
    SIG_A=$(grid_sig "$mode-launchpad-page1.png")
    xdotool mousemove 644 774 click 1; sleep 1
    lp_open || fail "page dot click dismissed Markpad instead of paging ($mode)"
    sh scripts/ov-capture.sh "$OUT/$mode-launchpad-page2.png" || fail "capture lp p2 $mode"
    SIG_B=$(grid_sig "$mode-launchpad-page2.png")
    [ "$SIG_A" != "$SIG_B" ] || fail "page dot click did not change page ($mode)"
    echo "LAUNCHPAD_DOT_PAGE_OK $mode"
    if [ "$mode" = "light" ]; then
        # Natural (default): wheel down steps back to page 1.
        xdotool mousemove 640 400 click 5; sleep 3
        lp_open || fail "natural wheel-down dismissed Markpad"
        sh scripts/ov-capture.sh "$TMPDIR/lp-natural.png" || fail "capture natural"
        SIG_C=$(convert "$TMPDIR/lp-natural.png" -crop 880x560+200+110 +repage -format "%#" info:)
        [ "$SIG_C" = "$SIG_A" ] || fail "natural wheel-down did not return to page 1"
        echo "LAUNCHPAD_NATURAL_WHEEL_OK"
        # Traditional: wheel down steps forward to page 2.
        printf 'scroll_direction = "traditional"\n' > "$HOME/.config/markhor/metrics.toml"
        sleep 2
        xdotool mousemove 640 400 click 5; sleep 3
        sh scripts/ov-capture.sh "$TMPDIR/lp-traditional.png" || fail "capture traditional"
        SIG_D=$(convert "$TMPDIR/lp-traditional.png" -crop 880x560+200+110 +repage -format "%#" info:)
        [ "$SIG_D" = "$SIG_B" ] || fail "traditional wheel-down did not advance to page 2"
        echo "LAUNCHPAD_TRADITIONAL_WHEEL_OK"
        rm -f "$HOME/.config/markhor/metrics.toml"
    fi
    markhorctl launcher launchpad >/dev/null; sleep 1
    stop_session
}
run_mode light
run_mode dark

python3 - <<'PYEOF' || fail "screenshots missing/identical"
import glob, hashlib
files = sorted(glob.glob("docs/screenshots/v0.0.56/*.png"))
assert len(files) == 6, files
hashes = {hashlib.md5(open(f, "rb").read()).hexdigest() for f in files}
assert len(hashes) == 6, "duplicate screenshots"
print("V056_SHOTS_OK", len(files))
PYEOF
python3 scripts/audit-broken-spaces.py "$OUT" || fail "broken spaces audit"
echo "V056_PROOF_OK"
