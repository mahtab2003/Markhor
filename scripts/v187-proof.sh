#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# v187-proof.sh — v0.0.187 proof. The Notes
# No Notes state used the fixed 600 px box
# centred at (sw+w)/2, so at narrow widths it
# clipped past the editor pane (at 700 wide:
# box 200..800 against the 300..700 pane).
# Now the empty box is pane-bounded
# (notes_empty_max_width) and centred on the
# pane, the format toolbar / footer buttons
# grow to measured labels and shrink inside
# their pane, headings ellipsise inside the
# sidebar, and neighbour text/hit widths
# clamp at 0.
#
# Deterministic gate: GUI under Xvfb 1280x720,
# seeded scratch HOME (no notes), light+dark,
# default + font_size 17, Notes 980 wide +
# real resize to narrow 700, real clicks on
# New Note / search field / Delete, a long
# line typed into the real editor and a query
# into the real search field. NOTES_EMPTY /
# NOTES_TOOLBAR geometry is machine-checked
# at every capture. Captures
# docs/screenshots/v0.0.187/. PID-scoped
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
OUT=docs/screenshots/v0.0.187
mkdir -p "$OUT"; rm -f "$OUT"/*.png "$OUT"/exclusions.json
. "$(dirname "$0")/proof-common.sh"
export HOME="$PWD/target/v187-home-$RUN_ID"
export TMPDIR="$PWD/target/v187-tmp-$RUN_ID"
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
    echo "V187_FAIL: $1"
    tail -30 "$TMPDIR/session.log" 2>/dev/null || true
    tail -30 "$TMPDIR/notes.log" 2>/dev/null || true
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
    if [ -z "${V187_KEEP:-}" ]; then
        rm -rf "$LOCKDIR" "$HOME" "$TMPDIR" 2>/dev/null || true
    else
        echo "V187_KEEP tmp=$TMPDIR home=$HOME"
        rm -rf "$LOCKDIR" 2>/dev/null || true
    fi
}
trap cleanup EXIT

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
    WID=$(xdotool search --class markhor-notes | head -1)
    [ -n "$WID" ] || fail "notes window not found"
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
start_notes() { # $1 geometry
    : > "$TMPDIR/notes.log"
    MARKHOR_NOTES_GEOMETRY=$1 markhor-notes >"$TMPDIR/notes.log" 2>&1 &
    APP_PID=$!
    wait_log "$TMPDIR/notes.log" "NOTES_READY notes=0" "notes did not start empty"
    wait_log "$TMPDIR/notes.log" "NOTES_EMPTY " "empty state did not paint"
    sleep 1
    win_xy
}
resize_notes() { # $1 width
    xdotool windowsize "$WID" "$1" 580
    sleep 1.5
    win_xy
}

# Machine-check the last NOTES_EMPTY line: box
# capped at notes_empty_max_width (600),
# centred on the pane, inside it; toolbar
# total inside ew. mode exact = default 980
# (600 box; toolbar 610 at default text, grown
# labels bounded to 624 = ew at font_size 17);
# bounded = narrow 700 (400 box, toolbar
# 344 = ew).
check_empty() { # $1 tag $2 mode(exact|bounded) $3 toolbar_total
    python3 - "$TMPDIR/notes.log" "$1" "$2" "$3" <<'PYEOF' || fail "empty ($1)"
import re, sys
rows = []
for l in open(sys.argv[1], errors="replace"):
    if l.startswith("NOTES_EMPTY "):
        rows.append(dict(re.findall(r"(\w+)=(-?\w+)", l)))
assert rows, "no NOTES_EMPTY line"
m = rows[-1]
px, pw, cx, w, ew, total = (int(m[k]) for k in
    ("px", "pw", "cx", "w", "ew", "toolbar_total"))
assert px == 300, m
assert w == min(600, pw), m
assert cx == px + pw // 2, m
assert cx - w // 2 >= px and cx + w // 2 <= px + pw, m
assert total <= ew, m
if sys.argv[3] == "exact":
    assert (pw, cx, w, ew, total) == (680, 640, 600, 624, int(sys.argv[4])), m
elif sys.argv[3] == "bounded":
    assert (pw, cx, w, ew, total) == (400, 500, 400, 344, 344), m
else:
    raise AssertionError(sys.argv[3])
print("GUI_NOTES_EMPTY_OK %s mode=%s px=%d pw=%d cx=%d w=%d ew=%d toolbar_total=%d"
      % (sys.argv[2], sys.argv[3], px, pw, cx, w, ew, total))
PYEOF
}

# Machine-check the last NOTES_TOOLBAR line
# (note selected): row inside ew, exact total.
check_toolbar() { # $1 tag $2 ew $3 total
    python3 - "$TMPDIR/notes.log" "$1" "$2" "$3" <<'PYEOF' || fail "toolbar ($1)"
import re, sys
rows = []
for l in open(sys.argv[1], errors="replace"):
    if l.startswith("NOTES_TOOLBAR "):
        d = dict(re.findall(r"(\w+)=([-\w,]+)", l))
        rows.append(d)
assert rows, "no NOTES_TOOLBAR line"
m = rows[-1]
ew, total = int(m["ew"]), int(m["total"])
widths = [int(x) for x in m["widths"].split(",")]
assert len(widths) == 8 and all(x >= 0 for x in widths), m
assert sum(widths) + 8 * 7 == total, m
assert total <= ew, m
assert (ew, total) == (int(sys.argv[3]), int(sys.argv[4])), m
print("GUI_NOTES_TOOLBAR_OK %s ew=%d total=%d widths=%s"
      % (sys.argv[2], ew, total, m["widths"]))
PYEOF
}

# Notes, light, default text, 980 wide: exact
# 600 box centred on the pane.
rm -f "$CFG/metrics.toml"
start_session light
start_notes 150,50,980,580
shot notes-light.png
check_empty notes-light exact 610
stop_app

# Notes, light, font_size 17, 980 wide: exact
# box; real resize to narrow 700: pane-bounded.
printf 'font_size = 17.0\n' > "$CFG/metrics.toml"
start_notes 150,50,980,580
shot notes-light-large.png
check_empty notes-light-large exact 624
resize_notes 700
shot notes-light-large-narrow.png
check_empty notes-light-large-narrow bounded 344
# Real click on New Note (sidebar footer):
# toolbar shrinks inside the narrow editor,
# a long typed line wraps inside it.
xdotool mousemove $(($WX + 69)) $(($WY + 554)) click 1
sleep 1
wait_log "$TMPDIR/notes.log" "NOTES_NEW " "new note not created"
xdotool type --delay 5 "A long line of note text that must wrap inside the narrow editor pane at large text size 187."
sleep 1
shot notes-light-large-narrow-editor.png
check_toolbar notes-light-large-narrow-editor 344 344
# Real click into the search field, type a
# non-matching query: sidebar No Results,
# field usable at narrow/font 17.
xdotool mousemove $(($WX + 150)) $(($WY + 28)) click 1
sleep 0.5
xdotool type --delay 5 "zzzz187"
sleep 1
shot notes-light-large-narrow-search.png
check_toolbar notes-light-large-narrow-search 344 344
# Clear the query, real click on Delete
# (sidebar footer): back to the bounded
# empty state.
xdotool key ctrl+a BackSpace
sleep 0.5
xdotool mousemove $(($WX + 187)) $(($WY + 554)) click 1
sleep 1
wait_log "$TMPDIR/notes.log" "NOTES_TRASH " "note not deleted"
shot notes-light-large-narrow-deleted.png
check_empty notes-light-large-narrow-deleted bounded 344
echo "GUI_NOTES_CLICKS_OK"
stop_app
rm -rf "$HOME/.local/share/markhor/notes"
rm -f "$CFG/metrics.toml"
stop_session

# Dark, font_size 17, 980 then narrow 700: bounded.
printf 'font_size = 17.0\n' > "$CFG/metrics.toml"
start_session dark
start_notes 150,50,980,580
resize_notes 700
shot notes-dark-large-narrow.png
check_empty notes-dark-large-narrow bounded 344
stop_app
rm -f "$CFG/metrics.toml"
stop_session

# Dark, default text, 980 wide: exact 600 box.
start_session dark
start_notes 150,50,980,580
shot notes-dark.png
check_empty notes-dark exact 610
stop_app
stop_session

python3 - <<'PYEOF' || fail "screenshots missing/identical"
import glob, hashlib
files = sorted(glob.glob("docs/screenshots/v0.0.187/*.png"))
assert len(files) == 8, files
hashes = {hashlib.md5(open(f, "rb").read()).hexdigest() for f in files}
assert len(hashes) == 8, "duplicate screenshots"
print("V187_SHOTS_OK", len(files))
PYEOF
python3 scripts/audit-broken-spaces.py "$OUT" || fail "broken spaces audit"
echo "V187_PROOF_OK"
