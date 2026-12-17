#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# v108-proof.sh — v0.0.108 proof: markhor-music Up Next
# queue list scrolls to every queued track.
#
# Audit: queue rows painted after the playlist rows
# until y passed h - 200 and broke, with no scrollbar
# or wheel handling for the queue, so queued tracks
# past the fold were unreachable there — and when the
# playlist list filled its viewport the whole Up Next
# section was skipped, however long the queue.
# v0.0.108 partitions the sidebar between the
# playlist list and the Up Next list (identical layout
# when everything fits; on overflow neither section
# can starve the other and the playlist form stays
# fixed), scrolling the queue in pixel units, clipped
# to its viewport: gutter thumb per
# scrollbar_visibility, shared appkit math, thumb drag
# (grab preserved), track click per scrollbar_click
# before the other hits, wheel over the queue only,
# clamped at both ends, adding reveals the tail /
# Play Next the front, retained-scene fingerprint
# carries the offset.
#
# Deterministic gate: GUI under Xvfb, seeded scratch
# HOME with 2 playlists and 16 queued tagged tracks
# (last "Zqxw last queued"). At 980x620 the queue list
# is y=298 h=158 (header 274, form 464), content 512,
# max offset 354, gutter track x=214: wheel outside
# the queue scrolls it nothing, wheel over it 1 notch
# reaches offset 32 (one row pitch), thumb drag
# reaches max 354 with the last queued track painted
# fully above the playlist form (light + dark
# captures docs/screenshots/v0.0.108/), track click
# pages back a page (354 -> 196), wheel clamps at
# both ends. PID-scoped cleanup.
set -e
cd "$(dirname "$0")/.."
export PATH="$HOME/.cargo/bin:$PWD/target/apt-tools/root/usr/bin:$PATH"
export LD_LIBRARY_PATH="$PWD/target/apt-tools/root/usr/lib/x86_64-linux-gnu${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}"
export CARGO_BUILD_JOBS=2 LIBRARY_PATH="$PWD/tools/lib"
export TMPDIR="$PWD/target/tmp-build"; mkdir -p "$TMPDIR"
cargo build 2>/dev/null
cargo build --examples 2>/dev/null
export PATH="$PWD/target/debug:$PATH"
OUT=docs/screenshots/v0.0.108
mkdir -p "$OUT"; rm -f "$OUT"/*.png "$OUT"/exclusions.json
. "$(dirname "$0")/proof-common.sh"
export HOME="$PWD/target/v108-home-$RUN_ID"
export TMPDIR="$PWD/target/v108-tmp-$RUN_ID"
rm -rf "$HOME" "$TMPDIR"
mkdir -p "$HOME/.config/markhor" "$HOME/Desktop" "$HOME/Documents" \
  "$HOME/Downloads" "$HOME/Pictures" "$HOME/Music" \
  "$HOME/.local/share/markhor" "$TMPDIR"
printf 'comp_mode = "on"\n' > "$HOME/.config/markhor/wm.toml"
export XDG_RUNTIME_DIR="$TMPDIR/run"; mkdir -p "$XDG_RUNTIME_DIR"; chmod 700 "$XDG_RUNTIME_DIR"
export SDL_AUDIODRIVER=dummy
fail() {
    echo "V108_FAIL: $1"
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
    if [ -z "${V108_KEEP:-}" ]; then
        rm -rf "$LOCKDIR" "$HOME" "$TMPDIR" 2>/dev/null || true
    else
        echo "V108_KEEP tmp=$TMPDIR home=$HOME"
        rm -rf "$LOCKDIR" 2>/dev/null || true
    fi
}
trap cleanup EXIT

# --- Fixture: 16 tagged tracks in ~/Music, all queued,
# plus 2 playlists in the store. ---
i=1
while [ "$i" -le 16 ]; do
    n=$(printf '%02d' "$i")
    if [ "$i" -eq 16 ]; then title="Zqxw last queued"; else title="Queue Fixture $n"; fi
    ffmpeg -v error -y -f lavfi -i "sine=frequency=440:duration=2" \
      -metadata title="$title" \
      -metadata artist="Markhor Test Ensemble" \
      -metadata album="Gate Fixtures" \
      "$HOME/Music/queue-fixture-$n.wav" \
      || fail "ffmpeg fixture track $n"
    i=$((i + 1))
done
seed_store() {
    python3 - "$HOME" <<'PYEOF'
import json, os, sys
home = sys.argv[1]
queue = [os.path.join(home, "Music", "queue-fixture-%02d.wav" % i)
         for i in range(1, 17)]
store = {"playlists": [{"name": "Favourites", "tracks": []},
                       {"name": "Road Trip", "tracks": []}],
         "hidden": [], "queue": queue, "shuffle": False,
         "repeat": 0, "volume": 80, "eq_preset": "Flat",
         "eq_gains": [0.0] * 10}
with open(os.path.join(home, ".local/share/markhor/music.json"), "w") as f:
    json.dump(store, f)
print("V108_SEED_OK playlists=2 queue=16 last=Zqxw-last-queued index=15")
PYEOF
}
seed_store

Xvfb $DISP -screen 0 1280x800x24 >/dev/null 2>&1 &
_XV=$!; sleep 1; export DISPLAY=$DISP
eval "$(dbus-daemon --session --fork --print-address=1 --print-pid=1 | awk 'NR==1{print "DBUS_SESSION_BUS_ADDRESS="$1} NR==2{print "DBUS_PID="$1}')"
export DBUS_SESSION_BUS_ADDRESS

# Queue-list client coords at 980x620: list y=298
# h=158, gutter track x=214..220, content 512, max
# offset 354; at max the last queued row is
# y=424..452, fully above the playlist form at 464.
click_rel() { xdotool mousemove $(($WX + $1)) $(($WY + $2)) click 1; sleep "${3:-1}"; }
last_offset() {
    grep "$2" "$1" | tail -1 | sed -n 's/.*offset=\([0-9]*\).*/\1/p'
}

start_music() { # $1 mode
    seed_store
    printf 'mode = "%s"\n' "$1" > "$HOME/.config/markhor/theme.toml"
    : > "$TMPDIR/session.log"
    markhor-session >"$TMPDIR/session.log" 2>&1 &
    SES_PID=$!
    sleep 5
    grep -q "SESSION_STARTED" "$TMPDIR/session.log" || fail "session did not start ($1)"
    : > "$TMPDIR/music.log"
    MARKHOR_MUSIC_GEOMETRY=110,70,980,620 markhor-music >"$TMPDIR/music.log" 2>&1 &
    MUS_PID=$!
    sleep 3
    grep -q "MUSIC_READY tracks=16" "$TMPDIR/music.log" \
      || fail "music did not start ($1): $(tail -3 "$TMPDIR/music.log")"
    PWID=$(xdotool search --class Markhor-music | head -1)
    [ -n "$PWID" ] || PWID=$(xdotool search --name "^Music$" | head -1)
    [ -n "$PWID" ] || fail "music window not found ($1)"
    WX=$(xwininfo -id "$PWID" | awk '/Absolute upper-left X/ {print $4}')
    WY=$(xwininfo -id "$PWID" | awk '/Absolute upper-left Y/ {print $4}')
    echo "QUEUE_WINDOW x=$WX y=$WY list_y=298 list_h=158 track_x=214 max=354"
    sleep 1
}

run_mode() { # $1 mode, $2 shot
    start_music "$1"
    # Wheel outside the queue (playlist form area)
    # scrolls the queue nothing.
    xdotool mousemove $(($WX + 100)) $(($WY + 500))
    xdotool click 5; sleep 0.5
    N=$(grep -c "^MUSIC_QUEUE_SCROLL " "$TMPDIR/music.log" || true)
    [ "$N" = "0" ] || fail "wheel outside queue scrolled it ($N, $1)"
    # Wheel over the queue: one row pitch to offset 32.
    xdotool mousemove $(($WX + 100)) $(($WY + 360))
    xdotool click 5; sleep 0.8
    WOFF=$(last_offset "$TMPDIR/music.log" "^MUSIC_QUEUE_SCROLL offset=")
    [ "$WOFF" = "32" ] || fail "wheel to offset 32 (offset=$WOFF, $1)"
    grep -q "^MUSIC_QUEUE_SCROLL offset=32 max=354 items=16$" \
      "$TMPDIR/music.log" || fail "wheel max/items ($1)"
    echo "GUI_QUEUE_WHEEL_OK $1 offset=32 max=354"
    # Drag the thumb to the bottom: offset reaches max
    # 354, last queued track painted fully above the
    # playlist form. Thumb at offset 32: y=307 h=48.
    xdotool mousemove $(($WX + 217)) $(($WY + 331)) mousedown 1; sleep 0.5
    grep -q "MUSIC_QUEUE_SB_DRAG_BEGIN offset=32 max=354 " \
      "$TMPDIR/music.log" || fail "drag begin at 32, no jump ($1)"
    xdotool mousemove $(($WX + 217)) $(($WY + 600)); sleep 0.4
    xdotool mouseup 1; sleep 0.8
    grep -q "^MUSIC_QUEUE_SB_DRAG_END offset=354 max=354" \
      "$TMPDIR/music.log" || fail "drag end at max 354 ($1)"
    echo "GUI_QUEUE_SB_DRAG_OK $1 offset=max=354 last-queued-above-form"
    sh scripts/ov-capture.sh "$OUT/$2" || fail "capture ($1)"
    # Track click above the thumb pages back a page
    # (354 -> 196).
    click_rel 217 310 1
    TOFF=$(last_offset "$TMPDIR/music.log" "^MUSIC_QUEUE_SB_TRACK offset=")
    [ "$TOFF" = "196" ] \
      || fail "track page back (354 -> $TOFF, $1)"
    # Wheel clamps at both ends: down past max, up
    # past the top.
    xdotool mousemove $(($WX + 100)) $(($WY + 360))
    xdotool click --repeat 12 --delay 60 5; sleep 0.8
    WBOT=$(last_offset "$TMPDIR/music.log" "^MUSIC_QUEUE_SCROLL offset=")
    [ "$WBOT" = "354" ] || fail "wheel clamps at bottom (offset=$WBOT, $1)"
    xdotool click --repeat 12 --delay 60 4; sleep 0.8
    WTOP=$(last_offset "$TMPDIR/music.log" "^MUSIC_QUEUE_SCROLL offset=")
    [ "$WTOP" = "0" ] || fail "wheel clamps at top (offset=$WTOP, $1)"
    echo "GUI_QUEUE_TRACK_OK $1 page-back clamped-both-ends"
    kill_pid "$MUS_PID"; MUS_PID=""; sleep 0.5
    stop_session
}

run_mode light "light-music-queue.png"
run_mode dark "dark-music-queue.png"

python3 - <<'PYEOF' || fail "screenshots missing/identical"
import glob, hashlib
files = sorted(glob.glob("docs/screenshots/v0.0.108/*.png"))
assert len(files) == 2, files
hashes = {hashlib.md5(open(f, "rb").read()).hexdigest() for f in files}
assert len(hashes) == 2, "duplicate screenshots"
print("V108_SHOTS_OK", len(files))
PYEOF
python3 scripts/audit-broken-spaces.py "$OUT" || fail "broken spaces audit"
echo "V108_PROOF_OK"
