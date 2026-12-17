#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# v107-proof.sh — v0.0.107 proof: markhor-photos Albums
# sidebar list scrolls to every album.
#
# Audit: draw_grid painted album rows until y passed
# h - 190 and broke, with no scrollbar or wheel
# handling for the album list, so albums past the
# fold were unselectable there (and Folders below
# started at the break point, colliding with the
# folder form). v0.0.107 scrolls the albums list in
# its own bounded viewport above the Folders section
# (Library/Favourites/Folders/form stay fixed; the
# viewport reserves the Folders section so nothing
# overlaps), in pixel units, clipped to the viewport:
# gutter thumb per scrollbar_visibility, shared
# appkit math, thumb drag (grab preserved), track
# click per scrollbar_click before the other hits,
# wheel over the list only, clamped at both ends,
# selecting keeps the place, creating reveals the
# new album, retained-scene fingerprint carries the
# offset.
#
# Deterministic gate: GUI under Xvfb, seeded scratch
# HOME with 16 albums (last "Zqxw last album") and
# the default Pictures folder. At 980x620 the list
# is y=146 h=248 (Folders header 400, folder row
# 424, form 470), content 608, max offset 360,
# gutter track x=209: wheel outside the list scrolls
# nothing, wheel over it 1 notch reaches offset 38
# (one row pitch), thumb drag reaches max 360 with
# the last album painted fully above the Folders
# section, clicking it at max offset selects it
# (light + dark captures docs/screenshots/v0.0.107/),
# track click pages back a page (360 -> 112), wheel
# clamps at both ends, and creating an album reveals
# it at the new max. PID-scoped cleanup.
set -e
cd "$(dirname "$0")/.."
export PATH="$HOME/.cargo/bin:$PWD/target/apt-tools/root/usr/bin:$PATH"
export LD_LIBRARY_PATH="$PWD/target/apt-tools/root/usr/lib/x86_64-linux-gnu${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}"
export CARGO_BUILD_JOBS=2 LIBRARY_PATH="$PWD/tools/lib"
export TMPDIR="$PWD/target/tmp-build"; mkdir -p "$TMPDIR"
cargo build 2>/dev/null
cargo build --examples 2>/dev/null
export PATH="$PWD/target/debug:$PATH"
OUT=docs/screenshots/v0.0.107
mkdir -p "$OUT"; rm -f "$OUT"/*.png "$OUT"/exclusions.json
. "$(dirname "$0")/proof-common.sh"
export HOME="$PWD/target/v107-home-$RUN_ID"
export TMPDIR="$PWD/target/v107-tmp-$RUN_ID"
rm -rf "$HOME" "$TMPDIR"
mkdir -p "$HOME/.config/markhor" "$HOME/Desktop" "$HOME/Documents" \
  "$HOME/Downloads" "$HOME/Pictures" "$HOME/Music" \
  "$HOME/.local/share/markhor" "$TMPDIR"
printf 'comp_mode = "on"\n' > "$HOME/.config/markhor/wm.toml"
python3 - "$HOME" <<'PYEOF'
import json, os, sys
home = sys.argv[1]
albums = []
for i in range(16):
    name = "Zqxw last album" if i == 15 else "Album %d of 16" % (i + 1)
    albums.append({"name": name, "photos": []})
store = {"albums": albums, "favourites": []}
with open(os.path.join(home, ".local/share/markhor/photos.json"), "w") as f:
    json.dump(store, f)
print("V107_SEED_OK albums=16 last=Zqxw-last-album index=15")
PYEOF
export XDG_RUNTIME_DIR="$TMPDIR/run"; mkdir -p "$XDG_RUNTIME_DIR"; chmod 700 "$XDG_RUNTIME_DIR"
export SDL_AUDIODRIVER=dummy
fail() {
    echo "V107_FAIL: $1"
    tail -20 "$TMPDIR/session.log" 2>/dev/null || true
    tail -30 "$TMPDIR/photos.log" 2>/dev/null || true
    exit 1
}
kill_pid() { [ -n "${1:-}" ] && kill "$1" 2>/dev/null || true; }
stop_session() {
    if [ -n "${SES_PID:-}" ]; then
        for c in $(pgrep -P "$SES_PID" 2>/dev/null || true); do kill_pid "$c"; done
        kill_pid "$SES_PID"; SES_PID=""
    fi
    kill_pid "${PHO_PID:-}"; PHO_PID=""
    sleep 1
}
cleanup() {
    stop_session
    kill_pid "${_XV:-}"; kill_pid "${DBUS_PID:-}"
    if [ -z "${V107_KEEP:-}" ]; then
        rm -rf "$LOCKDIR" "$HOME" "$TMPDIR" 2>/dev/null || true
    else
        echo "V107_KEEP tmp=$TMPDIR home=$HOME"
        rm -rf "$LOCKDIR" 2>/dev/null || true
    fi
}
trap cleanup EXIT

Xvfb $DISP -screen 0 1280x800x24 >/dev/null 2>&1 &
_XV=$!; sleep 1; export DISPLAY=$DISP
eval "$(dbus-daemon --session --fork --print-address=1 --print-pid=1 | awk 'NR==1{print "DBUS_SESSION_BUS_ADDRESS="$1} NR==2{print "DBUS_PID="$1}')"
export DBUS_SESSION_BUS_ADDRESS

# Albums-list client coords at 980x620: list y=146
# h=248, gutter track x=209..215, content 608, max
# offset 360; at max the last album row is y=356..388,
# fully above the Folders header at y=400.
click_rel() { xdotool mousemove $(($WX + $1)) $(($WY + $2)) click 1; sleep "${3:-1}"; }
last_offset() {
    grep "$2" "$1" | tail -1 | sed -n 's/.*offset=\([0-9]*\).*/\1/p'
}

start_photos() { # $1 mode
    # Reseed the 16 albums each mode: light mode's
    # create-reveal step adds a 17th to the store.
    python3 - "$HOME" <<'PYEOF2'
import json, os, sys
home = sys.argv[1]
albums = [{"name": "Zqxw last album" if i == 15 else "Album %d of 16" % (i + 1),
           "photos": []} for i in range(16)]
with open(os.path.join(home, ".local/share/markhor/photos.json"), "w") as f:
    json.dump({"albums": albums, "favourites": []}, f)
PYEOF2
    printf 'mode = "%s"\n' "$1" > "$HOME/.config/markhor/theme.toml"
    : > "$TMPDIR/session.log"
    markhor-session >"$TMPDIR/session.log" 2>&1 &
    SES_PID=$!
    sleep 5
    grep -q "SESSION_STARTED" "$TMPDIR/session.log" || fail "session did not start ($1)"
    : > "$TMPDIR/photos.log"
    MARKHOR_PHOTOS_GEOMETRY=110,70,980,620 markhor-photos >"$TMPDIR/photos.log" 2>&1 &
    PHO_PID=$!
    sleep 3
    grep -q "PHOTOS_READY photos=0" "$TMPDIR/photos.log" \
      || fail "photos did not start ($1): $(tail -3 "$TMPDIR/photos.log")"
    PWID=$(xdotool search --class markhor-photos | head -1)
    [ -n "$PWID" ] || PWID=$(xdotool search --name "^Photos$" | head -1)
    [ -n "$PWID" ] || fail "photos window not found ($1)"
    WX=$(xwininfo -id "$PWID" | awk '/Absolute upper-left X/ {print $4}')
    WY=$(xwininfo -id "$PWID" | awk '/Absolute upper-left Y/ {print $4}')
    echo "ALBUMS_WINDOW x=$WX y=$WY list_y=146 list_h=248 track_x=209 max=360"
    sleep 1
}

run_mode() { # $1 mode, $2 shot
    start_photos "$1"
    # Wheel outside the list (Folders section) scrolls
    # the album list nothing.
    xdotool mousemove $(($WX + 100)) $(($WY + 440))
    xdotool click 4; sleep 0.5
    N=$(grep -c "^PHOTOS_ALBUM_SCROLL " "$TMPDIR/photos.log" || true)
    [ "$N" = "0" ] || fail "wheel outside list scrolled ($N, $1)"
    # Wheel over the list: one row pitch to offset 38.
    xdotool mousemove $(($WX + 100)) $(($WY + 250))
    xdotool click 4; sleep 0.8
    WOFF=$(last_offset "$TMPDIR/photos.log" "^PHOTOS_ALBUM_SCROLL offset=")
    [ "$WOFF" = "38" ] || fail "wheel to offset 38 (offset=$WOFF, $1)"
    grep -q "^PHOTOS_ALBUM_SCROLL offset=38 max=360 items=16$" \
      "$TMPDIR/photos.log" || fail "wheel max/items ($1)"
    echo "GUI_ALBUM_WHEEL_OK $1 offset=38 max=360"
    # Drag the thumb to the bottom: offset reaches max
    # 360, last album painted fully above Folders.
    THUMB_Y=$(python3 -c "
max_off = 360
thumb_h = max(28, 248 * 248 // (max_off + 248))
print(146 + (248 - thumb_h) * 38 // max_off + 10)")
    xdotool mousemove $(($WX + 212)) $(($WY + $THUMB_Y)) mousedown 1; sleep 0.5
    grep -q "PHOTOS_ALBUM_SB_DRAG_BEGIN offset=38 max=360 " \
      "$TMPDIR/photos.log" || fail "drag begin at 38, no jump ($1)"
    xdotool mousemove $(($WX + 212)) $(($WY + 600)); sleep 0.4
    xdotool mouseup 1; sleep 0.8
    grep -q "^PHOTOS_ALBUM_SB_DRAG_END offset=360 max=360" \
      "$TMPDIR/photos.log" || fail "drag end at max 360 ($1)"
    echo "GUI_ALBUM_SB_DRAG_OK $1 offset=max=360 last-album-above-folders"
    # The last album is selectable, not just painted:
    # click its row at max offset (y 356..388) and it
    # becomes the album view, keeping the scroll place.
    click_rel 100 372 1
    grep -q "^PHOTOS_ALBUM_VIEW index=15 name=Zqxw last album offset=360 max=360$" \
      "$TMPDIR/photos.log" || fail "last album did not select ($1)"
    sh scripts/ov-capture.sh "$OUT/$2" || fail "capture ($1)"
    echo "GUI_ALBUM_SELECT_OK $1 last-album index=15 selected place-kept"
    # Track click above the thumb pages back a page
    # (360 -> 112).
    click_rel 212 160 1
    TOFF=$(last_offset "$TMPDIR/photos.log" "^PHOTOS_ALBUM_SB_TRACK offset=")
    [ "$TOFF" = "112" ] \
      || fail "track page back (360 -> $TOFF, $1)"
    # Wheel clamps at both ends: down past max, up
    # past the top.
    xdotool mousemove $(($WX + 100)) $(($WY + 250))
    xdotool click --repeat 12 --delay 60 4; sleep 0.8
    WBOT=$(last_offset "$TMPDIR/photos.log" "^PHOTOS_ALBUM_SCROLL offset=")
    [ "$WBOT" = "360" ] || fail "wheel clamps at bottom (offset=$WBOT, $1)"
    xdotool click --repeat 12 --delay 60 5; sleep 0.8
    WTOP=$(last_offset "$TMPDIR/photos.log" "^PHOTOS_ALBUM_SCROLL offset=")
    [ "$WTOP" = "0" ] || fail "wheel clamps at top (offset=$WTOP, $1)"
    echo "GUI_ALBUM_TRACK_OK $1 page-back clamped-both-ends"
    # Creating an album reveals it: type a name in the
    # folder/album field, click New Album, and the
    # list scrolls to the new max (17 albums: 398).
    click_rel 60 484 0.8
    xdotool type --delay 30 "Zqxw created"
    sleep 0.5
    click_rel 55 554 1
    grep -q "^PHOTOS_ALBUM_CREATED name=Zqxw created$" \
      "$TMPDIR/photos.log" || fail "album not created ($1)"
    grep -q "^PHOTOS_ALBUM_SCROLL offset=398 max=398 items=17$" \
      "$TMPDIR/photos.log" || fail "create did not reveal new album ($1)"
    echo "GUI_ALBUM_CREATE_OK $1 revealed offset=max=398 items=17"
    kill_pid "$PHO_PID"; PHO_PID=""; sleep 0.5
    stop_session
}

run_mode light "light-photos-albums.png"
run_mode dark "dark-photos-albums.png"

python3 - <<'PYEOF' || fail "screenshots missing/identical"
import glob, hashlib
files = sorted(glob.glob("docs/screenshots/v0.0.107/*.png"))
assert len(files) == 2, files
hashes = {hashlib.md5(open(f, "rb").read()).hexdigest() for f in files}
assert len(hashes) == 2, "duplicate screenshots"
print("V107_SHOTS_OK", len(files))
PYEOF
python3 scripts/audit-broken-spaces.py "$OUT" || fail "broken spaces audit"
echo "V107_PROOF_OK"
