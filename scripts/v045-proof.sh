#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# v045-proof.sh — v0.0.45 proof: retained-scene migration,
# ecosystem tranche 3: markhor-contacts (backdrop/sidebar/
# editor/status/dialog nodes), markhor-fonts Font Book
# (backdrop/sidebar/preview/install strip), markhor-stickies
# (one scene per note window: backdrop/header band/body).
# MARKHOR_SCENE_STATS segment assertions:
#  - contacts re-clicking the selected row is 0/0; search
#    typing repaints the sidebar only; selecting the second
#    contact repaints sidebar + editor; editor typing the
#    editor only and Save persists the rename to
#    contacts.json.
#  - font book re-clicking All Fonts is 0/0; selecting a
#    family repaints sidebar + preview (install strip only
#    if the user/system flag differs); preview typing the
#    preview only; Validate with an empty path the strip
#    only (Install/Remove never clicked).
#  - stickies typing repaints the note body only and
#    persists to stickies.json; re-clicking the focused
#    note body is 0/0; focusing the second note repaints
#    one body node per note window.
# Captures docs/screenshots/v0.0.45/ (light + dark).
# Cleanup is PID-scoped only (no name-based pkill).
set -e
cd "$(dirname "$0")/.."
export PATH="$HOME/.cargo/bin:$PATH"
export CARGO_BUILD_JOBS=2 LIBRARY_PATH="$PWD/tools/lib"
export TMPDIR="$PWD/target/tmp-build"; mkdir -p "$TMPDIR"
cargo build 2>/dev/null
export PATH="$PWD/target/debug:$PATH"
OUT=docs/screenshots/v0.0.45
mkdir -p "$OUT"; rm -f "$OUT"/*.png
. "$(dirname "$0")/proof-common.sh"
fail() {
    echo "V045_FAIL: $1"
    tail -20 "$TMPDIR/con.log" 2>/dev/null || true
    tail -20 "$TMPDIR/fon.log" 2>/dev/null || true
    tail -20 "$TMPDIR/sti.log" 2>/dev/null || true
    exit 1
}
W=1920; H=1080
export HOME="$PWD/target/v045-home-$RUN_ID"
export TMPDIR="$PWD/target/v045-tmp-$RUN_ID"
rm -rf "$HOME" "$TMPDIR"
mkdir -p "$HOME/.config/markhor" "$HOME/.local/share/markhor" "$HOME/.cache/markhor" "$TMPDIR"
printf 'mode = "light"\n' > "$HOME/.config/markhor/theme.toml"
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
def note(i, text, colour, x, y):
    return {"id": i, "text": text, "colour": colour, "x": x, "y": y,
            "w": 260, "h": 190, "font_size": 0.0, "font_family": "",
            "bold": False, "italic": False, "underline": False,
            "opacity": 0.0, "float": False, "translucent": False,
            "collapsed": False, "saved_h": 190}
sti = {"notes": [note("s1", "Alpha sticky\nProof note", "yellow", 120, 120),
                 note("s2", "Beta sticky\nSecond note", "pink", 430, 140)]}
json.dump(sti, open(os.path.join(home, ".local/share/markhor/stickies.json"), "w"))
print("V045_SEED_OK")
PYEOF
export MARKHOR_SCENE_STATS="$TMPDIR/scene.log"
: > "$MARKHOR_SCENE_STATS"
export XDG_RUNTIME_DIR="$TMPDIR/run"; mkdir -p "$XDG_RUNTIME_DIR"; chmod 700 "$XDG_RUNTIME_DIR"
kill_pid() { [ -n "${1:-}" ] && kill "$1" 2>/dev/null || true; }
cleanup() {
    kill_pid "${CON_PID:-}"; kill_pid "${FON_PID:-}"; kill_pid "${STI_PID:-}"
    kill_pid "${_XV:-}"
    if [ -z "${V045_KEEP:-}" ]; then
        rm -rf "$LOCKDIR" "$HOME" "$TMPDIR" 2>/dev/null || true
    else
        echo "V045_KEEP tmp=$TMPDIR home=$HOME"
        rm -rf "$LOCKDIR" 2>/dev/null || true
    fi
}
trap cleanup EXIT
cap() { scrot -a "$2" -o "$OUT/$1.png" || fail "capture $1"; echo "CAP_OK $1"; }
CON_GEO=110,60,980,620
FON_GEO=150,100,940,600
STI_GEO=120,120,260,190
STI2_GEO=430,140,260,190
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
focus_win() {
    _wid=$(xdotool search --onlyvisible --name "$1" | head -1)
    [ -n "$_wid" ] || fail "window $1 not found"
    xdotool windowfocus --sync "$_wid" 2>/dev/null || true
    sleep 0.3
}
Xvfb $DISP -screen 0 ${W}x${H}x24 >/dev/null 2>&1 &
_XV=$!; sleep 1; export DISPLAY=$DISP
xdotool mousemove 10 10

# --- Contacts (light): unchanged, search, select, rename+save.
MARKHOR_CONTACTS_GEOMETRY="110,60,980,620" markhor-contacts >"$TMPDIR/con.log" 2>&1 &
CON_PID=$!
sleep 2
grep -q "CONTACTS_READY count=2" "$TMPDIR/con.log" || fail "contacts did not start"
focus_win "Contacts"
cap light-contacts $CON_GEO
# Re-click the selected Ada row (rel 146,133): 0/0.
M=$(mark)
xdotool mousemove 256 193 click 1; sleep 1
seg_check "$M" con-unchanged "$CON_PID" 4 4 \
  "any(f[2] == 0 and f[1] == 0 for f in frames) and all(f[2] == 0 for f in frames)"
# Search typing (field rel 146,84): sidebar only.
xdotool mousemove 256 144 click 1; sleep 0.5
M=$(mark)
xdotool type "Ada"; sleep 1
seg_check "$M" con-search-typing "$CON_PID" 4 4 \
  "any(f[2] == 1 for f in frames) and all(f[2] <= 1 for f in frames)"
cap light-contacts-search $CON_GEO
xdotool key ctrl+a; xdotool key BackSpace; sleep 0.5
# Select Grace (rel 146,185): sidebar + editor.
M=$(mark)
xdotool mousemove 256 245 click 1; sleep 1
seg_check "$M" con-select "$CON_PID" 4 4 \
  "any(f[2] == 2 for f in frames) and all(f[2] <= 2 for f in frames)"
cap light-contacts-selected $CON_GEO
# Rename in the First-name field (rel 691,86): editor only,
# then Save (rel 375,541 — moved down by the v0.0.50 4+4
# phone/email slots; the old 451 click landed in the Notes
# field) persists to contacts.json.
xdotool mousemove 801 146 click 1; sleep 0.5
xdotool key ctrl+a
M=$(mark)
xdotool type "Gracie"; sleep 1
seg_check "$M" con-editor-typing "$CON_PID" 4 4 \
  "any(f[2] == 1 for f in frames) and all(f[2] <= 1 for f in frames)"
xdotool mousemove 485 601 click 1; sleep 1
grep -q "CONTACTS_SAVE" "$TMPDIR/con.log" \
  || fail "Save click did not reach the Save button"
grep -q "Gracie" "$HOME/.local/share/markhor/contacts.json" \
  || fail "contact rename not persisted to contacts.json"
kill_pid "$CON_PID"; sleep 0.5; CON_PID=""

# --- Font Book (light): unchanged, select, preview, validate.
MARKHOR_FONTS_GEOMETRY="150,100,940,600" markhor-fonts >"$TMPDIR/fon.log" 2>&1 &
FON_PID=$!
sleep 2
grep -q "FONTS_READY families=" "$TMPDIR/fon.log" || fail "font book did not start"
focus_win "Font"
cap light-fontbook $FON_GEO
# Re-click the active All Fonts collection (rel 125,51): 0/0.
M=$(mark)
xdotool mousemove 275 151 click 1; sleep 1
seg_check "$M" fon-unchanged "$FON_PID" 4 4 \
  "any(f[2] == 0 and f[1] == 0 for f in frames) and all(f[2] == 0 for f in frames)"
# Select the second family row (rel 125,217): sidebar +
# preview (+ install strip only if user/system flag differs).
M=$(mark)
xdotool mousemove 275 317 click 1; sleep 1
seg_check "$M" fon-select "$FON_PID" 4 4 \
  "any(2 <= f[2] <= 3 for f in frames) and all(f[2] <= 3 for f in frames)"
cap light-fontbook-selected $FON_GEO
# Preview text typing (field rel 597,122): preview only.
xdotool mousemove 747 222 click 1; sleep 0.5
M=$(mark)
xdotool type "Z"; sleep 1
seg_check "$M" fon-preview-typing "$FON_PID" 4 4 \
  "any(f[2] == 1 for f in frames) and all(f[2] <= 1 for f in frames)"
# Validate with an empty install path (rel 646,510): strip
# only, status line; Install/Remove are never clicked.
M=$(mark)
xdotool mousemove 796 610 click 1; sleep 1
seg_check "$M" fon-validate "$FON_PID" 4 4 \
  "any(f[2] == 1 for f in frames) and all(f[2] <= 1 for f in frames)"
kill_pid "$FON_PID"; sleep 0.5; FON_PID=""

# --- Sticky Notes (light): focus, typing+persist, unchanged, refocus.
markhor-stickies >"$TMPDIR/sti.log" 2>&1 &
STI_PID=$!
sleep 2
grep -q "STICKIES_READY notes=2" "$TMPDIR/sti.log" || fail "stickies did not start"
cap light-stickies $STI_GEO
# Click the Alpha note body (abs 200,200): body node only.
M=$(mark)
xdotool mousemove 200 200 click 1; sleep 1
seg_check "$M" sti-focus "$STI_PID" 3 3 \
  "all(f[2] <= 1 for f in frames)"
# Typing repaints the body only and persists immediately.
M=$(mark)
xdotool type "Z"; sleep 1
seg_check "$M" sti-typing "$STI_PID" 3 3 \
  "any(f[2] == 1 for f in frames) and all(f[2] <= 1 for f in frames)"
grep -q "Proof noteZ" "$HOME/.local/share/markhor/stickies.json" \
  || fail "sticky typing not persisted to stickies.json"
cap light-stickies-typed $STI_GEO
# Re-click the focused note body: 0/0.
M=$(mark)
xdotool mousemove 200 200 click 1; sleep 1
seg_check "$M" sti-unchanged "$STI_PID" 3 3 \
  "any(f[2] == 0 and f[1] == 0 for f in frames) and all(f[2] == 0 for f in frames)"
# Focus the Beta note (abs 510,220): one body node per note.
M=$(mark)
xdotool mousemove 510 220 click 1; sleep 1
seg_check "$M" sti-refocus "$STI_PID" 3 3 \
  "any(f[2] == 1 for f in frames) and all(f[2] <= 1 for f in frames)"
cap light-stickies-second $STI2_GEO
kill_pid "$STI_PID"; sleep 0.5; STI_PID=""

# --- Dark captures (restart each app under dark theme). ---
printf 'mode = "dark"\n' > "$HOME/.config/markhor/theme.toml"
MARKHOR_CONTACTS_GEOMETRY="110,60,980,620" markhor-contacts >"$TMPDIR/con.log" 2>&1 &
CON_PID=$!; sleep 2; cap dark-contacts $CON_GEO
kill_pid "$CON_PID"; sleep 0.5; CON_PID=""
MARKHOR_FONTS_GEOMETRY="150,100,940,600" markhor-fonts >"$TMPDIR/fon.log" 2>&1 &
FON_PID=$!; sleep 2; cap dark-fontbook $FON_GEO
kill_pid "$FON_PID"; sleep 0.5; FON_PID=""
markhor-stickies >"$TMPDIR/sti.log" 2>&1 &
STI_PID=$!; sleep 2; cap dark-stickies $STI_GEO
kill_pid "$STI_PID"; sleep 0.5; STI_PID=""
python3 - <<'PYEOF' || fail "screenshots missing/identical"
import glob, hashlib
files = sorted(glob.glob("docs/screenshots/v0.0.45/*.png"))
assert len(files) == 11, files
hashes = {hashlib.md5(open(f, "rb").read()).hexdigest() for f in files}
assert len(hashes) == 11, "duplicate screenshots"
print("V045_SHOTS_OK", len(files))
PYEOF
echo "V045_PROOF_OK"
