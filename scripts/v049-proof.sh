#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# v049-proof.sh — v0.0.49 proof: deferred visual-defect
# tranche. Button/control labels sized from measured text
# (markhor_appkit::button_width) so none ellipsise: Calendar
# Month, Contacts New Group/Export All, Maps Clear Pins,
# Photos Add Folder/New Album, Podcasts Unsubscribe/Speed,
# Preview Annotate/Save Annotated, Screenshot Thumbnail.
# Preview toolbar title follows the current file; Player
# empty-state hint clears the list headings; Sticky Notes
# repainting the previously focused note (stale caret);
# Store result count fully visible + detail subtitle boxed;
# Voice Notes Trim button clear of the first memo row
# (its "Trim…" label was already fully visible — the
# literal ellipsis, not truncation).
# Real interactions under Xvfb with MARKHOR_SCENE_STATS segment
# assertions where the app is scene-migrated, plus log /
# persisted-state assertions. Captures
# docs/screenshots/v0.0.49/ (light + dark, every touched
# app). Cleanup is PID-scoped only (no name-based pkill).
set -e
cd "$(dirname "$0")/.."
export PATH="$HOME/.cargo/bin:$PATH"
export CARGO_BUILD_JOBS=2 LIBRARY_PATH="$PWD/tools/lib"
export TMPDIR="$PWD/target/tmp-build"; mkdir -p "$TMPDIR"
cargo build 2>/dev/null
export PATH="$PWD/target/debug:$PATH"
OUT=docs/screenshots/v0.0.49
mkdir -p "$OUT"; rm -f "$OUT"/*.png
. "$(dirname "$0")/proof-common.sh"
fail() {
    echo "V049_FAIL: $1"
    for f in cal con map pho pod pre pla sti shot sto vm; do
        tail -5 "$TMPDIR/$f.log" 2>/dev/null || true
    done
    exit 1
}
W=1920; H=1080
export HOME="$PWD/target/v049-home-$RUN_ID"
export TMPDIR="$PWD/target/v049-tmp-$RUN_ID"
rm -rf "$HOME" "$TMPDIR"
mkdir -p "$HOME/.config/markhor" "$HOME/.local/share/markhor/memos" \
  "$HOME/.cache/markhor" "$HOME/Pictures/Screenshots" "$HOME/Downloads" "$TMPDIR"
printf 'mode = "light"\n' > "$HOME/.config/markhor/theme.toml"
python3 - "$HOME" <<'PYEOF'
import datetime, json, math, os, struct, sys, wave
from PIL import Image, ImageDraw
home = sys.argv[1]
data = os.path.join(home, ".local/share/markhor")
today = datetime.date.today()
# Calendar (v044 seed shape).
cal = {"calendars": [
        {"id": "home", "name": "Home", "colour": "blue", "visible": True},
        {"id": "work", "name": "Work", "colour": "orange", "visible": True}],
       "events": [
        {"id": "ev-alpha", "title": "Alpha Planning", "date": str(today),
         "start": "09:00", "end": "10:00", "notes": "", "location": "Office",
         "calendar": "work", "recur": "none", "recur_until": None,
         "reminder_min": -1, "notified_for": "", "all_day": False, "end_date": None}]}
json.dump(cal, open(os.path.join(data, "calendar.json"), "w"))
# Contacts (v045 seed shape).
con = {"sort": "first", "groups": [], "contacts": [
    {"id": "c1", "first": "Ada", "last": "Lovelace", "phones": ["111"],
     "emails": ["ada@example.com"], "address": "", "birthday": "",
     "org": "Engines Ltd", "notes": "First programmer"},
    {"id": "c2", "first": "Grace", "last": "Hopper", "phones": ["222"],
     "emails": ["grace@example.com"], "address": "", "birthday": "",
     "org": "Navy", "notes": ""}]}
json.dump(con, open(os.path.join(data, "contacts.json"), "w"))
# Sticky Notes (v045 seed shape).
def note(i, text, colour, x, y):
    return {"id": i, "text": text, "colour": colour, "x": x, "y": y,
            "w": 260, "h": 190, "font_size": 0.0, "font_family": "",
            "bold": False, "italic": False, "underline": False,
            "opacity": 0.0, "float": False, "translucent": False,
            "collapsed": False, "saved_h": 190}
sti = {"notes": [note("s1", "Alpha sticky\nProof note", "yellow", 120, 120),
                 note("s2", "Beta sticky\nSecond note", "pink", 430, 140)]}
json.dump(sti, open(os.path.join(data, "stickies.json"), "w"))
# Maps (v046 seed shape: state + offline tile cache).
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
cx, cy = world(31.55, 74.34, 12)
for tx in range(int((cx - 490) // 256), int((cx + 490) // 256) + 1):
    for ty in range(int((cy - 294) // 256), int((cy + 294) // 256) + 1):
        img = Image.new("RGB", (256, 256), (232, 238, 220))
        d = ImageDraw.Draw(img)
        seed = (tx * 31 + ty * 17) % 5
        d.rectangle([0, 150 + seed * 12, 256, 256], fill=(205, 226, 190))
        d.rectangle([30 + seed * 30, 0, 90 + seed * 30, 256], fill=(190, 215, 235))
        for i in range(-2, 6):
            d.line([i * 64, 0, i * 64 + 80, 256], fill=(255, 255, 255), width=9)
            d.line([0, i * 64, 256, i * 64 + 40], fill=(250, 244, 214), width=7)
        d.line([0, 200, 256, 120], fill=(245, 190, 90), width=12)
        d.rectangle([0, 0, 255, 255], outline=(200, 205, 195))
        path = os.path.join(home, ".cache/markhor/tiles", "12", str(tx), f"{ty}.png")
        os.makedirs(os.path.dirname(path), exist_ok=True)
        img.save(path)
# Photos + Preview: three sibling pictures (v046/v047 shape).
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
# Player (v047 seed shape).
os.makedirs(os.path.join(home, "Videos"), exist_ok=True)
vids = []
for name in ("alpha.mp4", "beta.mp4"):
    p = os.path.join(home, "Videos", name)
    open(p, "wb").write(b"\0" * 4096)
    vids.append(p)
json.dump({"recents": [vids[0]], "playlist": vids, "speed": 1.0,
           "volume": 80, "fullscreen": False},
          open(os.path.join(data, "player.json"), "w"))
# Podcasts (v047 offline feed shape).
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
# Voice Notes: two seeded PCM WAVs (v048 shape).
for name, freq in (("alpha-memo", 440), ("beta-memo", 660)):
    path = os.path.join(home, ".local/share/markhor/memos", name + ".wav")
    with wave.open(path, "wb") as wf:
        wf.setnchannels(1); wf.setsampwidth(2); wf.setframerate(44100)
        frames = b"".join(
            struct.pack("<h", int(12000 * math.sin(2 * math.pi * freq * i / 44100)
                                  * (0.4 + 0.6 * abs(math.sin(i / 9000)))))
            for i in range(44100 * 2))
        wf.writeframes(frames)
print("V049_SEED_OK")
PYEOF
export MARKHOR_SCENE_STATS="$TMPDIR/scene.log"
: > "$MARKHOR_SCENE_STATS"
export XDG_RUNTIME_DIR="$TMPDIR/run"; mkdir -p "$XDG_RUNTIME_DIR"; chmod 700 "$XDG_RUNTIME_DIR"
kill_pid() { [ -n "${1:-}" ] && kill "$1" 2>/dev/null || true; }
APP_PID=""
cleanup() {
    kill_pid "${APP_PID:-}"
    kill_pid "${_XV:-}"
    if [ -z "${V049_KEEP:-}" ]; then
        rm -rf "$LOCKDIR" "$HOME" "$TMPDIR" 2>/dev/null || true
    else
        echo "V049_KEEP tmp=$TMPDIR home=$HOME"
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
focus_win() {
    _wid=$(xdotool search --onlyvisible --name "$1" | head -1)
    [ -n "$_wid" ] || fail "window $1 not found"
    xdotool windowfocus --sync "$_wid" 2>/dev/null || true
    sleep 0.3
}
stop_app() { kill_pid "$APP_PID"; sleep 0.5; APP_PID=""; }
Xvfb $DISP -screen 0 ${W}x${H}x24 >/dev/null 2>&1 &
_XV=$!; sleep 1; export DISPLAY=$DISP
xdotool mousemove 10 10

# --- Calendar: Month segment fully labelled; Week->Month.
MARKHOR_CALENDAR_GEOMETRY="120,70,980,600" markhor-calendar >"$TMPDIR/cal.log" 2>&1 &
APP_PID=$!; sleep 2
grep -q CALENDAR_READY "$TMPDIR/cal.log" || fail "calendar did not start"
focus_win "Calendar"
cap light-calendar 120,70,980,600
xdotool mousemove 891 97 click 1; sleep 1
M=$(mark)
xdotool mousemove 964 97 click 1; sleep 1
seg_check "$M" cal-month "$APP_PID" 1 12 "any(f[2] >= 1 for f in frames)"
stop_app

# --- Contacts: New Group / Export All fully labelled.
MARKHOR_CONTACTS_GEOMETRY="110,60,980,620" markhor-contacts >"$TMPDIR/con.log" 2>&1 &
APP_PID=$!; sleep 2
grep -q "CONTACTS_READY count=2" "$TMPDIR/con.log" || fail "contacts did not start"
focus_win "Contacts"
cap light-contacts 110,60,980,620
M=$(mark)
xdotool mousemove 256 245 click 1; sleep 1
seg_check "$M" con-select "$APP_PID" 4 4 \
  "any(f[2] == 2 for f in frames) and all(f[2] <= 2 for f in frames)"
stop_app

# --- Maps: Clear Pins fully labelled and clears the pin.
MARKHOR_MAPS_GEOMETRY="110,60,980,640" markhor-maps >"$TMPDIR/map.log" 2>&1 &
APP_PID=$!; sleep 3
grep -q MAPS_READY "$TMPDIR/map.log" || fail "maps did not start"
focus_win "Maps"
cap light-maps 110,60,980,640
M=$(mark)
xdotool mousemove 1030 85 click 1; sleep 1
seg_check "$M" map-clearpins "$APP_PID" 1 12 "any(f[2] >= 1 for f in frames)"
grep -q '"pins": \[\]' "$HOME/.local/share/markhor/maps.json" \
  || grep -q '"pins":\[\]' "$HOME/.local/share/markhor/maps.json" \
  || fail "clear pins not persisted"
stop_app

# --- Photos: Add Folder / New Album fully labelled.
MARKHOR_PHOTOS_GEOMETRY="110,70,980,620" markhor-photos >"$TMPDIR/pho.log" 2>&1 &
APP_PID=$!; sleep 2
grep -q PHOTOS_READY "$TMPDIR/pho.log" || fail "photos did not start"
focus_win "Photos"
cap light-photos 110,70,980,620
stop_app

# --- Podcasts: Unsubscribe + Speed (cycled to 1.5x).
MARKHOR_PODCASTS_GEOMETRY="110,60,920,600" markhor-podcasts >"$TMPDIR/pod.log" 2>&1 &
APP_PID=$!; sleep 2
grep -q PODCASTS_READY "$TMPDIR/pod.log" || fail "podcasts did not start"
focus_win "Podcasts"
cap light-podcasts 110,60,920,600
M=$(mark)
xdotool mousemove 763 619 click 1; sleep 0.7
xdotool mousemove 763 619 click 1; sleep 1
seg_check "$M" pod-speed "$APP_PID" 1 12 "any(f[2] >= 1 for f in frames)"
grep -q '"speed": 1.5' "$HOME/.local/share/markhor/podcasts.json" \
  || fail "podcasts speed 1.5 not persisted"
cap light-podcasts-speed 110,60,920,600
stop_app

# --- Preview: Annotate/Save Annotated labelled; title
# follows Next to beta.png.
MARKHOR_PREVIEW_GEOMETRY="120,60,860,600" markhor-preview "$HOME/Pictures/alpha.png" >"$TMPDIR/pre.log" 2>&1 &
APP_PID=$!; sleep 2
grep -q PREVIEW_READY "$TMPDIR/pre.log" || fail "preview did not start"
focus_win "alpha.png"
cap light-preview 120,60,860,600
M=$(mark)
xdotool mousemove 948 83 click 1; sleep 1
seg_check "$M" pre-next "$APP_PID" 5 5 "any(f[2] >= 1 for f in frames)"
grep -q "PREVIEW_PAGE page=2 of=3" "$TMPDIR/pre.log" || fail "preview did not page to 2"
cap light-preview-next 120,60,860,600
stop_app

# --- Player: empty-state hint clears the headings.
MARKHOR_PLAYER_GEOMETRY="120,70,860,560" markhor-player >"$TMPDIR/pla.log" 2>&1 &
APP_PID=$!; sleep 2
grep -q PLAYER_READY "$TMPDIR/pla.log" || fail "player did not start"
focus_win "Player"
cap light-player 120,70,860,560
M=$(mark)
xdotool mousemove 550 230 click 1; sleep 1
seg_check "$M" pla-unchanged "$APP_PID" 5 5 \
  "any(f[2] == 0 and f[1] == 0 for f in frames) and all(f[2] == 0 for f in frames)"
stop_app

# --- Sticky Notes: focus Alpha, then Beta — BOTH notes repaint
# (previously only Beta did, leaving Alpha's stale caret).
markhor-stickies >"$TMPDIR/sti.log" 2>&1 &
APP_PID=$!; sleep 2
grep -q "STICKIES_READY notes=2" "$TMPDIR/sti.log" || fail "stickies did not start"
xdotool mousemove 200 200 click 1; sleep 1
M=$(mark)
xdotool mousemove 510 220 click 1; sleep 1
seg_check "$M" sti-refocus "$APP_PID" 3 3 \
  "sum(1 for f in frames if f[2] == 1) >= 2 and all(f[2] <= 1 for f in frames)"
# Single-note captures (a two-note composite would include
# bare X root between the notes): Alpha must show NO caret
# after refocus, Beta the caret.
cap light-stickies 120,120,260,190
cap light-stickies-second 430,140,260,190
stop_app

# --- Screenshot: Thumbnail fully labelled; toggle persists.
markhor-screenshot >"$TMPDIR/shot.log" 2>&1 &
APP_PID=$!; sleep 2
grep -q SCREENSHOT_READY "$TMPDIR/shot.log" || fail "screenshot did not start"
focus_win "Screenshot"
cap light-screenshot 200,120,560,430
M=$(mark)
xdotool mousemove 687 339 click 1; sleep 1
seg_check "$M" shot-thumb-toggle "$APP_PID" 4 4 \
  "any(f[2] == 2 for f in frames) and all(f[2] <= 2 for f in frames)"
grep -q "show_thumbnail = false" "$HOME/.config/markhor/screenshot.toml" \
  || fail "thumbnail toggle not persisted"
stop_app

# --- Store: result count fully visible; detail subtitle
# boxed inside the right edge. No install attempted.
MARKHOR_STORE_GEOMETRY="110,60,980,620" markhor-store >"$TMPDIR/sto.log" 2>&1 &
APP_PID=$!
_i=0
while ! grep -q "STORE_READY" "$TMPDIR/sto.log" 2>/dev/null; do
    _i=$((_i + 1)); [ "$_i" -lt 60 ] || fail "store did not become ready"
    sleep 1
done
grep -q "pk=unavailable" "$TMPDIR/sto.log" \
  || fail "expected honest PackageKit blocker (pk=unavailable)"
focus_win "Markhor Store"
cap light-store 110,60,980,620
M=$(mark)
xdotool mousemove 410 144 click 1; sleep 1
seg_check "$M" sto-detail "$APP_PID" 5 5 \
  "any(f[2] == 3 for f in frames) and all(f[2] <= 3 for f in frames)"
grep -q "STORE_DETAIL pkg=" "$TMPDIR/sto.log" || fail "store detail did not open"
cap light-store-detail 110,60,980,620
stop_app

# --- Voice Notes: Trim button clear of the first row;
# Trim toggle still engages.
MARKHOR_VOICEMEMOS_GEOMETRY="170,110,760,540" markhor-voicememos >"$TMPDIR/vm.log" 2>&1 &
APP_PID=$!; sleep 3
grep -q VOICEMEMOS_READY "$TMPDIR/vm.log" || fail "voicememos did not start"
focus_win "Voice Notes"
cap light-voicememos 170,110,760,540
M=$(mark)
xdotool mousemove 249 251 click 1; sleep 1
seg_check "$M" vm-trim "$APP_PID" 4 4 \
  "any(f[2] == 3 for f in frames) and all(f[2] <= 3 for f in frames)"
grep -q "VOICEMEMOS_TRIM_MODE on=true" "$TMPDIR/vm.log" || fail "trim mode did not engage"
cap light-voicememos-trim 170,110,760,540
stop_app

# --- Dark captures (restart each touched app). ---
printf 'mode = "dark"\n' > "$HOME/.config/markhor/theme.toml"
MARKHOR_CALENDAR_GEOMETRY="120,70,980,600" markhor-calendar >"$TMPDIR/cal.log" 2>&1 &
APP_PID=$!; sleep 2; cap dark-calendar 120,70,980,600; stop_app
MARKHOR_CONTACTS_GEOMETRY="110,60,980,620" markhor-contacts >"$TMPDIR/con.log" 2>&1 &
APP_PID=$!; sleep 2; cap dark-contacts 110,60,980,620; stop_app
MARKHOR_MAPS_GEOMETRY="110,60,980,640" markhor-maps >"$TMPDIR/map.log" 2>&1 &
APP_PID=$!; sleep 3; cap dark-maps 110,60,980,640; stop_app
MARKHOR_PHOTOS_GEOMETRY="110,70,980,620" markhor-photos >"$TMPDIR/pho.log" 2>&1 &
APP_PID=$!; sleep 2; cap dark-photos 110,70,980,620; stop_app
MARKHOR_PODCASTS_GEOMETRY="110,60,920,600" markhor-podcasts >"$TMPDIR/pod.log" 2>&1 &
APP_PID=$!; sleep 2; cap dark-podcasts 110,60,920,600; stop_app
MARKHOR_PREVIEW_GEOMETRY="120,60,860,600" markhor-preview "$HOME/Pictures/alpha.png" >"$TMPDIR/pre.log" 2>&1 &
APP_PID=$!; sleep 2; cap dark-preview 120,60,860,600; stop_app
MARKHOR_PLAYER_GEOMETRY="120,70,860,560" markhor-player >"$TMPDIR/pla.log" 2>&1 &
APP_PID=$!; sleep 2; cap dark-player 120,70,860,560; stop_app
markhor-stickies >"$TMPDIR/sti.log" 2>&1 &
APP_PID=$!; sleep 2
# Paper colours are theme-independent; focus Alpha so the
# dark capture shows the caret (and is not a duplicate).
xdotool mousemove 200 200 click 1; sleep 1
cap dark-stickies 120,120,260,190; stop_app
markhor-screenshot >"$TMPDIR/shot.log" 2>&1 &
APP_PID=$!; sleep 2; cap dark-screenshot 200,120,560,430; stop_app
MARKHOR_STORE_GEOMETRY="110,60,980,620" markhor-store >"$TMPDIR/sto.log" 2>&1 &
APP_PID=$!
_i=0
while ! grep -q "STORE_READY" "$TMPDIR/sto.log" 2>/dev/null; do
    _i=$((_i + 1)); [ "$_i" -lt 60 ] || fail "dark store did not become ready"
    sleep 1
done
cap dark-store 110,60,980,620; stop_app
MARKHOR_VOICEMEMOS_GEOMETRY="170,110,760,540" markhor-voicememos >"$TMPDIR/vm.log" 2>&1 &
APP_PID=$!; sleep 3; cap dark-voicememos 170,110,760,540; stop_app

python3 - <<'PYEOF' || fail "screenshots missing/identical"
import glob, hashlib
files = sorted(glob.glob("docs/screenshots/v0.0.49/*.png"))
assert len(files) == 27, files
hashes = {hashlib.md5(open(f, "rb").read()).hexdigest() for f in files}
assert len(hashes) == 27, "duplicate screenshots"
print("V049_SHOTS_OK", len(files))
PYEOF
echo "V049_PROOF_OK"
