#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# v060-proof.sh — v0.0.60 proof: Podcasts Discover (directory
# search) over the free no-key iTunes Search API.
#
# Audit: markhor-podcasts had NO directory search (only episode
# search within a subscribed feed; FEATURE-MATRIX row Out).
# The iTunes Search API was verified live from the sandbox
# (media=podcast results carry collectionName/artistName/
# feedUrl/artworkUrl100/trackCount/primaryGenreName/
# releaseDate; feedUrl is a real subscribable RSS feed).
#
# Deterministic gate: a local fixture HTTP server serves an
# iTunes-shaped /search response (2 subscribable results +
# 1 entry with no feedUrl, which must be skipped), RSS feeds,
# artwork PNGs and a real mp3 episode. The app is pointed at
# it via MARKHOR_PODCASTS_DIRECTORY_URL. CLI search, GUI search
# (typed + Search button), Subscribe from a result (store +
# episodes + Play), CLI dedupe, and the offline cache
# fallback (server killed) are all asserted. A live-API CLI
# check runs last in a separate HOME and is reported honestly
# (LIVE_DIRECTORY_OK / LIVE_DIRECTORY_UNAVAILABLE); the
# fixture path proves the feature either way.
# Captures docs/screenshots/v0.0.60/ (light + dark).
# Cleanup is PID-scoped only (no name-based pkill).
set -e
cd "$(dirname "$0")/.."
export PATH="$HOME/.cargo/bin:$PATH"
export CARGO_BUILD_JOBS=2 LIBRARY_PATH="$PWD/tools/lib"
export TMPDIR="$PWD/target/tmp-build"; mkdir -p "$TMPDIR"
cargo build 2>/dev/null
cargo build --examples 2>/dev/null
export PATH="$PWD/target/debug:$PATH"
OUT=docs/screenshots/v0.0.60
mkdir -p "$OUT"; rm -f "$OUT"/*.png "$OUT"/exclusions.json
. "$(dirname "$0")/proof-common.sh"
export HOME="$PWD/target/v060-home-$RUN_ID"
export TMPDIR="$PWD/target/v060-tmp-$RUN_ID"
rm -rf "$HOME" "$TMPDIR"
mkdir -p "$HOME/.config/markhor" "$HOME/Desktop" "$HOME/Documents" \
  "$HOME/Downloads" "$HOME/Pictures" "$HOME/Music" "$TMPDIR"
printf 'comp_mode = "on"\n' > "$HOME/.config/markhor/wm.toml"
export XDG_RUNTIME_DIR="$TMPDIR/run"; mkdir -p "$XDG_RUNTIME_DIR"; chmod 700 "$XDG_RUNTIME_DIR"
fail() {
    echo "V060_FAIL: $1"
    tail -20 "$TMPDIR/session.log" 2>/dev/null || true
    tail -30 "$TMPDIR/pod.log" 2>/dev/null || true
    tail -20 "$TMPDIR/server.log" 2>/dev/null || true
    exit 1
}
kill_pid() { [ -n "${1:-}" ] && kill "$1" 2>/dev/null || true; }
stop_session() {
    if [ -n "${SES_PID:-}" ]; then
        for c in $(pgrep -P "$SES_PID" 2>/dev/null || true); do kill_pid "$c"; done
        kill_pid "$SES_PID"; SES_PID=""
    fi
    kill_pid "${POD_PID:-}"; POD_PID=""
    sleep 1
}
cleanup() {
    stop_session
    kill_pid "${SERVER_PID:-}"
    kill_pid "${_XV:-}"; kill_pid "${DBUS_PID:-}"
    if [ -z "${V060_KEEP:-}" ]; then
        rm -rf "$LOCKDIR" "$HOME" "$TMPDIR" 2>/dev/null || true
    else
        echo "V060_KEEP tmp=$TMPDIR home=$HOME"
        rm -rf "$LOCKDIR" 2>/dev/null || true
    fi
}
trap cleanup EXIT

# --- Fixture media: real mp3 episode + artwork PNGs. ---
ffmpeg -v error -y -f lavfi -i "sine=frequency=440:duration=3" \
  -codec:a libmp3lame "$TMPDIR/ep1.mp3" || fail "ffmpeg episode fixture"
python3 - "$TMPDIR" <<'PYEOF' || fail "artwork fixtures"
import sys
from PIL import Image, ImageDraw
for name, bg, fg in [("art1.png", (180, 60, 40), (250, 220, 180)),
                     ("art2.png", (30, 90, 160), (200, 230, 255))]:
    im = Image.new("RGB", (100, 100), bg)
    d = ImageDraw.Draw(im)
    d.ellipse([20, 20, 80, 80], fill=fg)
    d.rectangle([42, 42, 58, 58], fill=bg)
    im.save(f"{sys.argv[1]}/{name}")
print("FIXTURE_MEDIA_OK")
PYEOF

# --- Fixture directory/feed server (iTunes-shaped). ---
cat > "$TMPDIR/server.py" <<'PYEOF'
import json, os, sys
from http.server import BaseHTTPRequestHandler, HTTPServer
TMP = sys.argv[1]
class H(BaseHTTPRequestHandler):
    def log_message(self, fmt, *args):
        with open(os.path.join(TMP, "requests.log"), "a") as f:
            f.write(self.path + "\n")
    def send_body(self, body, ctype):
        if isinstance(body, str):
            body = body.encode()
        self.send_response(200)
        self.send_header("Content-Type", ctype)
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)
    def do_GET(self):
        base = f"http://127.0.0.1:{self.server.server_port}"
        if self.path.startswith("/search"):
            self.send_body(json.dumps({"resultCount": 3, "results": [
                {"collectionName": "Fixture History Cast",
                 "artistName": "Fixture Author",
                 "feedUrl": base + "/feed.xml",
                 "artworkUrl100": base + "/art1.png",
                 "trackCount": 2, "primaryGenreName": "History",
                 "releaseDate": "2026-12-01T00:00:00Z"},
                {"collectionName": "Second Fixture Cast",
                 "artistName": "Another Author",
                 "feedUrl": base + "/feed2.xml",
                 "artworkUrl100": base + "/art2.png",
                 "trackCount": 1, "primaryGenreName": "Science",
                 "releaseDate": "2026-11-15T00:00:00Z"},
                {"collectionName": "No Feed Cast",
                 "artistName": "Nobody", "trackCount": 3,
                 "primaryGenreName": "Comedy"},
            ]}), "application/json")
        elif self.path in ("/feed.xml", "/feed2.xml"):
            n = 2 if self.path == "/feed.xml" else 1
            title = "Fixture History Cast" if n == 2 else "Second Fixture Cast"
            items = "".join(
                f"<item><title>Episode {i+1} of {title}</title>"
                f"<pubDate>Mon, 01 Dec 2026 00:00:00 GMT</pubDate>"
                f"<itunes:duration>0:03</itunes:duration>"
                f"<enclosure url=\"{base}/ep1.mp3\" type=\"audio/mpeg\"/></item>"
                for i in range(n))
            self.send_body(
                f"<?xml version=\"1.0\" encoding=\"UTF-8\"?>"
                f"<rss version=\"2.0\" xmlns:itunes=\"http://www.itunes.com/dtds/podcast-1.0.dtd\">"
                f"<channel><title>{title}</title>{items}</channel></rss>",
                "application/rss+xml")
        elif self.path in ("/art1.png", "/art2.png", "/ep1.mp3"):
            ctype = "image/png" if self.path.endswith(".png") else "audio/mpeg"
            with open(os.path.join(TMP, self.path[1:]), "rb") as f:
                self.send_body(f.read(), ctype)
        else:
            self.send_response(404); self.end_headers()
srv = HTTPServer(("127.0.0.1", int(sys.argv[2]) if len(sys.argv) > 2 else 0), H)
with open(os.path.join(TMP, "port"), "w") as f:
    f.write(str(srv.server_port))
srv.serve_forever()
PYEOF
: > "$TMPDIR/requests.log"
python3 "$TMPDIR/server.py" "$TMPDIR" >"$TMPDIR/server.log" 2>&1 &
SERVER_PID=$!
i=0; while [ ! -f "$TMPDIR/port" ] && [ $i -lt 50 ]; do sleep 0.2; i=$((i+1)); done
[ -f "$TMPDIR/port" ] || fail "fixture server did not start"
PORT=$(cat "$TMPDIR/port")
export MARKHOR_PODCASTS_DIRECTORY_URL="http://127.0.0.1:$PORT"
FEED1="http://127.0.0.1:$PORT/feed.xml"
FEED2="http://127.0.0.1:$PORT/feed2.xml"
echo "FIXTURE_SERVER port=$PORT"

# --- CLI directory search against the fixture. ---
markhor-podcasts --directory-search history > "$TMPDIR/cli-search.log" 2>&1 \
  || fail "CLI directory search"
cat "$TMPDIR/cli-search.log"
grep -q "PODCASTS_DIRECTORY_OK term=\"history\" results=2 skipped=1 cached=0" \
  "$TMPDIR/cli-search.log" || fail "CLI search counts (2 results, 1 skipped)"
grep -q "title=\"Fixture History Cast\".*feed=$FEED1" "$TMPDIR/cli-search.log" \
  || fail "CLI search first result"
grep -q "media=podcast" "$TMPDIR/requests.log" || fail "search query media=podcast"
grep -q "term=history" "$TMPDIR/requests.log" || fail "search query term=history"
[ -f "$HOME/.cache/markhor/podcasts-directory.json" ] || fail "directory cache written"
ls "$HOME/.cache/markhor/podcasts-art/"*.png >/dev/null 2>&1 \
  || fail "artwork cached on disk"
echo "CLI_DIRECTORY_OK results=2 skipped=1 cache+artwork on disk"

Xvfb $DISP -screen 0 1280x800x24 >/dev/null 2>&1 &
_XV=$!; sleep 1; export DISPLAY=$DISP
eval "$(dbus-daemon --session --fork --print-address=1 --print-pid=1 | awk 'NR==1{print "DBUS_SESSION_BUS_ADDRESS="$1} NR==2{print "DBUS_PID="$1}')"
export DBUS_SESSION_BUS_ADDRESS

start_podcasts() { # $1 = expected feeds
    : > "$TMPDIR/pod.log"
    MARKHOR_PODCASTS_GEOMETRY=110,60,920,600 markhor-podcasts >"$TMPDIR/pod.log" 2>&1 &
    POD_PID=$!
    sleep 3
    grep -q "PODCASTS_READY feeds=$1" "$TMPDIR/pod.log" \
      || fail "podcasts did not start (feeds=$1)"
    PWID=$(xdotool search --class Markhor-podcasts | head -1)
    [ -n "$PWID" ] || fail "podcasts window not found"
    WX=$(xwininfo -id "$PWID" | awk '/Absolute upper-left X/ {print $4}')
    WY=$(xwininfo -id "$PWID" | awk '/Absolute upper-left Y/ {print $4}')
    echo "PODCASTS_WINDOW x=$WX y=$WY"
}
click_rel() { xdotool mousemove $(($WX + $1)) $(($WY + $2)) click 1; sleep "${3:-1}"; }
# Client coords (920x600, sidebar 250, content x=278):
# Discover row 125,24; feed row1 125,64; dir field 448,66;
# Search btn ~657,66; Subscribe row1 ~861,145; Play ep1 847,77;
# Stop 853,559.

run_light() {
    printf 'mode = "light"\n' > "$HOME/.config/markhor/theme.toml"
    : > "$TMPDIR/session.log"
    markhor-session >"$TMPDIR/session.log" 2>&1 &
    SES_PID=$!
    sleep 5
    grep -q "SESSION_STARTED" "$TMPDIR/session.log" || fail "session did not start (light)"
    # No subscriptions yet: opens on Discover, cached CLI
    # results shown labelled.
    start_podcasts 0
    click_rel 448 66
    xdotool type --delay 40 "history"; sleep 0.5
    click_rel 657 66 2
    grep -q "PODCASTS_DIRECTORY term=\"history\" results=2 skipped=1 cached=0" \
      "$TMPDIR/pod.log" || fail "GUI directory search"
    sh scripts/ov-capture.sh "$OUT/light-discover-results.png" \
      || fail "capture light discover"
    echo "GUI_DIRECTORY_SEARCH_OK light"
    # Subscribe from the first result (existing subscribe path).
    click_rel 861 145 2
    grep -q "PODCASTS_SUBSCRIBED title=\"Fixture History Cast\" episodes=2" \
      "$TMPDIR/pod.log" || fail "GUI subscribe from result"
    python3 - "$HOME" "$FEED1" <<'PYEOF' || fail "store after GUI subscribe"
import json, sys
st = json.load(open(sys.argv[1] + "/.local/share/markhor/podcasts.json"))
assert [f["url"] for f in st["feeds"]] == [sys.argv[2]], st
print("STORE_OK feeds=1")
PYEOF
    sh scripts/ov-capture.sh "$OUT/light-discover-subscribed.png" \
      || fail "capture light subscribed"
    # Sidebar feed row -> episodes load; Play ep1 (real mp3).
    click_rel 125 64 2
    sh scripts/ov-capture.sh "$OUT/light-episodes.png" \
      || fail "capture light episodes"
    click_rel 847 77 2
    grep -q "PODCASTS_PLAY url=http://127.0.0.1:$PORT/ep1.mp3" \
      "$TMPDIR/pod.log" || fail "episode playback after subscribe"
    echo "GUI_SUBSCRIBE_EPISODES_PLAY_OK light"
    click_rel 853 559 1
    kill_pid "$POD_PID"; POD_PID=""; sleep 0.5
    stop_session
}
run_light

# --- CLI parity after GUI subscribe: dedupe + second feed. ---
markhor-podcasts --subscribe "$FEED1" > "$TMPDIR/cli-sub.log" 2>&1 \
  || fail "CLI subscribe dedupe"
grep -q "PODCASTS_SUBSCRIBE_OK already=1" "$TMPDIR/cli-sub.log" \
  || fail "CLI subscribe already=1"
markhor-podcasts --subscribe "$FEED2" >> "$TMPDIR/cli-sub.log" 2>&1 \
  || fail "CLI subscribe second feed"
grep -q "PODCASTS_SUBSCRIBE_OK already=0 title=\"Second Fixture Cast\" episodes=1" \
  "$TMPDIR/cli-sub.log" || fail "CLI subscribe second feed line"
markhor-podcasts --episodes "$FEED1" > "$TMPDIR/cli-eps.log" 2>&1 \
  || fail "CLI episodes"
grep -q "PODCASTS_EPISODES_OK count=2" "$TMPDIR/cli-eps.log" \
  || fail "CLI episodes count=2"
echo "CLI_SUBSCRIBE_OK dedupe + second feed + episodes=2"

# --- Offline: kill fixture, cache fallback + honest failure. ---
kill_pid "$SERVER_PID"; SERVER_PID=""; sleep 0.5
markhor-podcasts --directory-search history > "$TMPDIR/cli-offline.log" 2>&1 \
  || fail "offline cached search should succeed from cache"
grep -q "PODCASTS_DIRECTORY_OK term=\"history\" results=2 skipped=1 cached=1" \
  "$TMPDIR/cli-offline.log" || fail "offline search cached=1"
if markhor-podcasts --directory-search "never searched term" \
     > "$TMPDIR/cli-offline2.log" 2>&1; then
    fail "offline uncached search must fail honestly"
fi
grep -q "PODCASTS_DIRECTORY_FAIL" "$TMPDIR/cli-offline2.log" \
  || fail "offline uncached search FAIL line"
echo "OFFLINE_CACHE_OK cached term served, uncached term fails honestly"

run_dark() {
    printf 'mode = "dark"\n' > "$HOME/.config/markhor/theme.toml"
    : > "$TMPDIR/session.log"
    markhor-session >"$TMPDIR/session.log" 2>&1 &
    SES_PID=$!
    sleep 5
    grep -q "SESSION_STARTED" "$TMPDIR/session.log" || fail "session did not start (dark)"
    start_podcasts 2
    click_rel 125 24 1
    grep -q "PODCASTS_DISCOVER" "$TMPDIR/pod.log" || fail "Discover row (dark)"
    click_rel 448 66
    xdotool type --delay 40 "history"; sleep 0.5
    click_rel 657 66 2
    grep -q "PODCASTS_DIRECTORY term=\"history\" results=2 skipped=1 cached=1" \
      "$TMPDIR/pod.log" || fail "GUI offline cached search (dark)"
    sh scripts/ov-capture.sh "$OUT/dark-discover-offline.png" \
      || fail "capture dark discover"
    # Bring the fixture back on the same port so the dark
    # episodes shot shows real episodes, not the offline state.
    python3 "$TMPDIR/server.py" "$TMPDIR" "$PORT" >"$TMPDIR/server2.log" 2>&1 &
    SERVER_PID=$!
    sleep 1
    click_rel 125 64 2
    sh scripts/ov-capture.sh "$OUT/dark-episodes.png" \
      || fail "capture dark episodes"
    echo "GUI_OFFLINE_CACHE_OK dark"
    kill_pid "$POD_PID"; POD_PID=""; sleep 0.5
    stop_session
}
run_dark

# --- Live API check (reported honestly, fixture already
# proved the feature). Separate HOME so the proof cache and
# store stay fixture-shaped. ---
LIVE_HOME="$TMPDIR/live-home"; mkdir -p "$LIVE_HOME"
if env -u MARKHOR_PODCASTS_DIRECTORY_URL HOME="$LIVE_HOME" \
     markhor-podcasts --directory-search history > "$TMPDIR/live.log" 2>&1; then
    grep -E "PODCASTS_DIRECTORY_OK" "$TMPDIR/live.log" || true
    if grep -qE "PODCASTS_DIRECTORY_OK .* results=[1-9]" "$TMPDIR/live.log"; then
        echo "LIVE_DIRECTORY_OK (real iTunes Search API)"
    else
        echo "LIVE_DIRECTORY_UNAVAILABLE (live search returned no results)"
    fi
else
    tail -3 "$TMPDIR/live.log" || true
    echo "LIVE_DIRECTORY_UNAVAILABLE (live API unreachable from sandbox)"
fi

python3 - <<'PYEOF' || fail "screenshots missing/identical"
import glob, hashlib
files = sorted(glob.glob("docs/screenshots/v0.0.60/*.png"))
assert len(files) == 5, files
hashes = {hashlib.md5(open(f, "rb").read()).hexdigest() for f in files}
assert len(hashes) == 5, "duplicate screenshots"
print("V060_SHOTS_OK", len(files))
PYEOF
python3 scripts/audit-broken-spaces.py "$OUT" || fail "broken spaces audit"
echo "V060_PROOF_OK"
