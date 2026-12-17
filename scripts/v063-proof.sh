#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# v063-proof.sh — v0.0.63 proof: seek-bar drag in Podcasts +
# Player (markhor-music got it in v0.0.62; these two were still
# click-to-seek only).
#
# Audit: both were ButtonPress-only — MotionNotify only set
# the cursor, no ButtonRelease handler (the appkit window
# mask already carried BUTTON_RELEASE + POINTER_MOTION),
# and a seek restarted ffplay without restoring the paused
# state, so seeking while paused unpaused. v0.0.63: press
# starts a drag, motion previews the target (bar + clock,
# no commit), release seeks exactly once preserving paused;
# a plain click is a zero-length drag. Track geometry from
# the spacing_xl token (was literal 24 / w-48).
#
# Deterministic gate: GUI under Xvfb, xdotool performs real
# press-move-release drags: Podcasts (local file:// feed +
# 60 s episode) dragged 10% -> 50% while playing (preview
# logged, no seek/play commit mid-drag, exactly one
# PODCASTS_SEEK on release), then paused + plain click at
# 25% (seek commits with paused=true); Player (60 s clip,
# ffplay backend) dragged 10% -> 50% playing, then paused
# and dragged 50% -> 75% (paused=true, bar frozen at 75%
# two seconds later). Dark run drags both again for the
# screenshots. Captures docs/screenshots/v0.0.63/ (light +
# dark). Cleanup is PID-scoped only.
set -e
cd "$(dirname "$0")/.."
export PATH="$HOME/.cargo/bin:$PATH"
export CARGO_BUILD_JOBS=2 LIBRARY_PATH="$PWD/tools/lib"
export TMPDIR="$PWD/target/tmp-build"; mkdir -p "$TMPDIR"
cargo build 2>/dev/null
cargo build --examples 2>/dev/null
export PATH="$PWD/target/debug:$PATH"
OUT=docs/screenshots/v0.0.63
mkdir -p "$OUT"; rm -f "$OUT"/*.png "$OUT"/exclusions.json
. "$(dirname "$0")/proof-common.sh"
export HOME="$PWD/target/v063-home-$RUN_ID"
export TMPDIR="$PWD/target/v063-tmp-$RUN_ID"
rm -rf "$HOME" "$TMPDIR"
mkdir -p "$HOME/.config/markhor" "$HOME/Desktop" "$HOME/Documents" \
  "$HOME/Downloads" "$HOME/Pictures" "$HOME/Music" \
  "$HOME/.local/share/markhor" "$TMPDIR"
printf 'comp_mode = "on"\n' > "$HOME/.config/markhor/wm.toml"
export XDG_RUNTIME_DIR="$TMPDIR/run"; mkdir -p "$XDG_RUNTIME_DIR"; chmod 700 "$XDG_RUNTIME_DIR"
export SDL_AUDIODRIVER=dummy
fail() {
    echo "V063_FAIL: $1"
    tail -20 "$TMPDIR/session.log" 2>/dev/null || true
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
    if [ -z "${V063_KEEP:-}" ]; then
        rm -rf "$LOCKDIR" "$HOME" "$TMPDIR" 2>/dev/null || true
    else
        echo "V063_KEEP tmp=$TMPDIR home=$HOME"
        rm -rf "$LOCKDIR" 2>/dev/null || true
    fi
}
trap cleanup EXIT

# --- Fixtures: 60 s episode (file:// feed) + 60 s clip. ---
ffmpeg -v error -y -f lavfi -i "sine=frequency=440:duration=60" \
  "$TMPDIR/episode.wav" || fail "ffmpeg episode fixture"
ffmpeg -v error -y -f lavfi -i "testsrc=size=320x180:rate=10:duration=60" \
  -f lavfi -i "sine=frequency=660:duration=60" -shortest \
  -c:v libx264 -pix_fmt yuv420p -c:a aac "$TMPDIR/clip.mp4" \
  || fail "ffmpeg clip fixture"
cat > "$TMPDIR/feed.xml" <<EOF
<?xml version="1.0" encoding="UTF-8"?>
<rss version="2.0" xmlns:itunes="http://www.itunes.com/dtds/podcast-1.0.dtd">
<channel><title>Drag Fixture Cast</title>
<item><title>Seek Drag Episode</title><pubDate>Sat, 12 Dec 2026 00:00:00 GMT</pubDate>
<itunes:duration>1:00</itunes:duration>
<enclosure url="$TMPDIR/episode.wav" type="audio/wav"/></item>
</channel></rss>
EOF
python3 - "$HOME" "$TMPDIR" <<'PYEOF' || fail "seed podcasts store"
import json, sys
home, tmp = sys.argv[1], sys.argv[2]
json.dump({"feeds": [{"title": "Drag Fixture Cast",
                      "url": "file://" + tmp + "/feed.xml"}],
           "progress": {}, "speed": 1.0, "downloads": {}, "played": []},
          open(home + "/.local/share/markhor/podcasts.json", "w"))
print("FIXTURE_MEDIA_OK episode+clip 60s, feed seeded")
PYEOF

Xvfb $DISP -screen 0 1280x800x24 >/dev/null 2>&1 &
_XV=$!; sleep 1; export DISPLAY=$DISP
eval "$(dbus-daemon --session --fork --print-address=1 --print-pid=1 | awk 'NR==1{print "DBUS_SESSION_BUS_ADDRESS="$1} NR==2{print "DBUS_PID="$1}')"
export DBUS_SESSION_BUS_ADDRESS

# Filled (accent) pixels on a seek-bar row: $1 png, $2 rel y,
# $3 track width; uses current WX/WY. Prints the count.
seek_filled() {
    python3 - "$1" "$WX" "$WY" "$2" "$3" <<'PYEOF'
import sys
from PIL import Image
im = Image.open(sys.argv[1]).convert("RGB")
x0 = int(sys.argv[2]) + 24
y = int(sys.argv[3]) + int(sys.argv[4])
w = int(sys.argv[5])
row = [im.getpixel((x, y)) for x in range(x0, x0 + w)]
filled = sum(1 for r, g, b in row if max(r, g, b) - min(r, g, b) > 60)
print(filled)
PYEOF
}
click_rel() { xdotool mousemove $(($WX + $1)) $(($WY + $2)) click 1; sleep "${3:-1}"; }
# Real drag along the seek bar: $1 rel y, $2..$4 rel x steps.
drag_seek() {
    _y=$1; shift
    xdotool mousemove $(($WX + $1)) $(($WY + _y)) mousedown 1; sleep 0.5
    shift
    for _x in "$@"; do
        xdotool mousemove $(($WX + _x)) $(($WY + _y)); sleep 0.4
    done
}

start_podcasts() {
    : > "$TMPDIR/pod.log"
    MARKHOR_PODCASTS_GEOMETRY=110,50,920,600 markhor-podcasts >"$TMPDIR/pod.log" 2>&1 &
    POD_PID=$!
    sleep 3
    grep -q "PODCASTS_READY feeds=1" "$TMPDIR/pod.log" || fail "podcasts did not start"
    PWID=$(xdotool search --class Markhor-podcasts | head -1)
    [ -n "$PWID" ] || fail "podcasts window not found"
    WX=$(xwininfo -id "$PWID" | awk '/Absolute upper-left X/ {print $4}')
    WY=$(xwininfo -id "$PWID" | awk '/Absolute upper-left Y/ {print $4}')
    echo "PODCASTS_WINDOW x=$WX y=$WY"
}
# Podcasts client coords (920x600): episode Play 847,79;
# player bar by=536, seek track x=24 w=872 (10%=111,
# 25%=242, 50%=460), bar y=586, hit centre y=588;
# Pause/Resume in bar ~757,561.

start_player() {
    : > "$TMPDIR/player.log"
    MARKHOR_PLAYER_GEOMETRY=120,70,860,560 markhor-player "$TMPDIR/clip.mp4" \
      >"$TMPDIR/player.log" 2>&1 &
    PLAYER_PID=$!
    sleep 3
    grep -q "PLAYER_READY backend=ffplay" "$TMPDIR/player.log" || fail "player did not start (ffplay)"
    grep -q "PLAYER_PLAY .* backend=ffplay" "$TMPDIR/player.log" || fail "player autoplay"
    PWID=$(xdotool search --class Markhor-player | head -1)
    [ -n "$PWID" ] || fail "player window not found"
    WX=$(xwininfo -id "$PWID" | awk '/Absolute upper-left X/ {print $4}')
    WY=$(xwininfo -id "$PWID" | awk '/Absolute upper-left Y/ {print $4}')
    echo "PLAYER_WINDOW x=$WX y=$WY"
    move_video
}
move_video() { # keep the ffplay video window off the remote
    VWID=$(xdotool search --name "clip" 2>/dev/null | head -1)
    if [ -n "$VWID" ]; then xdotool windowmove "$VWID" 930 560 2>/dev/null || true; sleep 1; fi
}
# Player client coords (860x560): seek track x=24 w=812
# (10%=105, 50%=430, 75%=633), bar y=168, hit centre y=172;
# Play/Pause 148,220.

run_light() {
    printf 'mode = "light"\n' > "$HOME/.config/markhor/theme.toml"
    : > "$TMPDIR/session.log"
    markhor-session >"$TMPDIR/session.log" 2>&1 &
    SES_PID=$!
    sleep 5
    grep -q "SESSION_STARTED" "$TMPDIR/session.log" || fail "session did not start (light)"

    # --- Podcasts: play, drag 10% -> 50% while playing. ---
    start_podcasts
    click_rel 847 79 3
    grep -q "PODCASTS_PLAY " "$TMPDIR/pod.log" || fail "episode playing"
    PLAYS=$(grep -c "^PODCASTS_PLAY " "$TMPDIR/pod.log")
    drag_seek 588 111 220 340 460
    sleep 0.4
    grep -q "PODCASTS_SEEK_DRAG frac=0.500" "$TMPDIR/pod.log" \
      || fail "podcasts drag preview at 50%"
    DRAG_LINES=$(grep -c "PODCASTS_SEEK_DRAG" "$TMPDIR/pod.log")
    [ "$DRAG_LINES" -ge 3 ] || fail "podcasts drag motion steps ($DRAG_LINES)"
    if grep -q "^PODCASTS_SEEK frac=" "$TMPDIR/pod.log"; then
        fail "podcasts seek committed before release"
    fi
    [ "$(grep -c "^PODCASTS_PLAY " "$TMPDIR/pod.log")" -eq "$PLAYS" ] \
      || fail "podcasts restarted mid-drag"
    sh scripts/ov-capture.sh "$OUT/light-podcasts-dragging.png" || fail "capture podcasts dragging"
    F=$(seek_filled "$OUT/light-podcasts-dragging.png" 589 872)
    [ "$F" -gt 380 ] && [ "$F" -lt 500 ] || fail "podcasts preview bar ~50% (filled=$F)"
    xdotool mousemove $(($WX + 460)) $(($WY + 588)) mouseup 1
    sleep 2
    grep -q "^PODCASTS_SEEK frac=0.500 position=30.0 .* paused=false" "$TMPDIR/pod.log" \
      || fail "podcasts one seek on release at 30s"
    SEEKS=$(grep -c "^PODCASTS_SEEK frac=" "$TMPDIR/pod.log")
    [ "$SEEKS" -eq 1 ] || fail "podcasts exactly one seek (got $SEEKS)"
    echo "GUI_PODCASTS_SEEK_DRAG_OK steps=$DRAG_LINES seeks=$SEEKS preview_filled=$F"

    # --- Podcasts paused + plain click at 25%: paused kept. ---
    click_rel 757 561 1
    click_rel 242 588 2
    grep -q "^PODCASTS_SEEK frac=0.250 position=15.0 .* paused=true" "$TMPDIR/pod.log" \
      || fail "podcasts click seek preserves paused"
    SEEKS=$(grep -c "^PODCASTS_SEEK frac=" "$TMPDIR/pod.log")
    [ "$SEEKS" -eq 2 ] || fail "podcasts click = one more seek (got $SEEKS)"
    sh scripts/ov-capture.sh "$OUT/light-podcasts-paused-click.png" || fail "capture podcasts paused click"
    F=$(seek_filled "$OUT/light-podcasts-paused-click.png" 589 872)
    [ "$F" -gt 160 ] && [ "$F" -lt 280 ] || fail "podcasts bar ~25% after click (filled=$F)"
    echo "GUI_PODCASTS_PAUSED_CLICK_OK seeks=$SEEKS filled=$F"
    kill_tree "$POD_PID"; POD_PID=""; sleep 0.5

    # --- Player: drag 10% -> 50% while playing. ---
    start_player
    PLAYS=$(grep -c "^PLAYER_PLAY " "$TMPDIR/player.log")
    drag_seek 172 105 220 330 430
    sleep 0.4
    grep -q "PLAYER_SEEK_DRAG frac=0.500" "$TMPDIR/player.log" \
      || fail "player drag preview at 50%"
    DRAG_LINES=$(grep -c "PLAYER_SEEK_DRAG" "$TMPDIR/player.log")
    [ "$DRAG_LINES" -ge 3 ] || fail "player drag motion steps ($DRAG_LINES)"
    if grep -q "^PLAYER_SEEK frac=" "$TMPDIR/player.log"; then
        fail "player seek committed before release"
    fi
    [ "$(grep -c "^PLAYER_PLAY " "$TMPDIR/player.log")" -eq "$PLAYS" ] \
      || fail "player restarted mid-drag"
    sh scripts/ov-capture.sh "$OUT/light-player-dragging.png" || fail "capture player dragging"
    F=$(seek_filled "$OUT/light-player-dragging.png" 172 812)
    [ "$F" -gt 340 ] && [ "$F" -lt 470 ] || fail "player preview bar ~50% (filled=$F)"
    xdotool mousemove $(($WX + 430)) $(($WY + 172)) mouseup 1
    sleep 2
    grep -q "^PLAYER_SEEK frac=0.500 position=30.0 .* paused=false" "$TMPDIR/player.log" \
      || fail "player one seek on release at 30s"
    SEEKS=$(grep -c "^PLAYER_SEEK frac=" "$TMPDIR/player.log")
    [ "$SEEKS" -eq 1 ] || fail "player exactly one seek (got $SEEKS)"
    echo "GUI_PLAYER_SEEK_DRAG_OK steps=$DRAG_LINES seeks=$SEEKS preview_filled=$F"

    # --- Player paused, drag 50% -> 75%: paused kept, frozen. ---
    move_video
    click_rel 148 220 1
    drag_seek 172 430 540 633
    sleep 0.4
    grep -q "PLAYER_SEEK_DRAG frac=0.750" "$TMPDIR/player.log" \
      || fail "player paused drag preview at 75%"
    xdotool mousemove $(($WX + 633)) $(($WY + 172)) mouseup 1
    sleep 2
    grep -q "^PLAYER_SEEK frac=0.750 position=45.0 .* paused=true" "$TMPDIR/player.log" \
      || fail "player paused seek preserves paused"
    SEEKS=$(grep -c "^PLAYER_SEEK frac=" "$TMPDIR/player.log")
    [ "$SEEKS" -eq 2 ] || fail "player exactly two seeks (got $SEEKS)"
    move_video
    sh scripts/ov-capture.sh "$OUT/light-player-paused-seeked.png" || fail "capture player paused seeked"
    F1=$(seek_filled "$OUT/light-player-paused-seeked.png" 172 812)
    [ "$F1" -gt 540 ] && [ "$F1" -lt 680 ] || fail "player bar ~75% (filled=$F1)"
    sleep 2
    sh scripts/ov-capture.sh "$TMPDIR/player-frozen.png" || fail "capture player frozen"
    F2=$(seek_filled "$TMPDIR/player-frozen.png" 172 812)
    D=$((F2 - F1)); [ "$D" -lt 0 ] && D=$((-D))
    [ "$D" -le 3 ] || fail "player position frozen while paused ($F1->$F2)"
    echo "GUI_PLAYER_PAUSED_SEEK_OK seeks=$SEEKS filled=$F1 frozen=$F2"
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

    start_podcasts
    click_rel 847 79 3
    grep -q "PODCASTS_PLAY " "$TMPDIR/pod.log" || fail "episode playing (dark)"
    drag_seek 588 111 280 460
    sleep 0.4
    grep -q "PODCASTS_SEEK_DRAG frac=0.500" "$TMPDIR/pod.log" \
      || fail "podcasts drag preview (dark)"
    sh scripts/ov-capture.sh "$OUT/dark-podcasts-dragging.png" || fail "capture podcasts dragging (dark)"
    xdotool mousemove $(($WX + 460)) $(($WY + 588)) mouseup 1
    sleep 1
    grep -q "^PODCASTS_SEEK frac=0.500 .* paused=false" "$TMPDIR/pod.log" \
      || fail "podcasts seek on release (dark)"
    echo "GUI_PODCASTS_SEEK_DRAG_OK dark"
    kill_tree "$POD_PID"; POD_PID=""; sleep 0.5

    start_player
    drag_seek 172 105 280 430
    sleep 0.4
    grep -q "PLAYER_SEEK_DRAG frac=0.500" "$TMPDIR/player.log" \
      || fail "player drag preview (dark)"
    sh scripts/ov-capture.sh "$OUT/dark-player-dragging.png" || fail "capture player dragging (dark)"
    xdotool mousemove $(($WX + 430)) $(($WY + 172)) mouseup 1
    sleep 1
    grep -q "^PLAYER_SEEK frac=0.500 .* paused=false" "$TMPDIR/player.log" \
      || fail "player seek on release (dark)"
    echo "GUI_PLAYER_SEEK_DRAG_OK dark"
    kill_tree "$PLAYER_PID"; PLAYER_PID=""; sleep 0.5
    stop_session
}
run_dark

python3 - <<'PYEOF' || fail "screenshots missing/identical"
import glob, hashlib
files = sorted(glob.glob("docs/screenshots/v0.0.63/*.png"))
assert len(files) == 6, files
hashes = {hashlib.md5(open(f, "rb").read()).hexdigest() for f in files}
assert len(hashes) == 6, "duplicate screenshots"
print("V063_SHOTS_OK", len(files))
PYEOF
python3 scripts/audit-broken-spaces.py "$OUT" || fail "broken spaces audit"
echo "V063_PROOF_OK"
