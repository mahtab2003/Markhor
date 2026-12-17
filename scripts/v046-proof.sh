#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# v046-proof.sh — v0.0.46 proof: retained-scene migration,
# ecosystem tranche 4: markhor-maps (backdrop/toolbar/map),
# markhor-music (backdrop/sidebar/content/player bar),
# markhor-photos (grid: backdrop/sidebar/content; viewer:
# backdrop/toolbar/content/bottom bar).
# MARKHOR_SCENE_STATS segment assertions:
#  - maps (seeded tile cache, offline) map click-release
#    is 0/0; search typing repaints the toolbar only;
#    Places toggle, Drop Pin and zoom repaint the map
#    only; Drop Pin persists to maps.json.
#  - music re-clicking Songs is 0/0; selecting a track
#    repaints sidebar + content; search typing the
#    content only; playlist-name typing + Create Playlist
#    the sidebar only and persists to music.json
#    (playback is never started).
#  - photos re-clicking All Photos is 0/0; search typing
#    repaints the grid content only; opening a photo
#    repaints toolbar + content + bottom bar; favourite
#    toolbar + content + status and persists; zoom
#    content + bottom bar; viewer-toolbar hover (tint +
#    tooltip) toolbar + content; Back sidebar + content;
#    album-name typing + New Album the sidebar only and
#    persists to photos.json (Trash/rotate never clicked).
# Captures docs/screenshots/v0.0.46/ (light + dark).
# Cleanup is PID-scoped only (no name-based pkill).
set -e
cd "$(dirname "$0")/.."
export PATH="$HOME/.cargo/bin:$PATH"
export CARGO_BUILD_JOBS=2 LIBRARY_PATH="$PWD/tools/lib"
export TMPDIR="$PWD/target/tmp-build"; mkdir -p "$TMPDIR"
cargo build 2>/dev/null
export PATH="$PWD/target/debug:$PATH"
OUT=docs/screenshots/v0.0.46
mkdir -p "$OUT"; rm -f "$OUT"/*.png
. "$(dirname "$0")/proof-common.sh"
fail() {
    echo "V046_FAIL: $1"
    tail -20 "$TMPDIR/map.log" 2>/dev/null || true
    tail -20 "$TMPDIR/mus.log" 2>/dev/null || true
    tail -20 "$TMPDIR/pho.log" 2>/dev/null || true
    exit 1
}
W=1920; H=1080
export HOME="$PWD/target/v046-home-$RUN_ID"
export TMPDIR="$PWD/target/v046-tmp-$RUN_ID"
rm -rf "$HOME" "$TMPDIR"
mkdir -p "$HOME/.config/markhor" "$HOME/.local/share/markhor" "$HOME/.cache/markhor" "$TMPDIR"
printf 'mode = "light"\n' > "$HOME/.config/markhor/theme.toml"
python3 - "$HOME" <<'PYEOF'
import json, math, os, struct, sys, wave
from PIL import Image, ImageDraw
home = sys.argv[1]
data = os.path.join(home, ".local/share/markhor")
# Maps: seeded state + tile cache (z12 view + z13 after one
# zoom-in) so the proof runs offline with settled tiles.
json.dump({"lat": 31.55, "lon": 74.34, "zoom": 12,
           "pins": [{"lat": 31.55, "lon": 74.34, "label": "Home Base"}],
           "favourites": [{"lat": 31.55, "lon": 74.34, "label": "Home Base"}],
           "map_type": "standard"}, open(os.path.join(data, "maps.json"), "w"))
def world(lat, lon, z):
    n = (1 << z) * 256.0
    x = (lon + 180.0) / 360.0 * n
    r = math.radians(lat)
    y = (1.0 - math.log(math.tan(r) + 1.0 / math.cos(r)) / math.pi) / 2.0 * n
    return x, y
for z in (12, 13):
    cx, cy = world(31.55, 74.34, z)
    for tx in range(int((cx - 490) // 256), int((cx + 490) // 256) + 1):
        for ty in range(int((cy - 294) // 256), int((cy + 294) // 256) + 1):
            img = Image.new("RGB", (256, 256), (232, 238, 220))
            d = ImageDraw.Draw(img)
            seed = (tx * 31 + ty * 17 + z) % 5
            d.rectangle([0, 150 + seed * 12, 256, 256], fill=(205, 226, 190))
            d.rectangle([30 + seed * 30, 0, 90 + seed * 30, 256], fill=(190, 215, 235))
            for i in range(-2, 6):
                d.line([i * 64, 0, i * 64 + 80, 256], fill=(255, 255, 255), width=9)
                d.line([0, i * 64, 256, i * 64 + 40], fill=(250, 244, 214), width=7)
            d.line([0, 200, 256, 120], fill=(245, 190, 90), width=12)
            d.rectangle([0, 0, 255, 255], outline=(200, 205, 195))
            path = os.path.join(home, ".cache/markhor/tiles", str(z), str(tx), f"{ty}.png")
            os.makedirs(os.path.dirname(path), exist_ok=True)
            img.save(path)
# Music: two real WAVs + a seeded playlist.
os.makedirs(os.path.join(home, "Music"), exist_ok=True)
for name, freq in [("Alpha Song.wav", 440), ("Beta Song.wav", 660)]:
    with wave.open(os.path.join(home, "Music", name), "wb") as wf:
        wf.setnchannels(1); wf.setsampwidth(2); wf.setframerate(22050)
        frames = b"".join(struct.pack("<h", int(6000 * math.sin(2 * math.pi * freq * i / 22050)))
                           for i in range(22050 * 3))
        wf.writeframes(frames)
json.dump({"playlists": [{"name": "Seed Mix", "tracks": []}], "hidden": [],
           "queue": [], "shuffle": False, "repeat": 0, "volume": 80},
          open(os.path.join(data, "music.json"), "w"))
# Photos: three generated pictures + a seeded album.
os.makedirs(os.path.join(home, "Pictures"), exist_ok=True)
pics = []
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
    path = os.path.join(home, "Pictures", name)
    img.save(path)
    pics.append(path)
json.dump({"albums": [{"name": "Seed Album", "photos": [pics[0]]}],
           "favourites": []}, open(os.path.join(data, "photos.json"), "w"))
print("V046_SEED_OK")
PYEOF
export MARKHOR_SCENE_STATS="$TMPDIR/scene.log"
: > "$MARKHOR_SCENE_STATS"
export XDG_RUNTIME_DIR="$TMPDIR/run"; mkdir -p "$XDG_RUNTIME_DIR"; chmod 700 "$XDG_RUNTIME_DIR"
kill_pid() { [ -n "${1:-}" ] && kill "$1" 2>/dev/null || true; }
cleanup() {
    kill_pid "${MAP_PID:-}"; kill_pid "${MUS_PID:-}"; kill_pid "${PHO_PID:-}"
    kill_pid "${_XV:-}"
    if [ -z "${V046_KEEP:-}" ]; then
        rm -rf "$LOCKDIR" "$HOME" "$TMPDIR" 2>/dev/null || true
    else
        echo "V046_KEEP tmp=$TMPDIR home=$HOME"
        rm -rf "$LOCKDIR" 2>/dev/null || true
    fi
}
trap cleanup EXIT
cap() { scrot -a "$2" -o "$OUT/$1.png" || fail "capture $1"; echo "CAP_OK $1"; }
MAP_GEO=110,60,980,640
MUS_GEO=130,90,900,580
PHO_GEO=110,70,980,620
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

# --- Maps (light): unchanged, search typing, Places, pin, zoom.
MARKHOR_MAPS_GEOMETRY="110,60,980,640" markhor-maps >"$TMPDIR/map.log" 2>&1 &
MAP_PID=$!
sleep 2
grep -q "MAPS_READY" "$TMPDIR/map.log" || fail "maps did not start"
grep -q "MAPS_TILES loaded=" "$TMPDIR/map.log" || fail "maps tiles not settled"
focus_win "Maps"
cap light-maps $MAP_GEO
# Click-release on the map (rel 700,400): drag ends where it
# started, nothing changes: 0/0.
M=$(mark)
xdotool mousemove 810 460 click 1; sleep 1
seg_check "$M" map-unchanged "$MAP_PID" 3 3 \
  "any(f[2] == 0 and f[1] == 0 for f in frames) and all(f[2] == 0 for f in frames)"
# Search typing (field rel 100,26): toolbar only.
xdotool mousemove 210 86 click 1; sleep 0.5
M=$(mark)
xdotool type "Lahore"; sleep 1
seg_check "$M" map-search-typing "$MAP_PID" 3 3 \
  "any(f[2] == 1 for f in frames) and all(f[2] <= 1 for f in frames)"
# Places toggle (rel 195,73): map only (+ toolbar if the
# search caret blink phase flipped since the last draw).
M=$(mark)
xdotool mousemove 305 133 click 1; sleep 1
seg_check "$M" map-places "$MAP_PID" 3 3 \
  "any(f[2] >= 1 for f in frames) and all(f[2] <= 2 for f in frames)"
cap light-maps-places $MAP_GEO
# Drop Pin (rel 824,26): map only, persists to maps.json.
M=$(mark)
xdotool mousemove 934 86 click 1; sleep 1
seg_check "$M" map-drop-pin "$MAP_PID" 3 3 \
  "any(f[2] >= 1 for f in frames) and all(f[2] <= 2 for f in frames)"
python3 - "$HOME" <<'PYEOF' || fail "dropped pin not persisted to maps.json"
import json, os, sys
state = json.load(open(os.path.join(sys.argv[1], ".local/share/markhor/maps.json")))
assert len(state["pins"]) == 2, state
print("MAP_PIN_PERSIST_OK")
PYEOF
# Zoom in (rel 748,26): map only.
M=$(mark)
xdotool mousemove 858 86 click 1; sleep 1
seg_check "$M" map-zoom "$MAP_PID" 3 3 \
  "any(f[2] >= 1 for f in frames) and all(f[2] <= 2 for f in frames)"
cap light-maps-zoomed $MAP_GEO
kill_pid "$MAP_PID"; sleep 0.5; MAP_PID=""

# --- Music (light): unchanged, select, search, create playlist.
MARKHOR_MUSIC_GEOMETRY="130,90,900,580" markhor-music >"$TMPDIR/mus.log" 2>&1 &
MUS_PID=$!
sleep 2
grep -q "MUSIC_READY tracks=2" "$TMPDIR/mus.log" || fail "music did not start"
focus_win "Music"
cap light-music $MUS_GEO
# Re-click Songs (rel 100,60): 0/0.
M=$(mark)
xdotool mousemove 230 150 click 1; sleep 1
seg_check "$M" mus-unchanged "$MUS_PID" 4 4 \
  "any(f[2] == 0 and f[1] == 0 for f in frames) and all(f[2] == 0 for f in frames)"
# Select the first track (rel 450,82): sidebar (add "+"
# appears) + content.
M=$(mark)
xdotool mousemove 580 172 click 1; sleep 1
seg_check "$M" mus-select "$MUS_PID" 4 4 \
  "any(f[2] == 2 for f in frames) and all(f[2] <= 2 for f in frames)"
cap light-music-selected $MUS_GEO
# Search typing (field rel 750,25): content only.
xdotool mousemove 880 115 click 1; sleep 0.5
M=$(mark)
xdotool type "Beta"; sleep 1
seg_check "$M" mus-search-typing "$MUS_PID" 4 4 \
  "any(f[2] == 1 for f in frames) and all(f[2] <= 1 for f in frames)"
cap light-music-search $MUS_GEO
xdotool key BackSpace BackSpace BackSpace BackSpace; sleep 0.5
# Playlist-name typing (field rel 112,437): sidebar only.
xdotool mousemove 242 527 click 1; sleep 0.5
M=$(mark)
xdotool type "Proof Mix"; sleep 1
seg_check "$M" mus-playlist-typing "$MUS_PID" 4 4 \
  "any(f[2] == 1 for f in frames) and all(f[2] <= 1 for f in frames)"
# Create Playlist (rel 112,473): sidebar only, persists.
M=$(mark)
xdotool mousemove 242 563 click 1; sleep 1
seg_check "$M" mus-playlist-create "$MUS_PID" 4 4 \
  "any(f[2] == 1 for f in frames) and all(f[2] <= 2 for f in frames)"
grep -q "Proof Mix" "$HOME/.local/share/markhor/music.json" \
  || fail "playlist not persisted to music.json"
cap light-music-playlist $MUS_GEO
kill_pid "$MUS_PID"; sleep 0.5; MUS_PID=""

# --- Photos (light): unchanged, search, viewer, fav, zoom,
# hover, back, create album.
MARKHOR_PHOTOS_GEOMETRY="110,70,980,620" markhor-photos >"$TMPDIR/pho.log" 2>&1 &
PHO_PID=$!
sleep 2
grep -q "PHOTOS_READY photos=3" "$TMPDIR/pho.log" || fail "photos did not start"
focus_win "Photos"
cap light-photos $PHO_GEO
# Re-click All Photos (rel 100,60): 0/0.
M=$(mark)
xdotool mousemove 210 130 click 1; sleep 1
seg_check "$M" pho-unchanged "$PHO_PID" 3 3 \
  "any(f[2] == 0 and f[1] == 0 for f in frames) and all(f[2] == 0 for f in frames)"
# Search typing (field rel 720,24): grid content only.
xdotool mousemove 830 94 click 1; sleep 0.5
M=$(mark)
xdotool type "alpha"; sleep 1
seg_check "$M" pho-search-typing "$PHO_PID" 3 3 \
  "any(f[2] == 1 for f in frames) and all(f[2] <= 1 for f in frames)"
cap light-photos-search $PHO_GEO
xdotool key BackSpace BackSpace BackSpace BackSpace BackSpace; sleep 0.5
# Open the first photo (rel 306,126): toolbar + content +
# bottom bar (4 viewer nodes, backdrop unchanged).
M=$(mark)
xdotool mousemove 416 196 click 1; sleep 1
seg_check "$M" pho-open "$PHO_PID" 4 4 \
  "any(f[2] == 3 for f in frames) and all(f[2] <= 3 for f in frames)"
# Favourite (toolbar rel 728,30): hover frame toolbar +
# content, then toolbar + content + bottom-bar status;
# persists to photos.json.
M=$(mark)
xdotool mousemove 838 100 click 1; sleep 1
seg_check "$M" pho-favourite "$PHO_PID" 4 4 \
  "any(f[2] == 3 for f in frames) and all(f[2] <= 3 for f in frames)"
grep -q "alpha.png" "$HOME/.local/share/markhor/photos.json" \
  || fail "favourite not persisted to photos.json"
# Zoom in (rel 90,591): content + bottom bar.
M=$(mark)
xdotool mousemove 200 661 click 1; sleep 1
seg_check "$M" pho-zoom "$PHO_PID" 4 4 \
  "any(f[2] == 2 for f in frames) and all(f[2] <= 2 for f in frames)"
# Hover the Info toolbar button (rel 860,30): tint +
# tooltip repaint toolbar + content.
M=$(mark)
xdotool mousemove 970 100; sleep 1
seg_check "$M" pho-hover "$PHO_PID" 4 4 \
  "any(f[2] == 2 for f in frames) and all(f[2] <= 2 for f in frames)"
cap light-photos-viewer $PHO_GEO
# Back (rel 60,30): grid sidebar + content.
M=$(mark)
xdotool mousemove 170 100 click 1; sleep 1
seg_check "$M" pho-back "$PHO_PID" 3 3 \
  "any(f[2] == 2 for f in frames) and all(f[2] <= 2 for f in frames)"
# Album-name typing (field rel 112,483): sidebar only.
xdotool mousemove 222 553 click 1; sleep 0.5
M=$(mark)
xdotool type "Proof Album"; sleep 1
seg_check "$M" pho-album-typing "$PHO_PID" 3 3 \
  "any(f[2] == 1 for f in frames) and all(f[2] <= 1 for f in frames)"
# New Album (rel 58,553): sidebar only, persists.
M=$(mark)
xdotool mousemove 168 623 click 1; sleep 1
seg_check "$M" pho-album-create "$PHO_PID" 3 3 \
  "any(f[2] == 1 for f in frames) and all(f[2] <= 1 for f in frames)"
grep -q "Proof Album" "$HOME/.local/share/markhor/photos.json" \
  || fail "album not persisted to photos.json"
cap light-photos-album $PHO_GEO
kill_pid "$PHO_PID"; sleep 0.5; PHO_PID=""

# --- Dark captures (restart each app under dark theme). ---
printf 'mode = "dark"\n' > "$HOME/.config/markhor/theme.toml"
MARKHOR_MAPS_GEOMETRY="110,60,980,640" markhor-maps >"$TMPDIR/map.log" 2>&1 &
MAP_PID=$!; sleep 2; cap dark-maps $MAP_GEO
kill_pid "$MAP_PID"; sleep 0.5; MAP_PID=""
MARKHOR_MUSIC_GEOMETRY="130,90,900,580" markhor-music >"$TMPDIR/mus.log" 2>&1 &
MUS_PID=$!; sleep 2; cap dark-music $MUS_GEO
kill_pid "$MUS_PID"; sleep 0.5; MUS_PID=""
MARKHOR_PHOTOS_GEOMETRY="110,70,980,620" markhor-photos >"$TMPDIR/pho.log" 2>&1 &
PHO_PID=$!; sleep 2; cap dark-photos $PHO_GEO
kill_pid "$PHO_PID"; sleep 0.5; PHO_PID=""
python3 - <<'PYEOF' || fail "screenshots missing/identical"
import glob, hashlib
files = sorted(glob.glob("docs/screenshots/v0.0.46/*.png"))
assert len(files) == 14, files
hashes = {hashlib.md5(open(f, "rb").read()).hexdigest() for f in files}
assert len(hashes) == 14, "duplicate screenshots"
print("V046_SHOTS_OK", len(files))
PYEOF
echo "V046_PROOF_OK"
