#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# v066-proof.sh — v0.0.66 proof: scrollbar thumb drag in
# Player's Playlist / Recent / Chapters list columns.
#
# Audit: the three columns painted scrollbar track+thumb
# (v0.0.50) but the thumb could not be grabbed and the track
# did not respond — wheel was the only way to scroll, unlike
# macOS and unlike Files/Photos after v0.0.65. v0.0.66 wires
# the shared appkit scrollbar math in row units: press on the
# thumb starts a drag (grab offset preserved, no jump, plain
# click changes nothing), motion scrolls live 1:1, release
# ends it; track click pages/jumps per scrollbar_click.
#
# Deterministic gate: GUI under Xvfb, xdotool real
# press-move-release drags on fixtures (28 playlist rows,
# recents seeded 28 -> 10 after open truncates, a real
# 28-chapter .m4a from ffmpeg ffmetadata): each column drags
# to ~half, plain thumb click (no jump), motion after
# release (no scroll), track clicks page back/on. Dark run
# repeats the Playlist + Chapters drags. Captures
# docs/screenshots/v0.0.66/ (light + dark). PID-scoped cleanup.
set -e
cd "$(dirname "$0")/.."
export PATH="$HOME/.cargo/bin:$PWD/target/apt-tools/root/usr/bin:$PATH"
export CARGO_BUILD_JOBS=2 LIBRARY_PATH="$PWD/tools/lib"
export TMPDIR="$PWD/target/tmp-build"; mkdir -p "$TMPDIR"
cargo build 2>/dev/null
cargo build --examples 2>/dev/null
export PATH="$PWD/target/debug:$PATH"
OUT=docs/screenshots/v0.0.66
mkdir -p "$OUT"; rm -f "$OUT"/*.png "$OUT"/exclusions.json
. "$(dirname "$0")/proof-common.sh"
export HOME="$PWD/target/v066-home-$RUN_ID"
export TMPDIR="$PWD/target/v066-tmp-$RUN_ID"
rm -rf "$HOME" "$TMPDIR"
mkdir -p "$HOME/.config/markhor" "$HOME/Desktop" "$HOME/Documents" \
  "$HOME/Downloads" "$HOME/Pictures" "$HOME/Music" \
  "$HOME/.local/share/markhor" "$TMPDIR"
printf 'comp_mode = "on"\n' > "$HOME/.config/markhor/wm.toml"
export XDG_RUNTIME_DIR="$TMPDIR/run"; mkdir -p "$XDG_RUNTIME_DIR"; chmod 700 "$XDG_RUNTIME_DIR"
fail() {
    echo "V066_FAIL: $1"
    tail -20 "$TMPDIR/session.log" 2>/dev/null || true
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
    if [ -z "${V066_KEEP:-}" ]; then
        rm -rf "$LOCKDIR" "$HOME" "$TMPDIR" 2>/dev/null || true
    else
        echo "V066_KEEP tmp=$TMPDIR home=$HOME"
        rm -rf "$LOCKDIR" 2>/dev/null || true
    fi
}
trap cleanup EXIT

# --- Fixtures: 28 playlist + 28 recents in player.json, and
# a real 28-chapter audio file (ffmpeg ffmetadata). ---
seed_store() {
python3 - "$HOME" <<'PYEOF' || fail "seed store"
import json, sys
home = sys.argv[1]
store = {
    "playlist": [f"{home}/Videos/clip-{i:02d}.mp4" for i in range(1, 29)],
    "recents": [f"{home}/Videos/recent-{i:02d}.mp4" for i in range(1, 29)],
    "speed": 1.0, "volume": 80, "fullscreen": False,
}
with open(f"{home}/.local/share/markhor/player.json", "w") as f:
    json.dump(store, f)
print("FIXTURE_STORE_OK playlist=28 recents=28")
PYEOF
}
seed_store
python3 - "$TMPDIR" <<'PYEOF' || fail "chapter metadata"
import sys
lines = [";FFMETADATA1", "title=Chapter Fixture"]
for i in range(28):
    lines += ["[CHAPTER]", "TIMEBASE=1/1000",
              f"START={i*2000}", f"END={(i+1)*2000}",
              f"title=Chapter {i+1:02d}"]
open(f"{sys.argv[1]}/chapters.ffmeta", "w").write("\n".join(lines) + "\n")
PYEOF
ffmpeg -v error -f lavfi -i "sine=frequency=440:duration=56" \
  -i "$TMPDIR/chapters.ffmeta" -map_metadata 1 -c:a aac \
  "$TMPDIR/chapter-fixture.m4a" || fail "ffmpeg chapter fixture"
NCH=$(ffprobe -v error -show_chapters -of csv=p=0 "$TMPDIR/chapter-fixture.m4a" | wc -l)
[ "$NCH" -eq 28 ] || fail "chapter fixture chapters=$NCH"
echo "FIXTURE_CHAPTERS_OK chapters=28"

Xvfb $DISP -screen 0 1280x800x24 >/dev/null 2>&1 &
_XV=$!; sleep 1; export DISPLAY=$DISP
eval "$(dbus-daemon --session --fork --print-address=1 --print-pid=1 | awk 'NR==1{print "DBUS_SESSION_BUS_ADDRESS="$1} NR==2{print "DBUS_PID="$1}')"
export DBUS_SESSION_BUS_ADDRESS

click_rel() { xdotool mousemove $(($WX + $1)) $(($WY + $2)) click 1; sleep "${3:-1}"; }
drag_y() {
    _x=$1; shift
    xdotool mousemove $(($WX + _x)) $(($WY + $1)) mousedown 1; sleep 0.5
    shift
    for _y in "$@"; do
        xdotool mousemove $(($WX + _x)) $(($WY + _y)); sleep 0.4
    done
}
release_y() { xdotool mousemove $(($WX + $1)) $(($WY + $2)) mouseup 1; sleep "${3:-1}"; }
last_offset() {
    grep "$2" "$1" | tail -1 | sed -n 's/.*offset=\([0-9]*\).*/\1/p'
}

start_session() { # $1 mode
    printf 'mode = "%s"\n' "$1" > "$HOME/.config/markhor/theme.toml"
    : > "$TMPDIR/session.log"
    markhor-session >"$TMPDIR/session.log" 2>&1 &
    SES_PID=$!
    sleep 5
    grep -q "SESSION_STARTED" "$TMPDIR/session.log" || fail "session did not start ($1)"
}
# Player client coords (860x560): columns clip x=16/292/568,
# col_w=260, track x=280/556/832 w=8 (centres 284/560/836),
# track y=311 h=208, 7 visible rows. Playlist/Chapters:
# 28 rows, max offset 21, thumb h=52 centre y=337 at offset
# 0; half travel (+78) ends y=415 at offset 11. Recent: 10
# rows after open-truncate, max 3, thumb h=145 centre y=383;
# half travel (+32) ends y=415 at offset 2.
start_player() {
    : > "$TMPDIR/player.log"
    MARKHOR_PLAYER_GEOMETRY=110,60,860,560 MARKHOR_PLAYER_NO_AUTOPLAY=1 \
      markhor-player "$TMPDIR/chapter-fixture.m4a" \
      >"$TMPDIR/player.log" 2>&1 &
    PLAYER_PID=$!
    sleep 3
    grep -q "PLAYER_READY .* playlist=28" "$TMPDIR/player.log" || fail "player did not start"
    grep -q "PLAYER_OPEN .* chapters=28" "$TMPDIR/player.log" || fail "chapters not probed"
    PWID=$(xdotool search --class Markhor-player | head -1)
    [ -n "$PWID" ] || fail "player window not found"
    WX=$(xwininfo -id "$PWID" | awk '/Absolute upper-left X/ {print $4}')
    WY=$(xwininfo -id "$PWID" | awk '/Absolute upper-left Y/ {print $4}')
    echo "PLAYER_WINDOW x=$WX y=$WY"
}

run_light() {
    start_session light
    start_player

    # --- Playlist: drag thumb to ~half. ---
    drag_y 284 337 365 390 415
    sleep 0.4
    grep -q "PLAYER_SB_DRAG_BEGIN column=playlist offset=0 " "$TMPDIR/player.log" \
      || fail "playlist drag begin at 0 (no jump on grab)"
    STEPS=$(grep -c "^PLAYER_SB_DRAG column=playlist" "$TMPDIR/player.log")
    [ "$STEPS" -ge 2 ] || fail "playlist drag steps ($STEPS)"
    MID=$(last_offset "$TMPDIR/player.log" "^PLAYER_SB_DRAG column=playlist")
    [ "$MID" -ge 10 ] && [ "$MID" -le 12 ] || fail "playlist half offset ($MID of 21)"
    sh scripts/ov-capture.sh "$OUT/light-playlist-dragging.png" || fail "capture playlist dragging"
    release_y 284 415 1
    grep -q "^PLAYER_SB_DRAG_END column=playlist offset=$MID " "$TMPDIR/player.log" \
      || fail "playlist drag end at $MID"
    echo "GUI_PLAYER_SB_DRAG_OK playlist steps=$STEPS offset=$MID max=21"

    # --- Plain click on the thumb: no jump. Motion after
    # release: no scroll (drag really ended). ---
    click_rel 284 415 1
    ENDS=$(grep -c "^PLAYER_SB_DRAG_END column=playlist offset=$MID " "$TMPDIR/player.log")
    [ "$ENDS" -eq 2 ] || fail "playlist plain click no jump (ends=$ENDS)"
    BEFORE=$(grep -c "^PLAYER_SB_DRAG column=" "$TMPDIR/player.log")
    xdotool mousemove $(($WX + 284)) $(($WY + 340)); sleep 0.6
    xdotool mousemove $(($WX + 500)) $(($WY + 400)); sleep 0.6
    AFTER=$(grep -c "^PLAYER_SB_DRAG column=" "$TMPDIR/player.log")
    [ "$BEFORE" = "$AFTER" ] || fail "scroll after release ($BEFORE -> $AFTER)"
    echo "GUI_PLAYER_SB_CLICK_OK no-jump release-ends-drag"

    # --- Track click above the thumb: page back one screen.
    click_rel 284 320 1
    TARGET=$(last_offset "$TMPDIR/player.log" "^PLAYER_SB_TRACK column=playlist")
    [ -n "$TARGET" ] && [ "$TARGET" -lt "$MID" ] || fail "playlist track page back ($MID -> $TARGET)"
    echo "GUI_PLAYER_SB_TRACK_OK playlist page-back $MID->$TARGET"

    # --- Recent: drag thumb to ~half (max offset 3). ---
    drag_y 560 383 399 415
    sleep 0.4
    grep -q "PLAYER_SB_DRAG_BEGIN column=recent offset=0 " "$TMPDIR/player.log" \
      || fail "recent drag begin at 0"
    MID=$(last_offset "$TMPDIR/player.log" "^PLAYER_SB_DRAG column=recent")
    [ "$MID" -ge 1 ] && [ "$MID" -le 3 ] || fail "recent half offset ($MID of 3)"
    sh scripts/ov-capture.sh "$OUT/light-recent-dragging.png" || fail "capture recent dragging"
    release_y 560 415 1
    grep -q "^PLAYER_SB_DRAG_END column=recent offset=$MID " "$TMPDIR/player.log" \
      || fail "recent drag end at $MID"
    echo "GUI_PLAYER_SB_DRAG_OK recent offset=$MID max=3"

    # --- Chapters: drag thumb to ~half, track pages on. ---
    drag_y 836 337 365 390 415
    sleep 0.4
    grep -q "PLAYER_SB_DRAG_BEGIN column=chapters offset=0 " "$TMPDIR/player.log" \
      || fail "chapters drag begin at 0"
    MID=$(last_offset "$TMPDIR/player.log" "^PLAYER_SB_DRAG column=chapters")
    [ "$MID" -ge 10 ] && [ "$MID" -le 12 ] || fail "chapters half offset ($MID of 21)"
    sh scripts/ov-capture.sh "$OUT/light-chapters-dragging.png" || fail "capture chapters dragging"
    release_y 836 415 1
    grep -q "^PLAYER_SB_DRAG_END column=chapters offset=$MID " "$TMPDIR/player.log" \
      || fail "chapters drag end at $MID"
    click_rel 836 500 1
    TARGET=$(last_offset "$TMPDIR/player.log" "^PLAYER_SB_TRACK column=chapters")
    [ -n "$TARGET" ] && [ "$TARGET" -gt "$MID" ] || fail "chapters track page on ($MID -> $TARGET)"
    echo "GUI_PLAYER_SB_DRAG_OK chapters offset=$MID max=21 track->$TARGET"
    stop_session
}
run_light

run_dark() {
    seed_store
    start_session dark
    start_player
    drag_y 284 337 390 415
    sleep 0.4
    grep -q "PLAYER_SB_DRAG_BEGIN column=playlist offset=0 " "$TMPDIR/player.log" \
      || fail "playlist drag begin (dark)"
    sh scripts/ov-capture.sh "$OUT/dark-playlist-dragging.png" || fail "capture playlist dragging (dark)"
    release_y 284 415 1
    grep -q "^PLAYER_SB_DRAG_END column=playlist offset=" "$TMPDIR/player.log" \
      || fail "playlist drag end (dark)"
    echo "GUI_PLAYER_SB_DRAG_OK dark playlist"
    drag_y 836 337 390 415
    sleep 0.4
    grep -q "PLAYER_SB_DRAG_BEGIN column=chapters offset=0 " "$TMPDIR/player.log" \
      || fail "chapters drag begin (dark)"
    sh scripts/ov-capture.sh "$OUT/dark-chapters-dragging.png" || fail "capture chapters dragging (dark)"
    release_y 836 415 1
    grep -q "^PLAYER_SB_DRAG_END column=chapters offset=" "$TMPDIR/player.log" \
      || fail "chapters drag end (dark)"
    echo "GUI_PLAYER_SB_DRAG_OK dark chapters"
    stop_session
}
run_dark

python3 - <<'PYEOF' || fail "screenshots missing/identical"
import glob, hashlib
files = sorted(glob.glob("docs/screenshots/v0.0.66/*.png"))
assert len(files) == 5, files
hashes = {hashlib.md5(open(f, "rb").read()).hexdigest() for f in files}
assert len(hashes) == 5, "duplicate screenshots"
print("V066_SHOTS_OK", len(files))
PYEOF
python3 scripts/audit-broken-spaces.py "$OUT" || fail "broken spaces audit"
echo "V066_PROOF_OK"
