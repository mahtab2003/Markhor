#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# v055-proof.sh — v0.0.55 proof: the three deferred proof
# failures from v0.0.54, each audited to a harness root cause
# (no product bug):
#  1. comp-repaint: `xwd | convert` mis-parses the 24bpp
#     overlay XWD and reads wallpaper + frame titlebar back
#     pure black (GetImage of the same overlay: close light
#     #FF5F57, wallpaper present). Capture now via the shared
#     scripts/ov-capture.sh (GetImage); phase1/2/3 + customize
#     migrated too. Here: comp-on desktop light+dark, close
#     light + wallpaper + panel/Dock pixels asserted.
#  2. v045 contacts rename: Save moved down 90px in v0.0.50
#     (4+4 phone/email slots); the proof clicked the Notes
#     field. Here: rename Grace -> Gracie via the real Save
#     button, CONTACTS_SAVE logged, contacts.json persisted.
#  3. v048 sto-category: the v0.0.49 measured-width Store
#     toolbar moved the search clear-x left; the proof clicked
#     Sort, the filter stayed active, and category repainted
#     sidebar+content only (2 nodes, not 3). Here: search ->
#     clear-x (count restored, sort untouched) -> category
#     repaints sidebar+toolbar+content (scene segment = 3).
# Captures docs/screenshots/v0.0.55/ (light + dark).
# Cleanup is PID-scoped only (no name-based pkill).
set -e
cd "$(dirname "$0")/.."
export PATH="$HOME/.cargo/bin:$PATH"
export CARGO_BUILD_JOBS=2 LIBRARY_PATH="$PWD/tools/lib"
export TMPDIR="$PWD/target/tmp-build"; mkdir -p "$TMPDIR"
cargo build 2>/dev/null
cargo build --examples 2>/dev/null
export PATH="$PWD/target/debug:$PATH"
OUT=docs/screenshots/v0.0.55
mkdir -p "$OUT"; rm -f "$OUT"/*.png
. "$(dirname "$0")/proof-common.sh"
fail() {
    echo "V055_FAIL: $1"
    tail -20 "$TMPDIR/session.log" 2>/dev/null || true
    tail -20 "$TMPDIR/con.log" 2>/dev/null || true
    tail -20 "$TMPDIR/store.log" 2>/dev/null || true
    exit 1
}
W=1920; H=1080
export HOME="$PWD/target/v055-home-$RUN_ID"
export TMPDIR="$PWD/target/v055-tmp-$RUN_ID"
rm -rf "$HOME" "$TMPDIR"
mkdir -p "$HOME/.config/markhor" "$HOME/.local/share/markhor" "$HOME/.cache/markhor" "$TMPDIR"
printf 'mode = "light"\n' > "$HOME/.config/markhor/theme.toml"
printf 'comp_mode = "on"\n' > "$HOME/.config/markhor/wm.toml"
printf 'components = ["markhor-theme", "markhor-wm", "markhor-panel", "markhor-dock"]\n' \
  > "$HOME/.config/markhor/session.toml"
python3 - "$HOME" <<'PYEOF'
import json, os, sys
home = sys.argv[1]
con = {"sort": "first", "groups": [], "contacts": [
    {"id": "c1", "first": "Ada", "last": "Lovelace", "phones": ["111"],
     "emails": ["ada@example.com"], "address": "", "birthday": "",
     "org": "Engines Ltd", "notes": "First programmer"},
    {"id": "c2", "first": "Grace", "last": "Hopper", "phones": ["222"],
     "emails": ["grace@example.com"], "address": "", "birthday": "",
     "org": "Navy", "notes": ""}]}
json.dump(con, open(os.path.join(home, ".local/share/markhor/contacts.json"), "w"))
print("V055_SEED_OK")
PYEOF
export MARKHOR_SCENE_STATS="$TMPDIR/scene.log"
: > "$MARKHOR_SCENE_STATS"
export XDG_RUNTIME_DIR="$TMPDIR/run"; mkdir -p "$XDG_RUNTIME_DIR"; chmod 700 "$XDG_RUNTIME_DIR"
kill_pid() { [ -n "${1:-}" ] && kill "$1" 2>/dev/null || true; }
stop_session() {
    if [ -n "${SES_PID:-}" ]; then
        for c in $(pgrep -P "$SES_PID" 2>/dev/null || true); do kill_pid "$c"; done
        kill_pid "$SES_PID"; SES_PID=""
    fi
    kill_pid "${TERM_PID:-}"; TERM_PID=""
    sleep 1
}
cleanup() {
    stop_session
    kill_pid "${CON_PID:-}"; kill_pid "${STORE_PID:-}"
    kill_pid "${_XV:-}"
    if [ -z "${V055_KEEP:-}" ]; then
        rm -rf "$LOCKDIR" "$HOME" "$TMPDIR" 2>/dev/null || true
    else
        echo "V055_KEEP tmp=$TMPDIR home=$HOME"
        rm -rf "$LOCKDIR" 2>/dev/null || true
    fi
}
trap cleanup EXIT
cap() { scrot -a "$2" -o "$OUT/$1.png" || fail "capture $1"; echo "CAP_OK $1"; }
mark() { wc -l < "$MARKHOR_SCENE_STATS" 2>/dev/null || echo 0; }
seg_check() {
    python3 - "$MARKHOR_SCENE_STATS" "$1" "$2" "$3" "$4" "$5" "$6" <<'PYEOF' || fail "scene segment $2"
import sys
path, start, label, pid = sys.argv[1], int(sys.argv[2]), sys.argv[3], sys.argv[4]
lo, hi, expr = int(sys.argv[5]), int(sys.argv[6]), sys.argv[7]
frames = []
for i, line in enumerate(open(path)):
    if i < start:
        continue
    p = line.split()
    if len(p) != 6 or (pid != "0" and p[1] != pid):
        continue
    painted, total = p[5].split("/")
    if lo <= int(total) <= hi:
        frames.append((int(p[3]), int(p[4]), int(painted), int(total)))
print(f"SEG {label} frames={len(frames)} presented={sum(f[1] for f in frames)} "
      f"painted={sum(f[2] for f in frames)} detail={frames}")
assert frames, f"{label}: no scene frames pid={pid} total in [{lo},{hi}]"
assert eval(expr), f"{label}: {expr} over {frames}"
print(f"SEG_OK {label}")
PYEOF
}
Xvfb $DISP -screen 0 ${W}x${H}x24 >/dev/null 2>&1 &
_XV=$!; sleep 1; export DISPLAY=$DISP
xdotool mousemove 10 10

# --- 1. Comp-on desktop (light, then dark): framed terminal,
# wallpaper, panel, Dock — real overlay pixels via GetImage.
desktop_shot() {
    markhor-session >"$TMPDIR/session.log" 2>&1 &
    SES_PID=$!
    sleep 4
    grep -q "SESSION_STARTED" "$TMPDIR/session.log" || fail "session did not start ($1)"
    [ "$(xprop -root _MARKHOR_COMPOSITOR | grep -o '= 1')" = "= 1" ] \
      || fail "compositor off ($1)"
    xfce4-terminal >/dev/null 2>&1 &
    TERM_PID=$!
    sleep 3
    TWID=$(xdotool search --name "Terminal -" | head -1)
    [ -n "$TWID" ] || fail "terminal window not found ($1)"
    xdotool windowsize "$TWID" 1100 640 2>/dev/null || true
    xdotool windowmove "$TWID" 400 200 2>/dev/null || true
    sleep 1
    eval "$(xdotool getwindowgeometry --shell "$TWID")"
    echo "TERM_GEO $1 X=$X Y=$Y WIDTH=$WIDTH HEIGHT=$HEIGHT"
    sh scripts/ov-capture.sh "$OUT/$1-comp-desktop.png" $W $H \
      || fail "overlay capture $1"
    echo "CAP_OK $1-comp-desktop"
    python3 - "$OUT/$1-comp-desktop.png" "$X" "$Y" <<'PYEOF' || fail "desktop pixels $1"
import sys
from PIL import Image
im = Image.open(sys.argv[1]).convert("RGB")
x, y = int(sys.argv[2]), int(sys.argv[3])
# Close light: red pixels in the titlebar band above the
# client (band, not a single guessed point: the frame offset
# varies with move/resize sequencing).
reds = [(px, py) for py in range(y - 70, y) for px in range(x, x + 60)
        if im.getpixel((px, py))[0] > 200 and im.getpixel((px, py))[1] < 140]
close = im.getpixel(reds[len(reds) // 2]) if reds else (0, 0, 0)
wall = im.getpixel((1700, 500))
panel = {im.getpixel((px, 14)) for px in range(0, 1920, 16)}
dock = {im.getpixel((px, 1030)) for px in range(700, 1220, 8)}
print("DESKTOP_PX close=%s wallpaper=%s panel_colours=%d dock_colours=%d"
      % (close, wall, len(panel), len(dock)))
assert len(reds) > 50, f"close light not red: {len(reds)} red px, centre {close}"
assert wall != (0, 0, 0), "wallpaper black"
assert len(panel) > 10, "panel flat"
assert len(dock) > 10, "dock flat"
print("DESKTOP_PIXELS_OK")
PYEOF
    # Terminal interior exclusion for the broken-spaces audit,
    # measured from the real client geometry.
    python3 - "$OUT/exclusions.json" "$1-comp-desktop.png" "$X" "$Y" "$WIDTH" "$HEIGHT" <<'PYEOF'
import json, os, sys
path, name = sys.argv[1], sys.argv[2]
x, y, w, h = (int(v) for v in sys.argv[3:7])
data = json.load(open(path)) if os.path.exists(path) else {
    "_note": "Terminal client interior only (bare xfce4-terminal "
             "black body, measured client geometry). All other "
             "surfaces pass raw."}
data[name] = [[x, y, w, h]]
json.dump(data, open(path, "w"))
PYEOF
    stop_session
}
desktop_shot light
echo "COMP_DESKTOP_LIGHT_OK"

# --- 2. Contacts rename persists via the real Save button.
MARKHOR_CONTACTS_GEOMETRY="110,60,980,620" markhor-contacts >"$TMPDIR/con.log" 2>&1 &
CON_PID=$!
sleep 2
grep -q "CONTACTS_READY count=2" "$TMPDIR/con.log" || fail "contacts did not start"
WID=$(xdotool search --onlyvisible --name "Contacts" | head -1)
xdotool windowfocus --sync "$WID" 2>/dev/null || true; sleep 0.3
xdotool mousemove 256 245 click 1; sleep 1
xdotool mousemove 801 146 click 1; sleep 0.5
xdotool key ctrl+a; xdotool type "Gracie"; sleep 0.5
cap light-contacts-renamed 110,60,980,620
xdotool mousemove 485 601 click 1; sleep 1
grep -q "CONTACTS_SAVE" "$TMPDIR/con.log" \
  || fail "Save click did not reach the Save button"
grep -q "Gracie" "$HOME/.local/share/markhor/contacts.json" \
  || fail "contact rename not persisted to contacts.json"
echo "CONTACTS_RENAME_PERSIST_OK"
kill_pid "$CON_PID"; sleep 0.5; CON_PID=""

# --- 3. Store: search, clear-x, category scene segment.
MARKHOR_STORE_GEOMETRY="110,60,980,620" markhor-store >"$TMPDIR/store.log" 2>&1 &
STORE_PID=$!
_i=0
while ! grep -q "STORE_READY" "$TMPDIR/store.log" 2>/dev/null; do
    _i=$((_i + 1)); [ "$_i" -lt 60 ] || fail "store did not become ready"
    sleep 1
done
WID=$(xdotool search --onlyvisible --name "Markhor Store" | head -1)
xdotool windowfocus --sync "$WID" 2>/dev/null || true; sleep 0.3
cap light-store 110,60,980,620
xdotool mousemove 430 88 click 1; sleep 0.5
xdotool type "zzzqq"; sleep 1
grep -q "STORE_SEARCH query=zzzqq count=0" "$TMPDIR/store.log" \
  || fail "store search did not filter to zero"
cap light-store-search 110,60,980,620
xdotool mousemove 730 88 click 1; sleep 1
grep -qE "STORE_SEARCH count=[0-9]{4,}" "$TMPDIR/store.log" \
  || fail "clear click did not clear the search"
if grep -q "STORE_SORT" "$TMPDIR/store.log"; then
    fail "clear click hit Sort instead of the clear-x"
fi
echo "STORE_CLEAR_OK"
xdotool mousemove 410 88; sleep 0.5
M=$(mark)
xdotool mousemove 210 248 click 1; sleep 1
seg_check "$M" sto-category "$STORE_PID" 5 5 \
  "any(f[2] == 3 for f in frames) and all(f[2] <= 3 for f in frames)"
cap light-store-category 110,60,980,620
kill_pid "$STORE_PID"; sleep 0.5; STORE_PID=""

# --- Dark captures.
printf 'mode = "dark"\n' > "$HOME/.config/markhor/theme.toml"
desktop_shot dark
echo "COMP_DESKTOP_DARK_OK"
MARKHOR_CONTACTS_GEOMETRY="110,60,980,620" markhor-contacts >"$TMPDIR/con.log" 2>&1 &
CON_PID=$!; sleep 2; cap dark-contacts 110,60,980,620
kill_pid "$CON_PID"; sleep 0.5; CON_PID=""
MARKHOR_STORE_GEOMETRY="110,60,980,620" markhor-store >"$TMPDIR/store.log" 2>&1 &
STORE_PID=$!
_i=0
while ! grep -q "STORE_READY" "$TMPDIR/store.log" 2>/dev/null; do
    _i=$((_i + 1)); [ "$_i" -lt 60 ] || fail "dark store did not become ready"
    sleep 1
done
cap dark-store 110,60,980,620
kill_pid "$STORE_PID"; sleep 0.5; STORE_PID=""

python3 - <<'PYEOF' || fail "screenshots missing/identical"
import glob, hashlib
files = sorted(glob.glob("docs/screenshots/v0.0.55/*.png"))
assert len(files) == 8, files
hashes = {hashlib.md5(open(f, "rb").read()).hexdigest() for f in files}
assert len(hashes) == 8, "duplicate screenshots"
print("V055_SHOTS_OK", len(files))
PYEOF
python3 scripts/audit-broken-spaces.py "$OUT" "$OUT/exclusions.json" \
  || fail "broken spaces audit"
echo "V055_PROOF_OK"
