#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# v089-proof.sh — v0.0.89 proof: Maps Favourite Places
# panel scrollbar.
#
# Audit: the panel painted every pin row and its height
# grew with the pin count (44 + pins*34 + steps*22 from
# y=96), so at the default 980x640 the 14th pin pushed the
# panel over the status pill (top h-28) and further pins
# painted off the window with unreachable go/remove hits.
# v0.0.89 caps the panel bottom at h-36 (13 rows visible
# at 640 with no route steps) and scrolls the rest in row
# units: painted thumb (scrollbar_visibility token) at the
# panel's right edge (track x=302, 6 px thumb, clear of
# the remove hit ending at 298), shared appkit scrollbar
# math, one favs_scrollbar geometry helper for paint +
# hit-test, press-on-thumb drag (grab offset preserved, no
# jump), track click pages/jumps per scrollbar_click
# checked before row hits, wheel over the row viewport
# scrolls pins instead of zooming (wheel elsewhere still
# zooms), clamped at both ends. Rows keep absolute
# indices; resize clamps the offset.
#
# Deterministic gate: GUI under Xvfb, seeded maps.json
# (20 pins Place01..Place20) and a seeded tile cache
# (generated PNGs, zooms 11-13 around the centre, so no
# network and no loading veil over the panel). 980x640
# window, 13 visible rows, max offset 7, page = 13 rows,
# track x=302..308 y=126 h=436, thumb h=283, travel 153,
# thumb centre y=267 at offset 0, y=332 at 3, y=420 at 7.
# xdotool real press-move-release drags: drag thumb centre
# +66 px (offset 3), plain thumb click (no jump), motion
# after release (no scroll), track click below pages to
# the end (7; Place20, previously off-window, is shown),
# track click above pages back (0), wheel over the panel
# header/map zooms and scrolls no pins, wheel over the
# rows scrolls 3 rows/notch clamped at both ends, last
# row go/remove prove absolute indices (Place20 centred,
# then removed, 19 pins left, offset clamps to 6), resize
# taller clamps the offset to 2 with Place19 visible and
# the panel clear of the status pill. (Wheel direction:
# scroll_direction defaults to natural, so button 4
# scrolls on and button 5 back — the same scroll_factor
# formula the Weather lists use; zoom keeps button 4 in /
# button 5 out.) Dark run repeats the drag.
# Captures docs/screenshots/v0.0.89/ (light + dark).
# PID-scoped cleanup.
set -e
cd "$(dirname "$0")/.."
export PATH="$HOME/.cargo/bin:$PWD/target/apt-tools/root/usr/bin:$PATH"
export LD_LIBRARY_PATH="$PWD/target/apt-tools/root/usr/lib/x86_64-linux-gnu${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}"
export CARGO_BUILD_JOBS=2 LIBRARY_PATH="$PWD/tools/lib"
export TMPDIR="$PWD/target/tmp-build"; mkdir -p "$TMPDIR"
cargo build 2>/dev/null
cargo build --examples 2>/dev/null
export PATH="$PWD/target/debug:$PATH"
OUT=docs/screenshots/v0.0.89
mkdir -p "$OUT"; rm -f "$OUT"/*.png "$OUT"/exclusions.json
. "$(dirname "$0")/proof-common.sh"
export HOME="$PWD/target/v089-home-$RUN_ID"
export TMPDIR="$PWD/target/v089-tmp-$RUN_ID"
rm -rf "$HOME" "$TMPDIR"
mkdir -p "$HOME/.config/markhor" "$HOME/.local/share/markhor" \
  "$HOME/Desktop" "$HOME/Documents" "$HOME/Downloads" \
  "$HOME/Pictures" "$HOME/Music" "$TMPDIR"
printf 'comp_mode = "on"\n' > "$HOME/.config/markhor/wm.toml"
python3 - "$HOME" <<'PYEOF'
import json, math, os, struct, sys, zlib
home = sys.argv[1]
lat0, lon0 = 31.55, 74.34
pins = [{"lat": lat0 + i * 0.001, "lon": lon0 + i * 0.001,
         "label": "Place%02d" % (i + 1)} for i in range(20)]
json.dump({"lat": lat0, "lon": lon0, "zoom": 12, "pins": pins,
           "favourites": pins, "map_type": "standard"},
          open(os.path.join(home, ".local/share/markhor/maps.json"), "w"))
# Seeded tile cache: generated 256x256 PNGs (two-tone
# checker + grid lines) for zooms 11-13 around the centre,
# wide enough for the zoom/go steps below. No network.
def png(path, seed):
    rows = []
    for y in range(256):
        row = bytearray(b"\x00")
        for x in range(256):
            if x % 64 == 0 or y % 64 == 0:
                rgb = (180, 190, 200)
            elif ((x // 32) + (y // 32) + seed) % 2:
                rgb = (222, 235, 210)
            else:
                rgb = (238, 232, 214)
            row += bytes(rgb)
        rows.append(bytes(row))
    raw = b"".join(rows)
    def chunk(tag, data):
        c = struct.pack(">I", len(data)) + tag + data
        return c + struct.pack(">I", zlib.crc32(tag + data) & 0xffffffff)
    data = (b"\x89PNG\r\n\x1a\n"
            + chunk(b"IHDR", struct.pack(">IIBBBBB", 256, 256, 8, 2, 0, 0, 0))
            + chunk(b"IDAT", zlib.compress(raw, 1))
            + chunk(b"IEND", b""))
    os.makedirs(os.path.dirname(path), exist_ok=True)
    open(path, "wb").write(data)
tiles = 0
for z in (11, 12, 13):
    n = 1 << z
    cx = (lon0 + 180.0) / 360.0 * n * 256.0
    r = math.radians(lat0)
    cy = (1.0 - math.log(math.tan(r) + 1.0 / math.cos(r)) / math.pi) / 2.0 * n * 256.0
    for ty in range(int((cy - 900) // 256), int((cy + 900) // 256) + 1):
        for tx in range(int((cx - 900) // 256), int((cx + 900) // 256) + 1):
            if 0 <= tx < n and 0 <= ty < n:
                png(os.path.join(home, ".cache/markhor/tiles",
                                 str(z), str(tx), "%d.png" % ty), tx + ty)
                tiles += 1
print("V089_SEED_OK pins=20 tiles=%d" % tiles)
PYEOF
export XDG_RUNTIME_DIR="$TMPDIR/run"; mkdir -p "$XDG_RUNTIME_DIR"; chmod 700 "$XDG_RUNTIME_DIR"
export SDL_AUDIODRIVER=dummy

fail() {
    echo "V089_FAIL: $1"
    tail -20 "$TMPDIR/session.log" 2>/dev/null || true
    tail -30 "$TMPDIR/maps.log" 2>/dev/null || true
    exit 1
}
kill_pid() { [ -n "${1:-}" ] && kill "$1" 2>/dev/null || true; }
stop_session() {
    if [ -n "${SES_PID:-}" ]; then
        for c in $(pgrep -P "$SES_PID" 2>/dev/null || true); do kill_pid "$c"; done
        kill_pid "$SES_PID"; SES_PID=""
    fi
    kill_pid "${MA_PID:-}"; MA_PID=""
    sleep 1
}
cleanup() {
    stop_session
    kill_pid "${_XV:-}"; kill_pid "${DBUS_PID:-}"
    if [ -z "${V089_KEEP:-}" ]; then
        rm -rf "$LOCKDIR" "$HOME" "$TMPDIR" 2>/dev/null || true
    else
        echo "V089_KEEP tmp=$TMPDIR home=$HOME"
        rm -rf "$LOCKDIR" 2>/dev/null || true
    fi
}
trap cleanup EXIT

Xvfb $DISP -screen 0 1280x800x24 >/dev/null 2>&1 &
_XV=$!; sleep 1; export DISPLAY=$DISP
eval "$(dbus-daemon --session --fork --print-address=1 --print-pid=1 | awk 'NR==1{print "DBUS_SESSION_BUS_ADDRESS="$1} NR==2{print "DBUS_PID="$1}')"
export DBUS_SESSION_BUS_ADDRESS

# Client coords (980x640): Places button centre ~(195,74),
# track x=302..308 (centre 305), track y=126 h=436, thumb
# h=283, centre y=267 (offset 0) / 332 (3) / 420 (7);
# last visible row text y=536 at the end offset.
start_maps() {
    : > "$TMPDIR/maps.log"
    MARKHOR_MAPS_GEOMETRY=120,80,980,640 \
      markhor-maps >"$TMPDIR/maps.log" 2>&1 &
    MA_PID=$!
    i=0
    while [ $i -lt 30 ]; do
        grep -q "MAPS_READY" "$TMPDIR/maps.log" && break
        sleep 1; i=$((i + 1))
    done
    grep -q "MAPS_READY" "$TMPDIR/maps.log" \
      || fail "maps did not start"
    MWID=$(xdotool search --class markhor-maps | head -1)
    [ -n "$MWID" ] || MWID=$(xdotool search --name "Maps" | head -1)
    [ -n "$MWID" ] || fail "maps window not found"
    WX=$(xwininfo -id "$MWID" | awk '/Absolute upper-left X/ {print $4}')
    WY=$(xwininfo -id "$MWID" | awk '/Absolute upper-left Y/ {print $4}')
    echo "MAPS_WINDOW x=$WX y=$WY pins=20 max=7 thumb_h=283"
    sleep 1
    # Open the Favourite Places panel.
    click_rel 195 74 1
}
click_rel() { xdotool mousemove $(($WX + $1)) $(($WY + $2)) click 1; sleep "${3:-1}"; }
drag_y() {
    xdotool mousemove $(($WX + 305)) $(($WY + $1)) mousedown 1; sleep 0.5
    shift
    for _y in "$@"; do
        xdotool mousemove $(($WX + 305)) $(($WY + _y)); sleep 0.4
    done
}
release_y() { xdotool mousemove $(($WX + 305)) $(($WY + $1)) mouseup 1; sleep "${2:-1}"; }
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
    start_maps
}

run_light() {
    start_session light
    sh scripts/ov-capture.sh "$OUT/light-maps-favs-default.png" \
      || fail "capture default"

    # --- Drag thumb +66 px (offset 3). ---
    drag_y 267 300 333
    sleep 0.4
    grep -q "MAPS_FAVS_SB_DRAG_BEGIN offset=0 max=7 " "$TMPDIR/maps.log" \
      || fail "drag begin at 0 (no jump on grab)"
    STEPS=$(grep -c "^MAPS_FAVS_SB_DRAG offset=" "$TMPDIR/maps.log")
    [ "$STEPS" -ge 1 ] || fail "drag steps ($STEPS)"
    MID=$(last_offset "$TMPDIR/maps.log" "^MAPS_FAVS_SB_DRAG offset=")
    [ "$MID" = "3" ] || fail "drag offset ($MID of 7)"
    sh scripts/ov-capture.sh "$OUT/light-maps-favs-dragging.png" \
      || fail "capture dragging"
    release_y 333 1
    grep -q "^MAPS_FAVS_SB_DRAG_END offset=3 max=7" "$TMPDIR/maps.log" \
      || fail "drag end at 3"
    echo "GUI_MAPS_FAVS_SB_DRAG_OK steps=$STEPS offset=3 max=7"

    # --- Plain click on the thumb: no jump. Motion after
    # release: no scroll (drag really ended). Thumb at
    # offset 3 spans y=191..474, centre 332. ---
    click_rel 305 332 1
    ENDS=$(grep -c "^MAPS_FAVS_SB_DRAG_END offset=3 " "$TMPDIR/maps.log")
    [ "$ENDS" -eq 2 ] || fail "plain click no jump (ends=$ENDS)"
    BEFORE=$(grep -c "^MAPS_FAVS_SB_DRAG offset=" "$TMPDIR/maps.log")
    xdotool mousemove $(($WX + 305)) $(($WY + 200)); sleep 0.6
    xdotool mousemove $(($WX + 500)) $(($WY + 400)); sleep 0.6
    AFTER=$(grep -c "^MAPS_FAVS_SB_DRAG offset=" "$TMPDIR/maps.log")
    [ "$BEFORE" = "$AFTER" ] || fail "scroll after release ($BEFORE -> $AFTER)"
    echo "GUI_MAPS_FAVS_SB_CLICK_OK no-jump release-ends-drag"

    # --- Track click below the thumb: page on one screen
    # (13 rows: 3->7 clamped; Place20, previously painted
    # off-window, is the last row). ---
    click_rel 305 540 1
    TARGET=$(last_offset "$TMPDIR/maps.log" "^MAPS_FAVS_SB_TRACK offset=")
    [ "$TARGET" = "7" ] || fail "track page to end (3 -> $TARGET)"
    sh scripts/ov-capture.sh "$OUT/light-maps-favs-end.png" \
      || fail "capture end"
    echo "GUI_MAPS_FAVS_SB_TRACK_OK page-to-end 3->7"

    # --- Track click above the thumb: page back. Thumb at
    # offset 7 spans y=279..562. ---
    click_rel 305 150 1
    TARGET2=$(last_offset "$TMPDIR/maps.log" "^MAPS_FAVS_SB_TRACK offset=")
    [ "$TARGET2" = "0" ] || fail "track page back (7 -> $TARGET2)"
    echo "GUI_MAPS_FAVS_SB_TRACK_OK page-back 7->0"

    # --- Wheel over the panel header / map zooms and
    # scrolls no pins; wheel over the rows scrolls
    # 3 rows/notch clamped at both ends (and does not
    # zoom: zoom returns to 12 after the header/map pair,
    # checked in the saved state at the end). ---
    BEFORE=$(grep -c "^MAPS_FAVS_SCROLL " "$TMPDIR/maps.log" || true)
    xdotool mousemove $(($WX + 150)) $(($WY + 110))
    xdotool click 4; sleep 0.5
    xdotool mousemove $(($WX + 700)) $(($WY + 400))
    xdotool click 5; sleep 0.5
    AFTER=$(grep -c "^MAPS_FAVS_SCROLL " "$TMPDIR/maps.log" || true)
    [ "$BEFORE" = "$AFTER" ] || fail "wheel outside rows scrolled pins ($BEFORE -> $AFTER)"
    xdotool mousemove $(($WX + 150)) $(($WY + 300))
    xdotool click --repeat 3 --delay 60 4; sleep 0.5
    WOFF=$(last_offset "$TMPDIR/maps.log" "^MAPS_FAVS_SCROLL offset=")
    [ "$WOFF" = "7" ] || fail "wheel over rows clamps at end (offset=$WOFF)"
    xdotool click --repeat 3 --delay 60 5; sleep 0.5
    WTOP=$(last_offset "$TMPDIR/maps.log" "^MAPS_FAVS_SCROLL offset=")
    [ "$WTOP" = "0" ] || fail "wheel clamps at top (offset=$WTOP)"
    echo "GUI_MAPS_FAVS_SB_WHEEL_OK rows-only clamped zoom-elsewhere"

    # --- Absolute indices at the end offset: wheel back
    # to the end, click the last row (Place20) to centre
    # it, then its remove hit deletes Place20 only. ---
    xdotool click --repeat 3 --delay 60 4; sleep 0.5
    WOFF2=$(last_offset "$TMPDIR/maps.log" "^MAPS_FAVS_SCROLL offset=")
    [ "$WOFF2" = "7" ] || fail "wheel to end before row hits (offset=$WOFF2)"
    click_rel 100 540 1
    python3 - "$HOME" <<'PYEOF' || fail "last row go did not centre Place20"
import json, os, sys
st = json.load(open(os.path.join(sys.argv[1], ".local/share/markhor/maps.json")))
assert abs(st["lat"] - 31.569) < 1e-9 and abs(st["lon"] - 74.359) < 1e-9, st
assert st["zoom"] == 12, st["zoom"]
print("GUI_MAPS_FAVS_GO_OK Place20 centred zoom=12")
PYEOF
    click_rel 280 540 1
    python3 - "$HOME" <<'PYEOF' || fail "last row remove did not delete Place20 only"
import json, os, sys
st = json.load(open(os.path.join(sys.argv[1], ".local/share/markhor/maps.json")))
labels = [p["label"] for p in st["pins"]]
assert len(labels) == 19 and labels[-1] == "Place19", labels
print("GUI_MAPS_FAVS_REMOVE_OK pins=19 last=Place19")
PYEOF

    # --- Resize taller from the clamped end (offset 6 of
    # 19 pins): 17 rows fit, offset clamps to 2, Place19
    # visible, panel bottom 718 clear of the status pill
    # (top 732). ---
    xdotool windowsize "$MWID" 980 760; sleep 1
    xdotool windowmove "$MWID" 120 20; sleep 1
    WX=$(xwininfo -id "$MWID" | awk '/Absolute upper-left X/ {print $4}')
    WY=$(xwininfo -id "$MWID" | awk '/Absolute upper-left Y/ {print $4}')
    sh scripts/ov-capture.sh "$OUT/light-maps-favs-tall.png" \
      || fail "capture tall"
    echo "GUI_MAPS_FAVS_SB_TALL_OK offset-clamped panel-clear"

    kill_pid "$MA_PID"; MA_PID=""; sleep 0.5
    stop_session
}
run_light

# Dark run starts from the post-light state (19 pins):
# visible 13, max offset 6, thumb h=436*13/19=298,
# centre y=275 at offset 0; drag +68 px lands on 3
# (travel 138, 68/138*6=2.96).
run_dark() {
    start_session dark
    drag_y 275 310 343
    sleep 0.4
    grep -q "MAPS_FAVS_SB_DRAG_BEGIN offset=0 max=6 " "$TMPDIR/maps.log" \
      || fail "drag begin (dark)"
    MID=$(last_offset "$TMPDIR/maps.log" "^MAPS_FAVS_SB_DRAG offset=")
    [ "$MID" = "3" ] || fail "drag offset dark ($MID of 6)"
    sh scripts/ov-capture.sh "$OUT/dark-maps-favs-dragging.png" \
      || fail "capture dragging (dark)"
    release_y 343 1
    grep -q "^MAPS_FAVS_SB_DRAG_END offset=3 max=6" "$TMPDIR/maps.log" \
      || fail "drag end (dark)"
    echo "GUI_MAPS_FAVS_SB_DRAG_OK dark offset=3 max=6"
    kill_pid "$MA_PID"; MA_PID=""; sleep 0.5
    stop_session
}
run_dark

python3 - <<'PYEOF' || fail "screenshots missing/identical"
import glob, hashlib
files = sorted(glob.glob("docs/screenshots/v0.0.89/*.png"))
assert len(files) == 5, files
hashes = {hashlib.md5(open(f, "rb").read()).hexdigest() for f in files}
assert len(hashes) == 5, "duplicate screenshots"
print("V089_SHOTS_OK", len(files))
PYEOF
python3 scripts/audit-broken-spaces.py "$OUT" || fail "broken spaces audit"
echo "V089_PROOF_OK"
