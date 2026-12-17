#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# v064-proof.sh — v0.0.64 proof: volume sliders in Music,
# Podcasts and Player.
#
# Audit: Music and Player volume was +/-10 step buttons only
# (no slider, unlike macOS); Podcasts had no volume control
# at all (ffplay launched without -volume, nothing persisted,
# no menu/CLI). v0.0.64: shared appkit volume slider
# (volume_slider_width token) in all three — press starts a
# drag, motion previews live (knob + % label, no commit, no
# restart), release commits exactly once (persist + restart
# in place preserving position/paused); a plain click is a
# zero-length drag. Podcasts gains persisted volume,
# ffplay -volume, Playback menu Volume Up/Down and
# --set-volume CLI (honest failure on a bad value).
#
# Deterministic gate: GUI under Xvfb, xdotool real
# press-move-release drags on 60 s fixtures: Music 25%->75%
# playing (store still 80 mid-drag, one MUSIC_VOLUME on
# release), then paused plain click at 50% (paused=true);
# Podcasts 25%->75% playing, store check; Player 25%->75%
# playing, then paused click at 50%. Dark run drags all
# three back to 25%. Captures docs/screenshots/v0.0.64/
# (light + dark). Cleanup is PID-scoped only.
set -e
cd "$(dirname "$0")/.."
export PATH="$HOME/.cargo/bin:$PATH"
export CARGO_BUILD_JOBS=2 LIBRARY_PATH="$PWD/tools/lib"
export TMPDIR="$PWD/target/tmp-build"; mkdir -p "$TMPDIR"
cargo build 2>/dev/null
cargo build --examples 2>/dev/null
export PATH="$PWD/target/debug:$PATH"
OUT=docs/screenshots/v0.0.64
mkdir -p "$OUT"; rm -f "$OUT"/*.png "$OUT"/exclusions.json
. "$(dirname "$0")/proof-common.sh"
export HOME="$PWD/target/v064-home-$RUN_ID"
export TMPDIR="$PWD/target/v064-tmp-$RUN_ID"
rm -rf "$HOME" "$TMPDIR"
mkdir -p "$HOME/.config/markhor" "$HOME/Desktop" "$HOME/Documents" \
  "$HOME/Downloads" "$HOME/Pictures" "$HOME/Music" \
  "$HOME/.local/share/markhor" "$TMPDIR"
printf 'comp_mode = "on"\n' > "$HOME/.config/markhor/wm.toml"
export XDG_RUNTIME_DIR="$TMPDIR/run"; mkdir -p "$XDG_RUNTIME_DIR"; chmod 700 "$XDG_RUNTIME_DIR"
export SDL_AUDIODRIVER=dummy
fail() {
    echo "V064_FAIL: $1"
    tail -20 "$TMPDIR/session.log" 2>/dev/null || true
    tail -30 "$TMPDIR/music.log" 2>/dev/null || true
    tail -30 "$TMPDIR/pod.log" 2>/dev/null || true
    tail -30 "$TMPDIR/player.log" 2>/dev/null || true
    exit 1
}
kill_pid() { [ -n "${1:-}" ] && kill "$1" 2>/dev/null || true; }
kill_tree() {
    if [ -n "${1:-}" ]; then
        for c in $(pgrep -P "$1" 2>/dev/null || true); do kill_pid "$c"; done
        kill_pid "$1"
    fi
}
stop_session() {
    kill_tree "${MUS_PID:-}"; MUS_PID=""
    kill_tree "${POD_PID:-}"; POD_PID=""
    kill_tree "${PLAYER_PID:-}"; PLAYER_PID=""
    if [ -n "${SES_PID:-}" ]; then
        for c in $(pgrep -P "$SES_PID" 2>/dev/null || true); do kill_pid "$c"; done
        kill_pid "$SES_PID"; SES_PID=""
    fi
    sleep 1
}
cleanup() {
    stop_session
    kill_pid "${_XV:-}"; kill_pid "${DBUS_PID:-}"
    if [ -z "${V064_KEEP:-}" ]; then
        rm -rf "$LOCKDIR" "$HOME" "$TMPDIR" 2>/dev/null || true
    else
        echo "V064_KEEP tmp=$TMPDIR home=$HOME"
        rm -rf "$LOCKDIR" 2>/dev/null || true
    fi
}
trap cleanup EXIT

# --- Fixtures: 60 s track / episode (file:// feed) / clip. ---
ffmpeg -v error -y -f lavfi -i "sine=frequency=440:duration=60" \
  -metadata title="Volume Fixture Tone" -metadata artist="Markhor Test Ensemble" \
  "$HOME/Music/volume-fixture.wav" || fail "ffmpeg track fixture"
ffmpeg -v error -y -f lavfi -i "sine=frequency=440:duration=60" \
  "$TMPDIR/episode.wav" || fail "ffmpeg episode fixture"
ffmpeg -v error -y -f lavfi -i "testsrc=size=320x180:rate=10:duration=60" \
  -f lavfi -i "sine=frequency=660:duration=60" -shortest \
  -c:v libx264 -pix_fmt yuv420p -c:a aac "$TMPDIR/clip.mp4" \
  || fail "ffmpeg clip fixture"
cat > "$TMPDIR/feed.xml" <<EOF
<?xml version="1.0" encoding="UTF-8"?>
<rss version="2.0" xmlns:itunes="http://www.itunes.com/dtds/podcast-1.0.dtd">
<channel><title>Volume Fixture Cast</title>
<item><title>Volume Episode</title><pubDate>Sat, 12 Dec 2026 00:00:00 GMT</pubDate>
<itunes:duration>1:00</itunes:duration>
<enclosure url="$TMPDIR/episode.wav" type="audio/wav"/></item>
</channel></rss>
EOF
python3 - "$HOME" "$TMPDIR" <<'PYEOF' || fail "seed podcasts store"
import json, sys
home, tmp = sys.argv[1], sys.argv[2]
json.dump({"feeds": [{"title": "Volume Fixture Cast",
                      "url": "file://" + tmp + "/feed.xml"}],
           "progress": {}, "speed": 1.0, "volume": 80,
           "downloads": {}, "played": []},
          open(home + "/.local/share/markhor/podcasts.json", "w"))
print("FIXTURE_MEDIA_OK track+episode+clip 60s, feed seeded")
PYEOF

# --- CLI: podcasts --set-volume round-trip + honest failure,
# then restore 80. Music --eq flat seeds its store (vol 80). ---
markhor-podcasts --set-volume 40 > "$TMPDIR/cli.log" 2>&1 || fail "--set-volume 40"
grep -q "PODCASTS_VOLUME volume=40" "$TMPDIR/cli.log" || fail "cli volume 40"
if markhor-podcasts --set-volume loud > "$TMPDIR/cli-bad.log" 2>&1; then
    fail "--set-volume loud must fail"
fi
grep -q "PODCASTS_VOLUME_FAIL" "$TMPDIR/cli-bad.log" || fail "cli honest failure"
markhor-podcasts --set-volume 80 >/dev/null 2>&1 || fail "--set-volume 80 restore"
markhor-music --eq flat >/dev/null 2>&1 || fail "music store seed"
echo "CLI_VOLUME_OK set/restore + honest failure"

Xvfb $DISP -screen 0 1280x800x24 >/dev/null 2>&1 &
_XV=$!; sleep 1; export DISPLAY=$DISP
eval "$(dbus-daemon --session --fork --print-address=1 --print-pid=1 | awk 'NR==1{print "DBUS_SESSION_BUS_ADDRESS="$1} NR==2{print "DBUS_PID="$1}')"
export DBUS_SESSION_BUS_ADDRESS

# Accent-filled pixels on a slider row: $1 png, $2 rel x0,
# $3 rel y, $4 track width; uses current WX/WY.
slider_filled() {
    python3 - "$1" "$WX" "$WY" "$2" "$3" "$4" <<'PYEOF'
import sys
from PIL import Image
im = Image.open(sys.argv[1]).convert("RGB")
x0 = int(sys.argv[2]) + int(sys.argv[4])
y = int(sys.argv[3]) + int(sys.argv[5])
w = int(sys.argv[6])
row = [im.getpixel((x, y)) for x in range(x0, x0 + w)]
print(sum(1 for r, g, b in row if max(r, g, b) - min(r, g, b) > 60))
PYEOF
}
click_rel() { xdotool mousemove $(($WX + $1)) $(($WY + $2)) click 1; sleep "${3:-1}"; }
# Real drag: $1 rel y, $2.. rel x steps; ends held down.
drag_x() {
    _y=$1; shift
    xdotool mousemove $(($WX + $1)) $(($WY + _y)) mousedown 1; sleep 0.5
    shift
    for _x in "$@"; do
        xdotool mousemove $(($WX + _x)) $(($WY + _y)); sleep 0.4
    done
}
release_x() { xdotool mousemove $(($WX + $1)) $(($WY + $2)) mouseup 1; sleep "${3:-2}"; }
store_vol() { # $1 store file
    python3 -c "import json,sys; print(json.load(open(sys.argv[1]))['volume'])" "$1"
}

start_music() {
    : > "$TMPDIR/music.log"
    MARKHOR_MUSIC_GEOMETRY=110,60,900,580 markhor-music >"$TMPDIR/music.log" 2>&1 &
    MUS_PID=$!
    sleep 3
    grep -q "MUSIC_READY tracks=1 backend=ffplay" "$TMPDIR/music.log" \
      || fail "music did not start"
    PWID=$(xdotool search --class Markhor-music | head -1)
    [ -n "$PWID" ] || fail "music window not found"
    WX=$(xwininfo -id "$PWID" | awk '/Absolute upper-left X/ {print $4}')
    WY=$(xwininfo -id "$PWID" | awk '/Absolute upper-left Y/ {print $4}')
    echo "MUSIC_WINDOW x=$WX y=$WY"
}
# Music client coords (900x580): track row 400,88; volume
# slider x=710 w=120 (25%=740, 50%=770, 75%=800), hit centre
# y=559; play/pause ~706,505.

start_podcasts() {
    : > "$TMPDIR/pod.log"
    MARKHOR_PODCASTS_GEOMETRY=110,50,920,600 markhor-podcasts >"$TMPDIR/pod.log" 2>&1 &
    POD_PID=$!
    sleep 3
    grep -q "PODCASTS_READY feeds=1" "$TMPDIR/pod.log" || fail "podcasts did not start"
    VOL_X=$(sed -n 's/.*PODCASTS_READY.*vol_x=\([0-9]*\).*/\1/p' "$TMPDIR/pod.log" | head -1)
    [ -n "$VOL_X" ] && [ "$VOL_X" -gt 0 ] || fail "podcasts vol_x reported"
    PWID=$(xdotool search --class Markhor-podcasts | head -1)
    [ -n "$PWID" ] || fail "podcasts window not found"
    WX=$(xwininfo -id "$PWID" | awk '/Absolute upper-left X/ {print $4}')
    WY=$(xwininfo -id "$PWID" | awk '/Absolute upper-left Y/ {print $4}')
    echo "PODCASTS_WINDOW x=$WX y=$WY vol_x=$VOL_X"
}
# Podcasts client coords (920x600): episode Play 847,79;
# volume slider x=$VOL_X w=120, hit centre y=569.

start_player() {
    : > "$TMPDIR/player.log"
    MARKHOR_PLAYER_GEOMETRY=120,70,860,560 markhor-player "$TMPDIR/clip.mp4" \
      >"$TMPDIR/player.log" 2>&1 &
    PLAYER_PID=$!
    sleep 3
    grep -q "PLAYER_READY backend=ffplay" "$TMPDIR/player.log" || fail "player did not start (ffplay)"
    PWID=$(xdotool search --class Markhor-player | head -1)
    [ -n "$PWID" ] || fail "player window not found"
    WX=$(xwininfo -id "$PWID" | awk '/Absolute upper-left X/ {print $4}')
    WY=$(xwininfo -id "$PWID" | awk '/Absolute upper-left Y/ {print $4}')
    echo "PLAYER_WINDOW x=$WX y=$WY"
    move_video
}
move_video() {
    VWID=$(xdotool search --name "clip" 2>/dev/null | head -1)
    if [ -n "$VWID" ]; then xdotool windowmove "$VWID" 930 560 2>/dev/null || true; sleep 1; fi
}
# Player client coords (860x560): volume slider x=110 w=120
# (25%=140, 50%=170, 75%=200), hit centre y=253;
# Play/Pause 148,220.

run_light() {
    printf 'mode = "light"\n' > "$HOME/.config/markhor/theme.toml"
    : > "$TMPDIR/session.log"
    markhor-session >"$TMPDIR/session.log" 2>&1 &
    SES_PID=$!
    sleep 5
    grep -q "SESSION_STARTED" "$TMPDIR/session.log" || fail "session did not start (light)"

    # --- Music: play, drag volume 25% -> 75% while playing. ---
    start_music
    click_rel 400 88 1
    click_rel 400 88 3
    grep -q "MUSIC_POS" "$TMPDIR/music.log" || fail "music playing"
    drag_x 559 740 770 800
    sleep 0.4
    grep -q "MUSIC_VOLUME_DRAG volume=75" "$TMPDIR/music.log" \
      || fail "music drag preview at 75"
    DRAG_LINES=$(grep -c "MUSIC_VOLUME_DRAG" "$TMPDIR/music.log")
    [ "$DRAG_LINES" -ge 3 ] || fail "music drag steps ($DRAG_LINES)"
    if grep -q "^MUSIC_VOLUME volume=" "$TMPDIR/music.log"; then
        fail "music volume committed before release"
    fi
    [ "$(store_vol "$HOME/.local/share/markhor/music.json")" = "80" ] \
      || fail "music store untouched mid-drag"
    sh scripts/ov-capture.sh "$OUT/light-music-dragging.png" || fail "capture music dragging"
    F=$(slider_filled "$OUT/light-music-dragging.png" 710 559 120)
    [ "$F" -gt 70 ] && [ "$F" -lt 110 ] || fail "music slider ~75% filled (filled=$F)"
    release_x 800 559 2
    grep -q "^MUSIC_VOLUME volume=75 paused=false" "$TMPDIR/music.log" \
      || fail "music one commit on release at 75"
    COMMITS=$(grep -c "^MUSIC_VOLUME volume=" "$TMPDIR/music.log")
    [ "$COMMITS" -eq 1 ] || fail "music exactly one commit (got $COMMITS)"
    [ "$(store_vol "$HOME/.local/share/markhor/music.json")" = "75" ] \
      || fail "music store persisted 75"
    echo "GUI_MUSIC_VOLUME_DRAG_OK steps=$DRAG_LINES commits=$COMMITS filled=$F"

    # --- Music paused + plain click at 50%: paused kept. ---
    click_rel 706 505 1
    click_rel 770 559 2
    grep -q "^MUSIC_VOLUME volume=50 paused=true" "$TMPDIR/music.log" \
      || fail "music click preserves paused"
    COMMITS=$(grep -c "^MUSIC_VOLUME volume=" "$TMPDIR/music.log")
    [ "$COMMITS" -eq 2 ] || fail "music click = one more commit (got $COMMITS)"
    sh scripts/ov-capture.sh "$OUT/light-music-paused.png" || fail "capture music paused"
    F=$(slider_filled "$OUT/light-music-paused.png" 710 559 120)
    [ "$F" -gt 40 ] && [ "$F" -lt 80 ] || fail "music slider ~50% (filled=$F)"
    echo "GUI_MUSIC_VOLUME_PAUSED_OK commits=$COMMITS filled=$F"
    kill_tree "$MUS_PID"; MUS_PID=""; sleep 0.5

    # --- Podcasts: play, drag volume 25% -> 75%. ---
    start_podcasts
    click_rel 847 79 3
    grep -q "PODCASTS_PLAY " "$TMPDIR/pod.log" || fail "episode playing"
    drag_x 569 $((VOL_X + 30)) $((VOL_X + 60)) $((VOL_X + 90))
    sleep 0.4
    grep -q "PODCASTS_VOLUME_DRAG volume=75" "$TMPDIR/pod.log" \
      || fail "podcasts drag preview at 75"
    if grep -q "^PODCASTS_VOLUME volume=" "$TMPDIR/pod.log"; then
        fail "podcasts volume committed before release"
    fi
    [ "$(store_vol "$HOME/.local/share/markhor/podcasts.json")" = "80" ] \
      || fail "podcasts store untouched mid-drag"
    sh scripts/ov-capture.sh "$OUT/light-podcasts-dragging.png" || fail "capture podcasts dragging"
    F=$(slider_filled "$OUT/light-podcasts-dragging.png" "$VOL_X" 569 120)
    [ "$F" -gt 70 ] && [ "$F" -lt 110 ] || fail "podcasts slider ~75% (filled=$F)"
    release_x $((VOL_X + 90)) 569 2
    grep -q "^PODCASTS_VOLUME volume=75 paused=false" "$TMPDIR/pod.log" \
      || fail "podcasts one commit on release at 75"
    COMMITS=$(grep -c "^PODCASTS_VOLUME volume=" "$TMPDIR/pod.log")
    [ "$COMMITS" -eq 1 ] || fail "podcasts exactly one commit (got $COMMITS)"
    [ "$(store_vol "$HOME/.local/share/markhor/podcasts.json")" = "75" ] \
      || fail "podcasts store persisted 75"
    echo "GUI_PODCASTS_VOLUME_DRAG_OK commits=$COMMITS filled=$F"
    kill_tree "$POD_PID"; POD_PID=""; sleep 0.5

    # --- Player: drag volume 25% -> 75% while playing. ---
    start_player
    drag_x 253 140 170 200
    sleep 0.4
    grep -q "PLAYER_VOLUME_DRAG volume=75" "$TMPDIR/player.log" \
      || fail "player drag preview at 75"
    if grep -q "^PLAYER_VOLUME volume=" "$TMPDIR/player.log"; then
        fail "player volume committed before release"
    fi
    sh scripts/ov-capture.sh "$OUT/light-player-dragging.png" || fail "capture player dragging"
    F=$(slider_filled "$OUT/light-player-dragging.png" 110 253 120)
    [ "$F" -gt 70 ] && [ "$F" -lt 110 ] || fail "player slider ~75% (filled=$F)"
    release_x 200 253 2
    grep -q "^PLAYER_VOLUME volume=75 paused=false" "$TMPDIR/player.log" \
      || fail "player one commit on release at 75"
    COMMITS=$(grep -c "^PLAYER_VOLUME volume=" "$TMPDIR/player.log")
    [ "$COMMITS" -eq 1 ] || fail "player exactly one commit (got $COMMITS)"
    echo "GUI_PLAYER_VOLUME_DRAG_OK commits=$COMMITS filled=$F"

    # --- Player paused + plain click at 50%: paused kept. ---
    move_video
    click_rel 148 220 1
    click_rel 170 253 2
    grep -q "^PLAYER_VOLUME volume=50 paused=true" "$TMPDIR/player.log" \
      || fail "player click preserves paused"
    COMMITS=$(grep -c "^PLAYER_VOLUME volume=" "$TMPDIR/player.log")
    [ "$COMMITS" -eq 2 ] || fail "player click = one more commit (got $COMMITS)"
    echo "GUI_PLAYER_VOLUME_PAUSED_OK commits=$COMMITS"
    kill_tree "$PLAYER_PID"; PLAYER_PID=""; sleep 0.5
    stop_session
}
run_light

run_dark() {
    printf 'mode = "dark"\n' > "$HOME/.config/markhor/theme.toml"
    : > "$TMPDIR/session.log"
    markhor-session >"$TMPDIR/session.log" 2>&1 &
    SES_PID=$!
    sleep 5
    grep -q "SESSION_STARTED" "$TMPDIR/session.log" || fail "session did not start (dark)"

    start_music
    click_rel 400 88 1
    click_rel 400 88 3
    grep -q "MUSIC_POS" "$TMPDIR/music.log" || fail "music playing (dark)"
    drag_x 559 770 740
    sleep 0.4
    grep -q "MUSIC_VOLUME_DRAG volume=25" "$TMPDIR/music.log" \
      || fail "music drag preview (dark)"
    sh scripts/ov-capture.sh "$OUT/dark-music-dragging.png" || fail "capture music dragging (dark)"
    release_x 740 559 1
    grep -q "^MUSIC_VOLUME volume=25 paused=false" "$TMPDIR/music.log" \
      || fail "music commit on release (dark)"
    [ "$(store_vol "$HOME/.local/share/markhor/music.json")" = "25" ] \
      || fail "music store persisted 25 (dark)"
    echo "GUI_MUSIC_VOLUME_DRAG_OK dark"
    kill_tree "$MUS_PID"; MUS_PID=""; sleep 0.5

    start_podcasts
    click_rel 847 79 3
    grep -q "PODCASTS_PLAY " "$TMPDIR/pod.log" || fail "episode playing (dark)"
    drag_x 569 $((VOL_X + 90)) $((VOL_X + 30))
    sleep 0.4
    grep -q "PODCASTS_VOLUME_DRAG volume=25" "$TMPDIR/pod.log" \
      || fail "podcasts drag preview (dark)"
    sh scripts/ov-capture.sh "$OUT/dark-podcasts-dragging.png" || fail "capture podcasts dragging (dark)"
    release_x $((VOL_X + 30)) 569 1
    grep -q "^PODCASTS_VOLUME volume=25 paused=false" "$TMPDIR/pod.log" \
      || fail "podcasts commit on release (dark)"
    echo "GUI_PODCASTS_VOLUME_DRAG_OK dark"
    kill_tree "$POD_PID"; POD_PID=""; sleep 0.5

    start_player
    drag_x 253 200 140
    sleep 0.4
    grep -q "PLAYER_VOLUME_DRAG volume=25" "$TMPDIR/player.log" \
      || fail "player drag preview (dark)"
    sh scripts/ov-capture.sh "$OUT/dark-player-dragging.png" || fail "capture player dragging (dark)"
    release_x 140 253 1
    grep -q "^PLAYER_VOLUME volume=25 paused=false" "$TMPDIR/player.log" \
      || fail "player commit on release (dark)"
    echo "GUI_PLAYER_VOLUME_DRAG_OK dark"
    kill_tree "$PLAYER_PID"; PLAYER_PID=""; sleep 0.5
    stop_session
}
run_dark

python3 - <<'PYEOF' || fail "screenshots missing/identical"
import glob, hashlib
files = sorted(glob.glob("docs/screenshots/v0.0.64/*.png"))
assert len(files) == 7, files
hashes = {hashlib.md5(open(f, "rb").read()).hexdigest() for f in files}
assert len(hashes) == 7, "duplicate screenshots"
print("V064_SHOTS_OK", len(files))
PYEOF
python3 scripts/audit-broken-spaces.py "$OUT" || fail "broken spaces audit"
echo "V064_PROOF_OK"
