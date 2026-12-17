#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# v047-proof.sh — v0.0.47 proof: retained-scene migration,
# ecosystem tranche 5: markhor-player (backdrop/header/stage/
# lists/status), markhor-podcasts (backdrop/sidebar/content/
# player bar), markhor-preview (backdrop/toolbar/sidebar/
# canvas/status).
# MARKHOR_SCENE_STATS segment assertions:
#  - player empty-area click is 0/0; path typing repaints
#    the header only; Add to List and playlist-remove
#    repaint lists + status and persist to player.json;
#    with a source open (no autoplay) seek-bar click at
#    unknown duration is 0/0, Speed and Volume repaint
#    stage + status and persist (playback never started).
#  - podcasts re-clicking the selected feed is 0/0
#    (offline file:// feed); search typing repaints the
#    content only; feed-URL typing the sidebar only;
#    Speed repaints player bar + content status and
#    persists to podcasts.json (playback never started).
#  - preview canvas click-release is 0/0; search typing
#    repaints the toolbar only; Next repaints toolbar +
#    sidebar + canvas; zoom toolbar + canvas; toolbar
#    hover (rendered, so hashed) the toolbar only;
#    Sidebar toggle toolbar + sidebar + canvas; Annotate
#    tool the toolbar only, pen drag the canvas, Save
#    Annotated writes the annotated PNG (rotate/trash
#    never clicked).
# Captures docs/screenshots/v0.0.47/ (light + dark).
# Cleanup is PID-scoped only (no name-based pkill).
set -e
cd "$(dirname "$0")/.."
export PATH="$HOME/.cargo/bin:$PATH"
export CARGO_BUILD_JOBS=2 LIBRARY_PATH="$PWD/tools/lib"
export TMPDIR="$PWD/target/tmp-build"; mkdir -p "$TMPDIR"
cargo build 2>/dev/null
export PATH="$PWD/target/debug:$PATH"
OUT=docs/screenshots/v0.0.47
mkdir -p "$OUT"; rm -f "$OUT"/*.png
. "$(dirname "$0")/proof-common.sh"
fail() {
    echo "V047_FAIL: $1"
    tail -20 "$TMPDIR/pla.log" 2>/dev/null || true
    tail -20 "$TMPDIR/pod.log" 2>/dev/null || true
    tail -20 "$TMPDIR/pre.log" 2>/dev/null || true
    exit 1
}
W=1920; H=1080
export HOME="$PWD/target/v047-home-$RUN_ID"
export TMPDIR="$PWD/target/v047-tmp-$RUN_ID"
rm -rf "$HOME" "$TMPDIR"
mkdir -p "$HOME/.config/markhor" "$HOME/.local/share/markhor" "$HOME/.cache/markhor" "$TMPDIR"
printf 'mode = "light"\n' > "$HOME/.config/markhor/theme.toml"
python3 - "$HOME" <<'PYEOF'
import json, os, sys
from PIL import Image, ImageDraw
home = sys.argv[1]
data = os.path.join(home, ".local/share/markhor")
# Player: two dummy video files, seeded playlist + recents.
os.makedirs(os.path.join(home, "Videos"), exist_ok=True)
vids = []
for name in ("alpha.mp4", "beta.mp4"):
    p = os.path.join(home, "Videos", name)
    open(p, "wb").write(b"\0" * 4096)
    vids.append(p)
json.dump({"recents": [vids[0]], "playlist": vids, "speed": 1.0,
           "volume": 80, "fullscreen": False},
          open(os.path.join(data, "player.json"), "w"))
# Podcasts: offline file:// RSS feed with three episodes.
items = "".join(
    f"<item><title>{t} Episode</title>"
    f"<pubDate>Mon, 01 Dec 2026 08:00:00 GMT</pubDate>"
    f"<itunes:duration>30:00</itunes:duration>"
    f"<enclosure url=\"file://{home}/podcasts/{t.lower()}.mp3\" type=\"audio/mpeg\"/></item>"
    for t in ("Alpha", "Beta", "Gamma"))
feed = os.path.join(home, "feed.xml")
open(feed, "w").write(
    "<?xml version=\"1.0\"?><rss><channel><title>Proof Cast</title>"
    + items + "</channel></rss>")
json.dump({"feeds": [{"title": "Proof Cast", "url": "file://" + feed}],
           "progress": {}, "speed": 1.0, "downloads": {}, "played": []},
          open(os.path.join(data, "podcasts.json"), "w"))
# Preview: three sibling pictures.
os.makedirs(os.path.join(home, "Pictures"), exist_ok=True)
for name, top, bottom, sun in [("alpha.png", (90, 150, 220), (240, 200, 120), (250, 220, 90)),
                               ("beta.png", (60, 90, 160), (120, 190, 150), (255, 240, 200)),
                               ("gamma.png", (150, 90, 180), (250, 170, 140), (255, 200, 160))]:
    img = Image.new("RGB", (640, 480), top)
    d = ImageDraw.Draw(img)
    for y in range(480):
        c = tuple(int(top[i] + (bottom[i] - top[i]) * y / 480) for i in range(3))
        d.line([0, y, 640, y], fill=c)
    d.ellipse([440, 60, 560, 180], fill=sun)
    d.polygon([(0, 480), (220, 260), (430, 480)], fill=(70, 110, 80))
    d.polygon([(280, 480), (500, 300), (640, 480)], fill=(55, 95, 70))
    img.save(os.path.join(home, "Pictures", name))
print("V047_SEED_OK")
PYEOF
export MARKHOR_SCENE_STATS="$TMPDIR/scene.log"
: > "$MARKHOR_SCENE_STATS"
export XDG_RUNTIME_DIR="$TMPDIR/run"; mkdir -p "$XDG_RUNTIME_DIR"; chmod 700 "$XDG_RUNTIME_DIR"
kill_pid() { [ -n "${1:-}" ] && kill "$1" 2>/dev/null || true; }
cleanup() {
    kill_pid "${PLA_PID:-}"; kill_pid "${POD_PID:-}"; kill_pid "${PRE_PID:-}"
    kill_pid "${_XV:-}"
    if [ -z "${V047_KEEP:-}" ]; then
        rm -rf "$LOCKDIR" "$HOME" "$TMPDIR" 2>/dev/null || true
    else
        echo "V047_KEEP tmp=$TMPDIR home=$HOME"
        rm -rf "$LOCKDIR" 2>/dev/null || true
    fi
}
trap cleanup EXIT
cap() { scrot -a "$2" -o "$OUT/$1.png" || fail "capture $1"; echo "CAP_OK $1"; }
PLA_GEO=120,70,860,560
POD_GEO=110,60,920,600
PRE_GEO=120,60,860,600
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

# --- Player (light): unchanged, path typing, add, remove.
MARKHOR_PLAYER_GEOMETRY="120,70,860,560" markhor-player >"$TMPDIR/pla.log" 2>&1 &
PLA_PID=$!
sleep 2
grep -q "PLAYER_READY" "$TMPDIR/pla.log" || fail "player did not start"
focus_win "Player"
cap light-player $PLA_GEO
# Empty stage click (rel 430,160): nothing changes, 0/0.
M=$(mark)
xdotool mousemove 550 230 click 1; sleep 1
seg_check "$M" pla-unchanged "$PLA_PID" 5 5 \
  "any(f[2] == 0 and f[1] == 0 for f in frames) and all(f[2] == 0 for f in frames)"
# Path typing (field rel 200,72): header only.
xdotool mousemove 320 142 click 1; sleep 0.5
M=$(mark)
xdotool type "gamma.mp4"; sleep 1
seg_check "$M" pla-path-typing "$PLA_PID" 5 5 \
  "any(f[2] == 1 for f in frames) and all(f[2] <= 1 for f in frames)"
# Clear field focus, then Add to List (rel 781,72):
# lists + status, persists to player.json.
xdotool mousemove 550 230 click 1; sleep 0.5
M=$(mark)
xdotool mousemove 901 142 click 1; sleep 1
seg_check "$M" pla-playlist-add "$PLA_PID" 5 5 \
  "any(f[2] == 2 for f in frames) and all(f[2] <= 2 for f in frames)"
grep -q "gamma.mp4" "$HOME/.local/share/markhor/player.json" \
  || fail "playlist add not persisted to player.json"
cap light-player-playlist $PLA_GEO
# Remove first playlist row (x rel 263,320): lists + status.
M=$(mark)
xdotool mousemove 383 390 click 1; sleep 1
seg_check "$M" pla-playlist-remove "$PLA_PID" 5 5 \
  "any(f[2] == 2 for f in frames) and all(f[2] <= 2 for f in frames)"
python3 - "$HOME" <<'PYEOF' || fail "playlist remove not persisted to player.json"
import json, os, sys
state = json.load(open(os.path.join(sys.argv[1], ".local/share/markhor/player.json")))
assert len(state["playlist"]) == 2 and "alpha.mp4" not in " ".join(state["playlist"]), state
print("PLA_REMOVE_PERSIST_OK")
PYEOF
kill_pid "$PLA_PID"; sleep 0.5; PLA_PID=""
# Player with a source open, no autoplay: seek 0/0, speed, vol.
MARKHOR_PLAYER_NO_AUTOPLAY=1 MARKHOR_PLAYER_GEOMETRY="120,70,860,560" \
  markhor-player "$HOME/Videos/beta.mp4" >"$TMPDIR/pla.log" 2>&1 &
PLA_PID=$!
sleep 2
grep -q "PLAYER_OPEN" "$TMPDIR/pla.log" || fail "player source did not open"
focus_win "Player"
cap light-player-open $PLA_GEO
# Seek-bar click at unknown duration (rel 430,172): 0/0.
M=$(mark)
xdotool mousemove 550 242 click 1; sleep 1
seg_check "$M" pla-seek-unchanged "$PLA_PID" 5 5 \
  "any(f[2] == 0 and f[1] == 0 for f in frames) and all(f[2] == 0 for f in frames)"
# Speed (rel 553,216): stage + status, persists.
M=$(mark)
xdotool mousemove 673 286 click 1; sleep 1
seg_check "$M" pla-speed "$PLA_PID" 5 5 \
  "any(f[2] == 2 for f in frames) and all(f[2] <= 2 for f in frames)"
grep -q '"speed": 1.25' "$HOME/.local/share/markhor/player.json" \
  || fail "speed not persisted to player.json"
# Volume + (rel 198,252): stage + status, persists.
M=$(mark)
xdotool mousemove 318 322 click 1; sleep 1
seg_check "$M" pla-volume "$PLA_PID" 5 5 \
  "any(f[2] == 2 for f in frames) and all(f[2] <= 2 for f in frames)"
grep -q '"volume": 90' "$HOME/.local/share/markhor/player.json" \
  || fail "volume not persisted to player.json"
kill_pid "$PLA_PID"; sleep 0.5; PLA_PID=""

# --- Podcasts (light): unchanged, search, url typing, speed.
MARKHOR_PODCASTS_GEOMETRY="110,60,920,600" markhor-podcasts >"$TMPDIR/pod.log" 2>&1 &
POD_PID=$!
sleep 2
grep -q "PODCASTS_READY feeds=1" "$TMPDIR/pod.log" || fail "podcasts did not start"
focus_win "Podcasts"
cap light-podcasts $POD_GEO
# Re-click the selected feed (rel 100,64): 0/0.
M=$(mark)
xdotool mousemove 210 124 click 1; sleep 1
seg_check "$M" pod-unchanged "$POD_PID" 4 4 \
  "any(f[2] == 0 and f[1] == 0 for f in frames) and all(f[2] == 0 for f in frames)"
# Search typing (field rel 669,24): content only.
xdotool mousemove 779 84 click 1; sleep 0.5
M=$(mark)
xdotool type "Beta"; sleep 1
seg_check "$M" pod-search-typing "$POD_PID" 4 4 \
  "any(f[2] == 1 for f in frames) and all(f[2] <= 1 for f in frames)"
cap light-podcasts-search $POD_GEO
xdotool key BackSpace BackSpace BackSpace BackSpace; sleep 0.5
# Feed-URL typing (field rel 120,472): sidebar only.
xdotool mousemove 230 532 click 1; sleep 0.5
M=$(mark)
xdotool type "file:///x"; sleep 1
seg_check "$M" pod-url-typing "$POD_PID" 4 4 \
  "any(f[2] == 1 for f in frames) and all(f[2] <= 1 for f in frames)"
# Clear focus, then Speed (rel 652,558): bar + content.
xdotool mousemove 710 460 click 1; sleep 0.5
M=$(mark)
xdotool mousemove 762 618 click 1; sleep 1
seg_check "$M" pod-speed "$POD_PID" 4 4 \
  "any(f[2] == 2 for f in frames) and all(f[2] <= 2 for f in frames)"
grep -q '"speed": 1.25' "$HOME/.local/share/markhor/podcasts.json" \
  || fail "speed not persisted to podcasts.json"
cap light-podcasts-speed $POD_GEO
kill_pid "$POD_PID"; sleep 0.5; POD_PID=""

# --- Preview (light): unchanged, search, next, zoom, hover,
# sidebar toggle, annotate + save.
MARKHOR_PREVIEW_GEOMETRY="120,60,860,600" markhor-preview "$HOME/Pictures/alpha.png" \
  >"$TMPDIR/pre.log" 2>&1 &
PRE_PID=$!
sleep 2
grep -q "PREVIEW_READY" "$TMPDIR/pre.log" || fail "preview did not start"
focus_win "alpha"
cap light-preview $PRE_GEO
# Canvas click-release (rel 500,350): pan unchanged, 0/0.
xdotool mousemove 620 410; sleep 0.5
M=$(mark)
xdotool click 1; sleep 1
seg_check "$M" pre-unchanged "$PRE_PID" 5 5 \
  "any(f[2] == 0 and f[1] == 0 for f in frames) and all(f[2] == 0 for f in frames)"
# Search typing (field rel 120,58): toolbar only.
xdotool mousemove 240 118 click 1; sleep 0.5
M=$(mark)
xdotool type "alpha"; sleep 1
seg_check "$M" pre-search-typing "$PRE_PID" 5 5 \
  "any(f[2] == 1 for f in frames) and all(f[2] <= 1 for f in frames)"
# Next (rel 828,22): toolbar + sidebar + canvas.
M=$(mark)
xdotool mousemove 948 82 click 1; sleep 1
seg_check "$M" pre-next "$PRE_PID" 5 5 \
  "any(f[2] == 3 for f in frames) and all(f[2] <= 3 for f in frames)"
grep -q "PREVIEW_PAGE page=2" "$TMPDIR/pre.log" || fail "preview next did not page"
cap light-preview-next $PRE_GEO
# Zoom in (rel 632,22): toolbar + canvas.
M=$(mark)
xdotool mousemove 752 82 click 1; sleep 1
seg_check "$M" pre-zoom "$PRE_PID" 5 5 \
  "any(f[2] == 2 for f in frames) and all(f[2] <= 2 for f in frames)"
# Hover Fit (rel 466,22): rendered hover, toolbar only.
M=$(mark)
xdotool mousemove 586 82; sleep 1
seg_check "$M" pre-hover "$PRE_PID" 5 5 \
  "any(f[2] == 1 for f in frames) and all(f[2] <= 1 for f in frames)"
# Sidebar toggle (rel 706,22): toolbar + sidebar + canvas.
M=$(mark)
xdotool mousemove 826 82 click 1; sleep 1
seg_check "$M" pre-sidebar "$PRE_PID" 5 5 \
  "any(f[2] >= 2 for f in frames) and all(f[2] <= 3 for f in frames)"
cap light-preview-nosidebar $PRE_GEO
xdotool mousemove 826 82 click 1; sleep 0.5
# Annotate tool (rel 428,59): toolbar only.
M=$(mark)
xdotool mousemove 548 119 click 1; sleep 1
seg_check "$M" pre-annotate-tool "$PRE_PID" 5 5 \
  "any(f[2] == 1 for f in frames) and all(f[2] <= 2 for f in frames)"
# Pen drag on the canvas: canvas repaints, op recorded.
M=$(mark)
xdotool mousemove 520 360 mousedown 1
xdotool mousemove 600 420; sleep 0.3
xdotool mousemove 680 380; sleep 0.3
xdotool mouseup 1; sleep 1
seg_check "$M" pre-annotate-draw "$PRE_PID" 5 5 \
  "any(f[2] >= 1 for f in frames) and all(f[2] <= 2 for f in frames)"
grep -q "PREVIEW_ANNOTATE_OP" "$TMPDIR/pre.log" || fail "annotate op not recorded"
cap light-preview-annotated $PRE_GEO
# Save Annotated (rel 790,59): status (+toolbar caret),
# writes beta-annotated.png beside the source.
M=$(mark)
xdotool mousemove 910 119 click 1; sleep 1
seg_check "$M" pre-save-annotated "$PRE_PID" 5 5 \
  "any(f[2] >= 1 for f in frames) and all(f[2] <= 2 for f in frames)"
[ -f "$HOME/Pictures/beta-annotated.png" ] \
  || fail "annotated PNG not written"
kill_pid "$PRE_PID"; sleep 0.5; PRE_PID=""

# --- Dark captures (restart each app under dark theme). ---
printf 'mode = "dark"\n' > "$HOME/.config/markhor/theme.toml"
MARKHOR_PLAYER_GEOMETRY="120,70,860,560" markhor-player >"$TMPDIR/pla.log" 2>&1 &
PLA_PID=$!; sleep 2; cap dark-player $PLA_GEO
kill_pid "$PLA_PID"; sleep 0.5; PLA_PID=""
MARKHOR_PODCASTS_GEOMETRY="110,60,920,600" markhor-podcasts >"$TMPDIR/pod.log" 2>&1 &
POD_PID=$!; sleep 2; cap dark-podcasts $POD_GEO
kill_pid "$POD_PID"; sleep 0.5; POD_PID=""
MARKHOR_PREVIEW_GEOMETRY="120,60,860,600" markhor-preview "$HOME/Pictures/alpha.png" \
  >"$TMPDIR/pre.log" 2>&1 &
PRE_PID=$!; sleep 2; cap dark-preview $PRE_GEO
kill_pid "$PRE_PID"; sleep 0.5; PRE_PID=""
python3 - <<'PYEOF' || fail "screenshots missing/identical"
import glob, hashlib
files = sorted(glob.glob("docs/screenshots/v0.0.47/*.png"))
assert len(files) == 13, files
hashes = {hashlib.md5(open(f, "rb").read()).hexdigest() for f in files}
assert len(hashes) == 13, "duplicate screenshots"
print("V047_SHOTS_OK", len(files))
PYEOF
echo "V047_PROOF_OK"
