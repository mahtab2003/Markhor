#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# v048-proof.sh — v0.0.48 proof: retained-scene migration,
# ecosystem tranche 6 (final): markhor-screenshot (chooser
# backdrop/modes/options/save, annotator backdrop/toolbar/
# canvas/status, region overlay backdrop/selection,
# thumbnail card/image/caption), markhor-store (backdrop/
# sidebar/toolbar/content/status), markhor-voicememos
# (backdrop/header/list/waveform+status).
# MARKHOR_SCENE_STATS segment assertions:
#  - screenshot chooser empty click is 0/0; folder typing
#    repaints the save node only; Thumbnail toggle options
#    + save and persists to screenshot.toml; Full Screen
#    and region captures write real PNGs in Xvfb (region
#    drag repaints the selection node only). Annotator
#    Escape is 0/0; tool click toolbar + status; pen drag
#    canvas, commit toolbar + canvas + status; Undo/Redo
#    the same; Save toolbar + status and rewrites the PNG.
#  - store row hover repaints content only (hover is
#    rendered, so hashed); search typing/clear and sort
#    toolbar + content; category sidebar + toolbar +
#    content; detail open/back sidebar + toolbar +
#    content; Preview changes status (+content unpress);
#    Installed/Updates/Browse tabs sidebar + toolbar +
#    content (+status on Updates refresh). No install is
#    attempted: the honest PackageKit blocker is asserted
#    from the app log (pk=unavailable, no system bus).
#  - voicememos empty click is 0/0; rename typing header
#    only; Rename header + list + waveform and renames the
#    seeded file; Export waveform/status only and writes
#    Downloads; select header + list + waveform; Trim
#    toggle header + list + waveform; search typing header
#    (+list when the filter changes). Seeded WAV memos, no
#    microphone required, playback never started.
# Captures docs/screenshots/v0.0.48/ (light + dark).
# Cleanup is PID-scoped only (no name-based pkill).
set -e
cd "$(dirname "$0")/.."
export PATH="$HOME/.cargo/bin:$PATH"
export CARGO_BUILD_JOBS=2 LIBRARY_PATH="$PWD/tools/lib"
export TMPDIR="$PWD/target/tmp-build"; mkdir -p "$TMPDIR"
cargo build 2>/dev/null
export PATH="$PWD/target/debug:$PATH"
OUT=docs/screenshots/v0.0.48
mkdir -p "$OUT"; rm -f "$OUT"/*.png
. "$(dirname "$0")/proof-common.sh"
fail() {
    echo "V048_FAIL: $1"
    tail -20 "$TMPDIR/shot.log" 2>/dev/null || true
    tail -20 "$TMPDIR/store.log" 2>/dev/null || true
    tail -20 "$TMPDIR/vm.log" 2>/dev/null || true
    exit 1
}
W=1920; H=1080
export HOME="$PWD/target/v048-home-$RUN_ID"
export TMPDIR="$PWD/target/v048-tmp-$RUN_ID"
rm -rf "$HOME" "$TMPDIR"
mkdir -p "$HOME/.config/markhor" "$HOME/.local/share/markhor/memos" \
  "$HOME/.cache/markhor" "$HOME/Pictures/Screenshots" "$HOME/Downloads" "$TMPDIR"
printf 'mode = "light"\n' > "$HOME/.config/markhor/theme.toml"
python3 - "$HOME" <<'PYEOF'
import math, os, struct, sys, wave
from PIL import Image, ImageDraw
home = sys.argv[1]
# Voice Notes: two seeded PCM WAVs (waveform peaks parse).
for name, freq in (("alpha-memo", 440), ("beta-memo", 660)):
    path = os.path.join(home, ".local/share/markhor/memos", name + ".wav")
    with wave.open(path, "wb") as wf:
        wf.setnchannels(1); wf.setsampwidth(2); wf.setframerate(44100)
        frames = b"".join(
            struct.pack("<h", int(12000 * math.sin(2 * math.pi * freq * i / 44100)
                                  * (0.4 + 0.6 * abs(math.sin(i / 9000)))))
            for i in range(44100 * 2))
        wf.writeframes(frames)
# Screenshot annotator: one seeded picture.
img = Image.new("RGB", (640, 480), (90, 150, 220))
d = ImageDraw.Draw(img)
for y in range(480):
    d.line([0, y, 640, y], fill=(90, 150 - y // 8, 220 - y // 6))
d.ellipse([440, 60, 560, 180], fill=(250, 220, 90))
d.polygon([(0, 480), (220, 260), (430, 480)], fill=(70, 110, 80))
img.save(os.path.join(home, "Pictures", "annotate.png"))
print("V048_SEED_OK")
PYEOF
export MARKHOR_SCENE_STATS="$TMPDIR/scene.log"
: > "$MARKHOR_SCENE_STATS"
export XDG_RUNTIME_DIR="$TMPDIR/run"; mkdir -p "$XDG_RUNTIME_DIR"; chmod 700 "$XDG_RUNTIME_DIR"
kill_pid() { [ -n "${1:-}" ] && kill "$1" 2>/dev/null || true; }
cleanup() {
    kill_pid "${SHOT_PID:-}"; kill_pid "${STORE_PID:-}"; kill_pid "${VM_PID:-}"
    kill_pid "${_XV:-}"
    if [ -z "${V048_KEEP:-}" ]; then
        rm -rf "$LOCKDIR" "$HOME" "$TMPDIR" 2>/dev/null || true
    else
        echo "V048_KEEP tmp=$TMPDIR home=$HOME"
        rm -rf "$LOCKDIR" 2>/dev/null || true
    fi
}
trap cleanup EXIT
cap() { scrot -a "$2" -o "$OUT/$1.png" || fail "capture $1"; echo "CAP_OK $1"; }
SHOT_GEO=200,120,560,430
STORE_GEO=110,60,980,620
VM_GEO=170,110,760,540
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

# --- Screenshot chooser (light): unchanged, folder typing,
# thumbnail toggle, full + region captures.
markhor-screenshot >"$TMPDIR/shot.log" 2>&1 &
SHOT_PID=$!
sleep 2
grep -q "SCREENSHOT_READY" "$TMPDIR/shot.log" || fail "screenshot chooser did not start"
focus_win "Screenshot"
cap light-screenshot $SHOT_GEO
# Empty-area click (rel 500,40): nothing changes, 0/0.
M=$(mark)
xdotool mousemove 700 160 click 1; sleep 1
seg_check "$M" shot-unchanged "$SHOT_PID" 4 4 \
  "any(f[2] == 0 and f[1] == 0 for f in frames) and all(f[2] == 0 for f in frames)"
# Folder typing (field rel 200,290): save node only.
xdotool mousemove 400 410 click 1; sleep 0.5
M=$(mark)
xdotool type "x"; sleep 1
seg_check "$M" shot-folder-typing "$SHOT_PID" 4 4 \
  "any(f[2] == 1 for f in frames) and all(f[2] <= 1 for f in frames)"
xdotool key BackSpace; sleep 0.5
# Thumbnail toggle off (rel 500,219): options + save,
# persists to screenshot.toml (so captures below do not
# block on the floating thumbnail).
xdotool mousemove 700 160 click 1; sleep 0.5
M=$(mark)
xdotool mousemove 700 339 click 1; sleep 1
seg_check "$M" shot-thumb-toggle "$SHOT_PID" 4 4 \
  "any(f[2] == 2 for f in frames) and all(f[2] <= 2 for f in frames)"
grep -q "show_thumbnail = false" "$HOME/.config/markhor/screenshot.toml" \
  || fail "thumbnail toggle not persisted to screenshot.toml"
# Full Screen (card rel 98,130): real PNG written.
M=$(mark)
xdotool mousemove 298 250 click 1; sleep 2
seg_check "$M" shot-full-capture "$SHOT_PID" 4 4 \
  "all(f[2] <= 1 for f in frames)"
grep -q "SCREENSHOT_SAVED" "$TMPDIR/shot.log" || fail "full capture not saved"
ls "$HOME/Pictures/Screenshots/"*.png >/dev/null 2>&1 \
  || fail "full capture PNG missing"
cap light-screenshot-captured $SHOT_GEO
# Select Region (card rel 258,130), drag on the overlay:
# selection node only (2-node overlay frames), PNG written.
xdotool mousemove 458 250 click 1; sleep 1
M=$(mark)
xdotool mousemove 300 300 mousedown 1
xdotool mousemove 500 420; sleep 0.4
xdotool mousemove 640 520; sleep 0.4
seg_check "$M" shot-region-drag "$SHOT_PID" 2 2 \
  "any(f[2] == 1 for f in frames) and all(f[2] <= 1 for f in frames)"
xdotool mouseup 1; sleep 2
grep -q "Region capture finished\|SCREENSHOT_SAVED" "$TMPDIR/shot.log" \
  || fail "region capture did not finish"
[ "$(ls "$HOME/Pictures/Screenshots/"*.png | wc -l)" -ge 2 ] \
  || fail "region capture PNG missing"
kill_pid "$SHOT_PID"; sleep 0.5; SHOT_PID=""

# --- Screenshot annotator (light): unchanged, tool, pen
# drag + commit, undo, redo, save.
cp "$HOME/Pictures/annotate.png" "$TMPDIR/annotate-before.png"
markhor-screenshot --annotate "$HOME/Pictures/annotate.png" >"$TMPDIR/shot.log" 2>&1 &
SHOT_PID=$!
sleep 2
grep -q "SCREENSHOT_ANNOTATE_READY" "$TMPDIR/shot.log" || fail "annotator did not start"
focus_win "Annotate"
ANN_GEO=$(grep -o "width=[0-9]* height=[0-9]*" "$TMPDIR/shot.log" | head -1 \
  | sed 's/width=/90,60,/; s/ height=/,/')
cap light-annotate "$ANN_GEO"
# Escape with no stroke in progress: 0/0.
M=$(mark)
xdotool key Escape; sleep 1
seg_check "$M" ann-unchanged "$SHOT_PID" 4 4 \
  "any(f[2] == 0 and f[1] == 0 for f in frames) and all(f[2] == 0 for f in frames)"
# Rectangle tool (rel 234,29): toolbar + status.
M=$(mark)
xdotool mousemove 324 89 click 1; sleep 1
seg_check "$M" ann-tool "$SHOT_PID" 4 4 \
  "any(f[2] == 2 for f in frames) and all(f[2] <= 2 for f in frames)"
grep -q "SCREENSHOT_ANNOTATE_TOOL tool=rectangle" "$TMPDIR/shot.log" \
  || fail "rectangle tool not selected"
# Pen tool back (rel 42,29), then drag on the canvas:
# motion canvas only, commit toolbar + canvas + status.
xdotool mousemove 132 89 click 1; sleep 0.5
M=$(mark)
xdotool mousemove 290 260 mousedown 1
xdotool mousemove 410 360; sleep 0.4
seg_check "$M" ann-pen-drag "$SHOT_PID" 4 4 \
  "any(f[2] == 1 for f in frames) and all(f[2] <= 1 for f in frames)"
M=$(mark)
xdotool mousemove 490 320; sleep 0.3
xdotool mouseup 1; sleep 1
seg_check "$M" ann-pen-commit "$SHOT_PID" 4 4 \
  "any(f[2] == 3 for f in frames) and all(f[2] <= 3 for f in frames)"
grep -q "SCREENSHOT_ANNOTATE_OP tool=pen count=1" "$TMPDIR/shot.log" \
  || fail "pen op not recorded"
cap light-annotate-mark "$ANN_GEO"
# Undo (rel 476,29) then Redo (rel 544,29):
# toolbar + canvas + status each.
M=$(mark)
xdotool mousemove 566 89 click 1; sleep 1
seg_check "$M" ann-undo "$SHOT_PID" 4 4 \
  "any(f[2] == 3 for f in frames) and all(f[2] <= 3 for f in frames)"
M=$(mark)
xdotool mousemove 634 89 click 1; sleep 1
seg_check "$M" ann-redo "$SHOT_PID" 4 4 \
  "any(f[2] == 3 for f in frames) and all(f[2] <= 3 for f in frames)"
# Save (rel 818,29): toolbar + status, PNG rewritten.
M=$(mark)
xdotool mousemove 908 89 click 1; sleep 1
seg_check "$M" ann-save "$SHOT_PID" 4 4 \
  "any(f[2] == 2 for f in frames) and all(f[2] <= 2 for f in frames)"
cmp -s "$HOME/Pictures/annotate.png" "$TMPDIR/annotate-before.png" \
  && fail "annotated PNG not rewritten on Save"
kill_pid "$SHOT_PID"; sleep 0.5; SHOT_PID=""

# --- Store (light): hover, search, category, sort, detail,
# preview, tabs. No install attempted (honest blocker).
MARKHOR_STORE_GEOMETRY="110,60,980,620" markhor-store >"$TMPDIR/store.log" 2>&1 &
STORE_PID=$!
_i=0
while ! grep -q "STORE_READY" "$TMPDIR/store.log" 2>/dev/null; do
    _i=$((_i + 1)); [ "$_i" -lt 60 ] || fail "store did not become ready"
    sleep 1
done
grep -q "pk=unavailable" "$TMPDIR/store.log" \
  || fail "expected honest PackageKit blocker (pk=unavailable)"
PKGS=$(sed -n 's/.*STORE_READY packages=\([0-9]*\).*/\1/p' "$TMPDIR/store.log" | head -1)
[ -n "$PKGS" ] && [ "$PKGS" -gt 1000 ] || fail "store catalogue too small ($PKGS)"
echo "STORE_CATALOGUE_OK packages=$PKGS blocker=pk-unavailable"
focus_win "Markhor Store"
cap light-store $STORE_GEO
# Row hover (settle over a non-control toolbar strip
# first, then the first row rel 300,84): content only.
xdotool mousemove 510 110; sleep 0.5
M=$(mark)
xdotool mousemove 410 144; sleep 1
seg_check "$M" sto-row-hover "$STORE_PID" 5 5 \
  "any(f[2] == 1 for f in frames) and all(f[2] <= 1 for f in frames)"
# Search typing (field rel 320,28): toolbar + content.
xdotool mousemove 430 88 click 1; sleep 0.5
M=$(mark)
xdotool type "zzzqq"; sleep 1
seg_check "$M" sto-search-typing "$STORE_PID" 5 5 \
  "any(f[2] == 2 for f in frames) and all(f[2] <= 2 for f in frames)"
grep -q "STORE_SEARCH query=zzzqq count=0" "$TMPDIR/store.log" \
  || fail "store search did not filter to zero"
cap light-store-search $STORE_GEO
# Clear search (x rel 620,28 — the v0.0.49 measured-width
# toolbar moved it left; the old 655 click hit Sort, left
# the filter active, and sto-category then repainted only
# sidebar+content): toolbar + content.
M=$(mark)
xdotool mousemove 730 88 click 1; sleep 1
grep -qE "STORE_SEARCH count=[0-9]{4,}" "$TMPDIR/store.log" \
  || fail "clear click did not clear the search"
seg_check "$M" sto-search-clear "$STORE_PID" 5 5 \
  "any(f[2] == 2 for f in frames) and all(f[2] <= 2 for f in frames)"
# Second category (rel 100,188): sidebar + toolbar + content.
xdotool mousemove 410 88; sleep 0.5
M=$(mark)
xdotool mousemove 210 248 click 1; sleep 1
seg_check "$M" sto-category "$STORE_PID" 5 5 \
  "any(f[2] == 3 for f in frames) and all(f[2] <= 3 for f in frames)"
# Back to All Packages (rel 100,157).
M=$(mark)
xdotool mousemove 210 217 click 1; sleep 1
seg_check "$M" sto-category-all "$STORE_PID" 5 5 \
  "any(f[2] == 3 for f in frames) and all(f[2] <= 3 for f in frames)"
# Sort cycle (rel 737,28): toolbar + content.
M=$(mark)
xdotool mousemove 847 88 click 1; sleep 1
seg_check "$M" sto-sort "$STORE_PID" 5 5 \
  "any(f[2] == 2 for f in frames) and all(f[2] <= 2 for f in frames)"
grep -q "STORE_SORT mode=1" "$TMPDIR/store.log" || fail "store sort did not cycle"
# Open first row detail (rel 300,84): sidebar + toolbar + content.
M=$(mark)
xdotool mousemove 410 144 click 1; sleep 1
seg_check "$M" sto-detail "$STORE_PID" 5 5 \
  "any(f[2] == 3 for f in frames) and all(f[2] <= 3 for f in frames)"
grep -q "STORE_DETAIL pkg=" "$TMPDIR/store.log" || fail "store detail did not open"
cap light-store-detail $STORE_GEO
# Preview changes (rel 591,135): status (+content unpress,
# +toolbar when the search caret blink phase flips).
# Simulation only; no install is attempted.
M=$(mark)
xdotool mousemove 701 195 click 1; sleep 2
seg_check "$M" sto-preview "$STORE_PID" 5 5 \
  "any(f[2] >= 1 for f in frames) and all(f[2] <= 3 for f in frames)"
# Back (rel 265,28): sidebar + toolbar + content.
M=$(mark)
xdotool mousemove 375 88 click 1; sleep 1
seg_check "$M" sto-detail-back "$STORE_PID" 5 5 \
  "any(f[2] == 3 for f in frames) and all(f[2] <= 3 for f in frames)"
grep -q "STORE_DETAIL_BACK" "$TMPDIR/store.log" || fail "store detail back failed"
# Installed tab (rel 100,56): sidebar + toolbar + content.
M=$(mark)
xdotool mousemove 210 116 click 1; sleep 1
seg_check "$M" sto-tab-installed "$STORE_PID" 5 5 \
  "any(f[2] == 3 for f in frames) and all(f[2] <= 3 for f in frames)"
cap light-store-installed $STORE_GEO
# Updates tab (rel 100,87): sidebar + toolbar + content +
# status, then the async list (apt fallback, no install).
M=$(mark)
xdotool mousemove 210 147 click 1; sleep 1
seg_check "$M" sto-tab-updates "$STORE_PID" 5 5 \
  "any(f[2] >= 3 for f in frames) and all(f[2] <= 4 for f in frames)"
_i=0
while ! grep -q "STORE_UPDATES_LISTED" "$TMPDIR/store.log" 2>/dev/null; do
    _i=$((_i + 1)); [ "$_i" -lt 60 ] || fail "store updates list did not arrive"
    sleep 1
done
cap light-store-updates $STORE_GEO
# Browse tab (rel 100,25): sidebar + toolbar + content.
M=$(mark)
xdotool mousemove 210 85 click 1; sleep 1
seg_check "$M" sto-tab-browse "$STORE_PID" 5 5 \
  "any(f[2] == 3 for f in frames) and all(f[2] <= 3 for f in frames)"
kill_pid "$STORE_PID"; sleep 0.5; STORE_PID=""

# --- Voice Notes (light): unchanged, rename, export,
# select, trim, search. Seeded WAVs; playback never started.
MARKHOR_VOICEMEMOS_GEOMETRY="170,110,760,540" markhor-voicememos >"$TMPDIR/vm.log" 2>&1 &
VM_PID=$!
sleep 3
grep -q "VOICEMEMOS_READY" "$TMPDIR/vm.log" || fail "voicememos did not start"
focus_win "Voice Notes"
cap light-voicememos $VM_GEO
# Empty-area click (rel 400,60): nothing changes, 0/0.
M=$(mark)
xdotool mousemove 570 170 click 1; sleep 1
seg_check "$M" vm-unchanged "$VM_PID" 4 4 \
  "any(f[2] == 0 and f[1] == 0 for f in frames) and all(f[2] == 0 for f in frames)"
# Rename typing (field rel 350,106): header only.
xdotool mousemove 520 216 click 1; sleep 0.5
M=$(mark)
xdotool type -- "-x"; sleep 1
seg_check "$M" vm-rename-typing "$VM_PID" 4 4 \
  "any(f[2] == 1 for f in frames) and all(f[2] <= 1 for f in frames)"
# Rename (rel 533,106): header + list + waveform, file renamed.
M=$(mark)
xdotool mousemove 703 216 click 1; sleep 1
seg_check "$M" vm-rename "$VM_PID" 4 4 \
  "any(f[2] == 3 for f in frames) and all(f[2] <= 3 for f in frames)"
[ -f "$HOME/.local/share/markhor/memos/beta-memo-x.wav" ] \
  || fail "memo rename not persisted to disk"
# Export (rel 641,106): waveform/status only, Downloads copy.
# Settle the hover on Export BEFORE the mark: moving from the
# Rename button changes header hover state, and if that frame
# coalesces with the click's status repaint the segment reads
# painted=2 (header+waveform) — a harness race, seen in the
# v0.0.55 sweep. Assertion unchanged.
xdotool mousemove 811 216; sleep 0.5
M=$(mark)
xdotool click 1; sleep 1
seg_check "$M" vm-export "$VM_PID" 4 4 \
  "any(f[2] == 1 for f in frames) and all(f[2] <= 1 for f in frames)"
[ -f "$HOME/Downloads/beta-memo-x.wav" ] || fail "memo export missing"
# Select the other memo (row rel 200,224):
# header + list + waveform.
M=$(mark)
xdotool mousemove 370 334 click 1; sleep 1
seg_check "$M" vm-select "$VM_PID" 4 4 \
  "any(f[2] == 3 for f in frames) and all(f[2] <= 3 for f in frames)"
# Trim toggle (rel 79,141): header + list + waveform.
M=$(mark)
xdotool mousemove 249 251 click 1; sleep 1
seg_check "$M" vm-trim "$VM_PID" 4 4 \
  "any(f[2] == 3 for f in frames) and all(f[2] <= 3 for f in frames)"
grep -q "VOICEMEMOS_TRIM_MODE on=true" "$TMPDIR/vm.log" || fail "trim mode did not engage"
cap light-voicememos-trim $VM_GEO
xdotool mousemove 249 251 click 1; sleep 0.5
# Search typing (field rel 625,26): header, plus list when
# the filter changes.
xdotool mousemove 795 136 click 1; sleep 0.5
M=$(mark)
xdotool type "alpha"; sleep 1
seg_check "$M" vm-search-typing "$VM_PID" 4 4 \
  "any(f[2] == 2 for f in frames) and all(f[2] <= 2 for f in frames)"
cap light-voicememos-search $VM_GEO
kill_pid "$VM_PID"; sleep 0.5; VM_PID=""

# --- Dark captures (restart each app under dark theme). ---
printf 'mode = "dark"\n' > "$HOME/.config/markhor/theme.toml"
markhor-screenshot >"$TMPDIR/shot.log" 2>&1 &
SHOT_PID=$!; sleep 2; cap dark-screenshot $SHOT_GEO
kill_pid "$SHOT_PID"; sleep 0.5; SHOT_PID=""
markhor-screenshot --annotate "$HOME/Pictures/annotate.png" >"$TMPDIR/shot.log" 2>&1 &
SHOT_PID=$!; sleep 2; cap dark-annotate "$ANN_GEO"
kill_pid "$SHOT_PID"; sleep 0.5; SHOT_PID=""
MARKHOR_STORE_GEOMETRY="110,60,980,620" markhor-store >"$TMPDIR/store.log" 2>&1 &
STORE_PID=$!
_i=0
while ! grep -q "STORE_READY" "$TMPDIR/store.log" 2>/dev/null; do
    _i=$((_i + 1)); [ "$_i" -lt 60 ] || fail "dark store did not become ready"
    sleep 1
done
cap dark-store $STORE_GEO
kill_pid "$STORE_PID"; sleep 0.5; STORE_PID=""
MARKHOR_VOICEMEMOS_GEOMETRY="170,110,760,540" markhor-voicememos >"$TMPDIR/vm.log" 2>&1 &
VM_PID=$!; sleep 3; cap dark-voicememos $VM_GEO
kill_pid "$VM_PID"; sleep 0.5; VM_PID=""
python3 - <<'PYEOF' || fail "screenshots missing/identical"
import glob, hashlib
files = sorted(glob.glob("docs/screenshots/v0.0.48/*.png"))
assert len(files) == 16, files
hashes = {hashlib.md5(open(f, "rb").read()).hexdigest() for f in files}
assert len(hashes) == 16, "duplicate screenshots"
print("V048_SHOTS_OK", len(files))
PYEOF
echo "V048_PROOF_OK"
