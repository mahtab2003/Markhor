#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# v033-proof.sh — v0.0.33 proof: three FEATURE-MATRIX rows closed.
#  (1) Player chapters: real ffprobe chapters from a chaptered MP4
#      (CLI + GUI list + click-to-seek + honest empty state).
#  (2) Notes tables + images: markdown table grid + inline image
#      rendered in the editor, persisted in the .md, txt export.
#  (3) Sticky Notes text styling: per-sticky bold/italic/underline +
#      opacity level, keyboard toggles, persisted in the store,
#      legacy store (no new fields) still loads.
# Real comp-on session under Xvfb; captures
# docs/screenshots/v0.0.33/ (light + dark).
# Cleanup is PID-scoped only (no name-based pkill).
set -e
cd "$(dirname "$0")/.."
export PATH="$HOME/.cargo/bin:$PATH"
export CARGO_BUILD_JOBS=2 LIBRARY_PATH="$PWD/tools/lib"
export TMPDIR="$PWD/target/tmp-build"; mkdir -p "$TMPDIR"
cargo build 2>/dev/null
cargo build --examples 2>/dev/null || true
export PATH="$PWD/target/debug:$PWD/assets/terminal:$PATH"
OUT=docs/screenshots/v0.0.33
mkdir -p "$OUT"; rm -f "$OUT"/*.png
. "$(dirname "$0")/proof-common.sh"
fail() {
    echo "V033_FAIL: $1"
    tail -20 "$TMPDIR/session.log" 2>/dev/null || true
    for f in "$TMPDIR"/player*.log "$TMPDIR"/notes*.log "$TMPDIR"/stickies*.log; do
        [ -f "$f" ] && { echo "--- $f"; tail -10 "$f"; }
    done
    exit 1
}
W=1920; H=1080
export HOME="$PWD/target/v033-home-$RUN_ID"
export TMPDIR="$PWD/target/v033-tmp-$RUN_ID"
rm -rf "$HOME" "$TMPDIR"
mkdir -p "$HOME/.config/markhor" "$HOME/.local/share/applications" \
  "$HOME/.local/share/markhor/notes" "$HOME/.cache/markhor" \
  "$HOME/Pictures" "$HOME/Documents" "$HOME/Desktop" \
  "$HOME/Downloads" "$HOME/Videos" "$TMPDIR"
cp assets/applications/*.desktop "$HOME/.local/share/applications/" 2>/dev/null || true
printf 'comp_mode = "on"\n' > "$HOME/.config/markhor/wm.toml"
printf 'mode = "light"\n' > "$HOME/.config/markhor/theme.toml"

# --- Fixtures ---
python3 - "$HOME" <<'PYEOF'
import os, sys
from PIL import Image, ImageDraw
home = sys.argv[1]
img = Image.new("RGB", (640, 360), (40, 140, 200))
d = ImageDraw.Draw(img)
d.rectangle([0, 0, 320, 180], fill=(200, 60, 60))
d.rectangle([320, 180, 640, 360], fill=(60, 200, 90))
d.ellipse([220, 80, 420, 280], fill=(242, 242, 245))
img.save(os.path.join(home, "Pictures", "Harbour.png"))
PYEOF
# Chaptered MP4: 12 s, chapters Intro 0-4 / Middle 4-8 / (untitled) 8-12.
cat > "$TMPDIR/chapters.txt" <<'EOF'
;FFMETADATA1
[CHAPTER]
TIMEBASE=1/1000
START=0
END=4000
title=Intro Part
[CHAPTER]
TIMEBASE=1/1000
START=4000
END=8000
title=Middle
[CHAPTER]
TIMEBASE=1/1000
START=8000
END=12000
EOF
ffmpeg -v error -f lavfi -i testsrc=size=640x360:rate=10:duration=12 \
  -f lavfi -i sine=frequency=440:duration=12 -i "$TMPDIR/chapters.txt" \
  -map 0:v -map 1:a -map_metadata 2 -c:v libx264 -pix_fmt yuv420p \
  -c:a aac -shortest "$HOME/Videos/chaptered.mp4"
ffmpeg -v error -f lavfi -i testsrc=size=640x360:rate=10:duration=6 \
  -c:v libx264 -pix_fmt yuv420p "$HOME/Videos/plain.mp4"

# Notes fixture: heading, bold/italic, table, image, missing image.
cat > "$HOME/.local/share/markhor/notes/Rich Note.md" <<EOF
# Rich Note

A paragraph with **bold words** and *italic words* in it.

| Fruit | Colour | Count |
| --- | --- | ---: |
| Apple | **red** | 12 |
| Pear | green | 7 |
| Plum | purple | 3 |

![Harbour picture]($HOME/Pictures/Harbour.png)

![Missing picture]($HOME/Pictures/not-there.png)
EOF

# Sticky Notes store: one styled+translucent, one legacy (no new fields).
python3 - "$HOME" <<'PYEOF'
import json, os, sys
home = sys.argv[1]
notes = [
  {"id": "styled1", "text": "Styled sticky\nbold italic underlined\nat 70 percent opacity",
   "colour": "pink", "x": 1400, "y": 140, "w": 300, "h": 190,
   "font_size": 15.0, "font_family": "", "bold": True, "italic": True,
   "underline": True, "opacity": 0.7, "float": False,
   "translucent": True, "collapsed": False, "saved_h": 190},
  {"id": "legacy1", "text": "Legacy sticky\nplain text, old store",
   "colour": "yellow", "x": 1400, "y": 380, "w": 300, "h": 150,
   "font_size": 0.0, "font_family": "", "float": False,
   "translucent": False, "collapsed": False, "saved_h": 150},
]
with open(os.path.join(home, ".local/share/markhor/stickies.json"), "w") as f:
    json.dump({"notes": notes}, f)
PYEOF

# --- (1) Player chapters CLI ---
markhor-player --chapters "$HOME/Videos/chaptered.mp4" > "$TMPDIR/chapters.log" 2>&1
cat "$TMPDIR/chapters.log"
grep -q "PLAYER_CHAPTER index=0 start=0.000 end=4.000 title=Intro Part" "$TMPDIR/chapters.log" \
  || fail "chapter 0 wrong"
grep -q "PLAYER_CHAPTER index=1 start=4.000 end=8.000 title=Middle" "$TMPDIR/chapters.log" \
  || fail "chapter 1 wrong"
grep -q "PLAYER_CHAPTER index=2 start=8.000 end=12.000 title=Chapter 3" "$TMPDIR/chapters.log" \
  || fail "untitled chapter fallback wrong"
grep -q "PLAYER_CHAPTERS_OK chapters=3" "$TMPDIR/chapters.log" || fail "chapters count"
markhor-player --chapters "$HOME/Videos/plain.mp4" > "$TMPDIR/chapters-plain.log" 2>&1
cat "$TMPDIR/chapters-plain.log"
grep -q "PLAYER_CHAPTERS_OK chapters=0" "$TMPDIR/chapters-plain.log" \
  || fail "plain file should report 0 chapters"
echo "PLAYER_CHAPTERS_CLI_OK"

# --- (2) Notes export: table cells + image alt survive as text ---
markhor-notes --export "$TMPDIR/rich.txt" "Rich" > "$TMPDIR/notes-export.log" 2>&1
cat "$TMPDIR/notes-export.log"
grep -q "NOTES_EXPORT_OK" "$TMPDIR/notes-export.log" || fail "notes txt export"
grep -q "Fruit" "$TMPDIR/rich.txt" || fail "table header lost in txt export"
grep -q "Apple" "$TMPDIR/rich.txt" || fail "table cell lost in txt export"
grep -q "\[Image: Harbour picture\]" "$TMPDIR/rich.txt" || fail "image alt lost in txt export"
if grep -q -- "---" "$TMPDIR/rich.txt"; then fail "table separator leaked into txt export"; fi
echo "NOTES_TABLE_IMAGE_EXPORT_OK"

# --- (3) Sticky Notes list: styled + legacy both load ---
markhor-stickies --list > "$TMPDIR/stickies-list.log" 2>&1
cat "$TMPDIR/stickies-list.log"
grep -q "styled1 | colour=pink .* bold=true italic=true underline=true opacity=0.7" \
  "$TMPDIR/stickies-list.log" || fail "styled sticky fields not loaded"
grep -q "legacy1 | colour=yellow .* bold=false italic=false underline=false opacity=0" \
  "$TMPDIR/stickies-list.log" || fail "legacy sticky defaults wrong"
echo "STICKIES_STYLE_LIST_OK"

export XDG_RUNTIME_DIR="$TMPDIR/run"; mkdir -p "$XDG_RUNTIME_DIR"; chmod 700 "$XDG_RUNTIME_DIR"
eval "$(dbus-daemon --session --fork --print-address=1 --print-pid=1 | awk 'NR==1{print "DBUS_SESSION_BUS_ADDRESS="$1} NR==2{print "DBUS_PID="$1}')"
export DBUS_SESSION_BUS_ADDRESS DBUS_PID
SLOG="$TMPDIR/session.log"; APP_PIDS=""
kill_pid() { [ -n "${1:-}" ] && kill "$1" 2>/dev/null || true; }
cleanup() {
    for p in $APP_PIDS; do
        for c in $(pgrep -P "$p" 2>/dev/null || true); do kill_pid "$c"; done
        kill_pid "$p"
    done
    if [ -n "${SESSION_PID:-}" ]; then
        for p in $(pgrep -P "$SESSION_PID" 2>/dev/null || true); do kill_pid "$p"; done
        kill_pid "$SESSION_PID"
    fi
    kill_pid "${DBUS_PID:-}"; kill_pid "${_XV:-}"
    rm -rf "$LOCKDIR" "$HOME" "$TMPDIR" 2>/dev/null || true
}
trap cleanup EXIT
cap() {
    _ov=$(xprop -root _MARKHOR_COMPOSITOR_OVERLAY 2>/dev/null | grep -o "0x[0-9a-f]*" | head -1)
    OV_ID="$_ov" OV_W=$W OV_H=$H OV_OUT="$TMPDIR/cap.rgb" \
        target/debug/examples/ovdump >/dev/null 2>&1 || fail "capture $1"
    python3 -c "
from PIL import Image
d = open('$TMPDIR/cap.rgb','rb').read()
Image.frombytes('RGB', ($W,$H), d, 'raw', 'BGRX').save('$OUT/$1.png')
"
    rm -f "$TMPDIR/cap.rgb"; echo "CAP_OK $1"
}
run_app() { # logfile args...
    _log=$1; shift
    "$@" >"$TMPDIR/$_log" 2>&1 &
    APP_PIDS="$APP_PIDS $!"; echo $!
}
stop_app() {
    for c in $(pgrep -P "$1" 2>/dev/null || true); do kill_pid "$c"; done
    kill_pid "$1"; sleep 0.8
}

Xvfb $DISP -screen 0 ${W}x${H}x24 >/dev/null 2>&1 &
_XV=$!; sleep 1; export DISPLAY=$DISP
markhor-session >"$SLOG" 2>&1 &
SESSION_PID=$!
i=0; while [ $i -lt 40 ]; do grep -q SESSION_STARTED "$SLOG" 2>/dev/null && break; sleep 0.5; i=$((i+1)); done
grep -q SESSION_STARTED "$SLOG" || fail "session did not start"
sleep 3

# Sticky Notes (session component restores seeded notes at x=1400).
xdotool mousemove 960 540; sleep 0.8
cap light-stickies-styled
# Click the legacy sticky body, toggle bold+underline on via keyboard.
xdotool mousemove 1550 460 click 1; sleep 0.8
xdotool key ctrl+b; sleep 0.5
xdotool key ctrl+u; sleep 0.8
cap light-stickies-toggled
markhor-stickies --list > "$TMPDIR/stickies-list2.log" 2>&1
cat "$TMPDIR/stickies-list2.log"
grep -q "legacy1 | colour=yellow .* bold=true italic=false underline=true" \
  "$TMPDIR/stickies-list2.log" || fail "keyboard style toggle not persisted"
echo "STICKIES_STYLE_TOGGLE_OK"

# Notes: table grid + inline image.
NPID=$(MARKHOR_NOTES_GEOMETRY=240,90,1200,760 run_app notes.log markhor-notes)
sleep 3; cap light-notes-rich
stop_app "$NPID"

# Player: chapter list, then click chapter 2 (Middle, starts 4.0).
PPID=$(MARKHOR_PLAYER_GEOMETRY=240,90,860,560 MARKHOR_PLAYER_NO_AUTOPLAY=1 \
  run_app player.log markhor-player "$HOME/Videos/chaptered.mp4")
sleep 3
grep -q "PLAYER_OPEN .* chapters=3" "$TMPDIR/player.log" || fail "player open chapters!=3"
cap light-player-chapters
# Chapter row 2 centre: window 240,90 + (698,355).
xdotool mousemove 938 445 click 1; sleep 2.5
grep -q "PLAYER_CHAPTER index=1 start=4.000 title=Middle" "$TMPDIR/player.log" \
  || fail "chapter click did not seek to Middle"
echo "PLAYER_CHAPTER_SEEK_OK"
cap light-player-chapter-playing
stop_app "$PPID"; sleep 1
# Honest empty state for a file without chapters.
PPID=$(MARKHOR_PLAYER_GEOMETRY=240,90,860,560 MARKHOR_PLAYER_NO_AUTOPLAY=1 \
  run_app player-plain.log markhor-player "$HOME/Videos/plain.mp4")
sleep 3
grep -q "PLAYER_OPEN .* chapters=0" "$TMPDIR/player-plain.log" || fail "plain open chapters!=0"
cap light-player-no-chapters
stop_app "$PPID"
echo "PLAYER_CHAPTERS_GUI_OK"

# Dark pass: notes + player chapters + stickies.
printf 'mode = "dark"\n' > "$HOME/.config/markhor/theme.toml"; sleep 3
NPID=$(MARKHOR_NOTES_GEOMETRY=240,90,1200,760 run_app notes-dark.log markhor-notes)
sleep 3; cap dark-notes-rich; stop_app "$NPID"
PPID=$(MARKHOR_PLAYER_GEOMETRY=240,90,860,560 MARKHOR_PLAYER_NO_AUTOPLAY=1 \
  run_app player-dark.log markhor-player "$HOME/Videos/chaptered.mp4")
sleep 3; cap dark-player-chapters; stop_app "$PPID"
xdotool mousemove 960 540; sleep 0.8
cap dark-stickies-styled
printf 'mode = "light"\n' > "$HOME/.config/markhor/theme.toml"; sleep 2

echo "V033_SHOTS $(ls $OUT/*.png | wc -l)"
python3 - "$OUT" <<'PYEOF' || fail "screenshot distinctness"
import glob, hashlib, sys
files = sorted(glob.glob(sys.argv[1] + "/*.png"))
hashes = [hashlib.md5(open(f,'rb').read()).hexdigest() for f in files]
assert len(files) >= 8, files
assert len(set(hashes)) == len(hashes), "duplicate screenshots"
print(f"SHOTS_DISTINCT_OK n={len(files)}")
PYEOF
echo "V033_PROOF_OK"
