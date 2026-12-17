#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# v069-proof.sh — v0.0.69 proof: Music sidebar scrollbar.
#
# Audit: the sidebar wheel offset scroll_sub was dead —
# incremented unbounded on wheel but never read by
# painting, so with more playlists than fit, rows painted
# over the playlist form/buttons and the rest were
# unreachable. v0.0.69 makes the playlist section
# genuinely scroll: thumb painted (scrollbar_visibility
# token), shared appkit scrollbar math in row units, one
# sidebar_scrollbar geometry helper for paint + hit-test,
# press-on-thumb drag (grab offset preserved, no jump),
# track click pages/jumps per scrollbar_click checked
# before sidebar row hits, wheel clamped at both ends.
#
# Deterministic gate: GUI under Xvfb, 28 seeded playlists
# (6 visible rows, max offset 22), xdotool real
# press-move-release drags: drag to ~half, plain thumb
# click (no jump), motion after release (no scroll),
# track clicks page back and on, wheel clamps at both
# ends. Dark run repeats the drag. Captures
# docs/screenshots/v0.0.69/ (light + dark). PID-scoped
# cleanup.
set -e
cd "$(dirname "$0")/.."
export PATH="$HOME/.cargo/bin:$PWD/target/apt-tools/root/usr/bin:$PATH"
export CARGO_BUILD_JOBS=2 LIBRARY_PATH="$PWD/tools/lib"
export TMPDIR="$PWD/target/tmp-build"; mkdir -p "$TMPDIR"
cargo build 2>/dev/null
cargo build --examples 2>/dev/null
export PATH="$PWD/target/debug:$PATH"
OUT=docs/screenshots/v0.0.69
mkdir -p "$OUT"; rm -f "$OUT"/*.png "$OUT"/exclusions.json
. "$(dirname "$0")/proof-common.sh"
export HOME="$PWD/target/v069-home-$RUN_ID"
export TMPDIR="$PWD/target/v069-tmp-$RUN_ID"
rm -rf "$HOME" "$TMPDIR"
mkdir -p "$HOME/.config/markhor" "$HOME/Desktop" "$HOME/Documents" \
  "$HOME/Downloads" "$HOME/Pictures" "$HOME/Music" \
  "$HOME/.local/share/markhor" "$TMPDIR"
printf 'comp_mode = "on"\n' > "$HOME/.config/markhor/wm.toml"
export XDG_RUNTIME_DIR="$TMPDIR/run"; mkdir -p "$XDG_RUNTIME_DIR"; chmod 700 "$XDG_RUNTIME_DIR"
export SDL_AUDIODRIVER=dummy
fail() {
    echo "V069_FAIL: $1"
    tail -20 "$TMPDIR/session.log" 2>/dev/null || true
    tail -30 "$TMPDIR/music.log" 2>/dev/null || true
    exit 1
}
kill_pid() { [ -n "${1:-}" ] && kill "$1" 2>/dev/null || true; }
stop_session() {
    if [ -n "${SES_PID:-}" ]; then
        for c in $(pgrep -P "$SES_PID" 2>/dev/null || true); do kill_pid "$c"; done
        kill_pid "$SES_PID"; SES_PID=""
    fi
    kill_pid "${MUS_PID:-}"; MUS_PID=""
    sleep 1
}
cleanup() {
    stop_session
    kill_pid "${_XV:-}"; kill_pid "${DBUS_PID:-}"
    if [ -z "${V069_KEEP:-}" ]; then
        rm -rf "$LOCKDIR" "$HOME" "$TMPDIR" 2>/dev/null || true
    else
        echo "V069_KEEP tmp=$TMPDIR home=$HOME"
        rm -rf "$LOCKDIR" 2>/dev/null || true
    fi
}
trap cleanup EXIT

# --- Fixture: 3 tracks + 28 seeded playlists. ---
i=1
while [ "$i" -le 3 ]; do
    n=$(printf '%02d' "$i")
    ffmpeg -v error -y -f lavfi -i "sine=frequency=440:duration=2" \
      -metadata title="Sidebar Fixture $n" \
      -metadata artist="Markhor Test Ensemble" \
      -metadata album="Gate Fixtures" \
      "$HOME/Music/sidebar-fixture-$n.wav" \
      || fail "ffmpeg fixture track $n"
    i=$((i + 1))
done
python3 - "$HOME" <<'PYEOF' || fail "seed playlists"
import json, sys
pls = [{"name": "Playlist %02d" % i, "tracks": []} for i in range(1, 29)]
with open(sys.argv[1] + "/.local/share/markhor/music.json", "w") as f:
    json.dump({"playlists": pls, "volume": 80}, f)
PYEOF
echo "FIXTURE_MEDIA_OK tracks=3 playlists=28"

Xvfb $DISP -screen 0 1280x800x24 >/dev/null 2>&1 &
_XV=$!; sleep 1; export DISPLAY=$DISP
eval "$(dbus-daemon --session --fork --print-address=1 --print-pid=1 | awk 'NR==1{print "DBUS_SESSION_BUS_ADDRESS="$1} NR==2{print "DBUS_PID="$1}')"
export DBUS_SESSION_BUS_ADDRESS

start_music() {
    : > "$TMPDIR/music.log"
    MARKHOR_MUSIC_GEOMETRY=110,60,900,580 markhor-music >"$TMPDIR/music.log" 2>&1 &
    MUS_PID=$!
    sleep 3
    grep -q "MUSIC_READY tracks=3" "$TMPDIR/music.log" \
      || fail "music did not start with 3 tracks"
    PWID=$(xdotool search --class Markhor-music | head -1)
    [ -n "$PWID" ] || PWID=$(xdotool search --name Music | head -1)
    [ -n "$PWID" ] || fail "music window not found"
    WX=$(xwininfo -id "$PWID" | awk '/Absolute upper-left X/ {print $4}')
    WY=$(xwininfo -id "$PWID" | awk '/Absolute upper-left Y/ {print $4}')
    echo "MUSIC_WINDOW x=$WX y=$WY"
}
# Client coords (900x580): sidebar scrollbar track
# x=214..220 (centre 217), track y=188 h=228; 6 visible
# playlist rows of 28, max offset 22, thumb h=48, centre
# y=212 at offset 0; half travel (+90) ends y=302 at
# offset 11.
click_rel() { xdotool mousemove $(($WX + $1)) $(($WY + $2)) click 1; sleep "${3:-1}"; }
drag_y() {
    xdotool mousemove $(($WX + 217)) $(($WY + $1)) mousedown 1; sleep 0.5
    shift
    for _y in "$@"; do
        xdotool mousemove $(($WX + 217)) $(($WY + _y)); sleep 0.4
    done
}
release_y() { xdotool mousemove $(($WX + 217)) $(($WY + $1)) mouseup 1; sleep "${2:-1}"; }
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
    start_music
}

run_light() {
    start_session light

    # --- Drag thumb to ~half. ---
    drag_y 212 242 272 302
    sleep 0.4
    grep -q "MUSIC_SB_SUB_DRAG_BEGIN offset=0 max=22 " "$TMPDIR/music.log" \
      || fail "drag begin at 0 (no jump on grab)"
    STEPS=$(grep -c "^MUSIC_SB_SUB_DRAG offset=" "$TMPDIR/music.log")
    [ "$STEPS" -ge 2 ] || fail "drag steps ($STEPS)"
    MID=$(last_offset "$TMPDIR/music.log" "^MUSIC_SB_SUB_DRAG offset=")
    [ "$MID" -ge 10 ] && [ "$MID" -le 12 ] || fail "half offset ($MID of 22)"
    sh scripts/ov-capture.sh "$OUT/light-music-dragging.png" || fail "capture dragging"
    release_y 302 1
    grep -q "^MUSIC_SB_SUB_DRAG_END offset=$MID max=22" "$TMPDIR/music.log" \
      || fail "drag end at $MID"
    echo "GUI_MUSIC_SB_SUB_DRAG_OK steps=$STEPS offset=$MID max=22"

    # --- Plain click on the thumb: no jump. Motion after
    # release: no scroll (drag really ended). ---
    click_rel 217 302 1
    ENDS=$(grep -c "^MUSIC_SB_SUB_DRAG_END offset=$MID " "$TMPDIR/music.log")
    [ "$ENDS" -eq 2 ] || fail "plain click no jump (ends=$ENDS)"
    BEFORE=$(grep -c "^MUSIC_SB_SUB_DRAG offset=" "$TMPDIR/music.log")
    xdotool mousemove $(($WX + 217)) $(($WY + 220)); sleep 0.6
    xdotool mousemove $(($WX + 500)) $(($WY + 300)); sleep 0.6
    AFTER=$(grep -c "^MUSIC_SB_SUB_DRAG offset=" "$TMPDIR/music.log")
    [ "$BEFORE" = "$AFTER" ] || fail "scroll after release ($BEFORE -> $AFTER)"
    echo "GUI_MUSIC_SB_SUB_CLICK_OK no-jump release-ends-drag"

    # --- Track click above the thumb: page back one
    # screen (7 rows). Then below: page on again. ---
    click_rel 217 200 1
    TARGET=$(last_offset "$TMPDIR/music.log" "^MUSIC_SB_SUB_TRACK offset=")
    [ -n "$TARGET" ] && [ "$TARGET" -lt "$MID" ] || fail "track page back ($MID -> $TARGET)"
    sh scripts/ov-capture.sh "$OUT/light-music-paged-back.png" || fail "capture paged back"
    echo "GUI_MUSIC_SB_SUB_TRACK_OK page-back $MID->$TARGET"
    click_rel 217 400 1
    TARGET2=$(last_offset "$TMPDIR/music.log" "^MUSIC_SB_SUB_TRACK offset=")
    [ -n "$TARGET2" ] && [ "$TARGET2" -gt "$TARGET" ] || fail "track page on ($TARGET -> $TARGET2)"
    echo "GUI_MUSIC_SB_SUB_TRACK_OK page-on $TARGET->$TARGET2"

    # --- Wheel clamps at both ends (was unbounded). ---
    xdotool mousemove $(($WX + 100)) $(($WY + 250))
    i=0; while [ "$i" -lt 15 ]; do xdotool click 5; sleep 0.15; i=$((i + 1)); done
    sleep 0.5
    WEND=$(last_offset "$TMPDIR/music.log" "^MUSIC_SCROLL_SUB offset=")
    [ "$WEND" = "22" ] || fail "wheel clamps at end (offset=$WEND)"
    OVER=$(grep "^MUSIC_SCROLL_SUB offset=" "$TMPDIR/music.log" \
      | sed -n 's/.*offset=\([0-9]*\).*/\1/p' | sort -n | tail -1)
    [ "$OVER" -le 22 ] || fail "wheel offset past end ($OVER)"
    i=0; while [ "$i" -lt 15 ]; do xdotool click 4; sleep 0.15; i=$((i + 1)); done
    sleep 0.5
    WTOP=$(last_offset "$TMPDIR/music.log" "^MUSIC_SCROLL_SUB offset=")
    [ "$WTOP" = "0" ] || fail "wheel clamps at top (offset=$WTOP)"
    echo "GUI_MUSIC_SB_SUB_WHEEL_CLAMP_OK end=22 top=0"

    kill_pid "$MUS_PID"; MUS_PID=""; sleep 0.5
    stop_session
}
run_light

run_dark() {
    start_session dark
    drag_y 212 257 302
    sleep 0.4
    grep -q "MUSIC_SB_SUB_DRAG_BEGIN offset=0 max=22 " "$TMPDIR/music.log" \
      || fail "drag begin (dark)"
    MID=$(last_offset "$TMPDIR/music.log" "^MUSIC_SB_SUB_DRAG offset=")
    [ "$MID" -ge 10 ] && [ "$MID" -le 12 ] || fail "half offset dark ($MID of 22)"
    sh scripts/ov-capture.sh "$OUT/dark-music-dragging.png" || fail "capture dragging (dark)"
    release_y 302 1
    grep -q "^MUSIC_SB_SUB_DRAG_END offset=$MID max=22" "$TMPDIR/music.log" \
      || fail "drag end (dark)"
    echo "GUI_MUSIC_SB_SUB_DRAG_OK dark offset=$MID max=22"
    kill_pid "$MUS_PID"; MUS_PID=""; sleep 0.5
    stop_session
}
run_dark

python3 - <<'PYEOF' || fail "screenshots missing/identical"
import glob, hashlib
files = sorted(glob.glob("docs/screenshots/v0.0.69/*.png"))
assert len(files) == 3, files
hashes = {hashlib.md5(open(f, "rb").read()).hexdigest() for f in files}
assert len(hashes) == 3, "duplicate screenshots"
print("V069_SHOTS_OK", len(files))
PYEOF
python3 scripts/audit-broken-spaces.py "$OUT" || fail "broken spaces audit"
echo "V069_PROOF_OK"
