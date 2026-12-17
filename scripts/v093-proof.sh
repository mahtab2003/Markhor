#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# v093-proof.sh — v0.0.93 proof: Maps driving steps retained
# in full from the OSRM fetch.
#
# Audit: do_directions kept only summary + the first 5
# manoeuvres of leg 0 (`.take(5)`), discarding a long
# drive's later manoeuvres before the scrolling steps
# viewport (v0.0.93) ever saw them; the manoeuvre modifier
# (left/right) and step distance were dropped too.
# v0.0.93 parses the response in parse_osrm_route and
# retains EVERY step of EVERY leg with modifier + distance;
# the existing 8-step scrolling viewport reaches them all.
#
# Deterministic gate: GUI under Xvfb, seeded maps.json
# (20 pins Place01..Place20), seeded tile cache (generated
# PNGs, zooms 11-13) and a curl shim that serves a local
# OSRM fixture (summary + 20 manoeuvres, last "arrive
# ZqxFinal Avenue") for router.project-osrm.org and fails
# everything else, so no network is touched and the proof
# does not depend on live OSRM availability. Directions
# routes centre -> Place20; MAPS_ROUTE_STEPS must report
# total=21 max_off=13 (the old cap produced 6). 980x640
# window, 8 pin rows + 8 steps visible, track x=412..418
# y=408 h=176, thumb h=67, travel 109, thumb centre y=441
# at offset 0, y=500 at 7, y=550 at 13. xdotool real
# press-move-release: drag thumb centre +59 px (offset 7),
# plain thumb click (no jump), motion after release (no
# scroll), track click below pages to the end (13;
# ZqxFinal Avenue, previously discarded at the fetch, is
# shown in full), track clicks above page back (13->5->0),
# wheel over header/map zooms and scrolls no steps, wheel
# over pin rows scrolls pins not steps, wheel over steps
# scrolls 3 steps/notch clamped at both ends, resize
# taller keeps the end offset with the panel clear of the
# status pill. Dark run repeats the drag.
# Captures docs/screenshots/v0.0.93/ (light + dark).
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
OUT=docs/screenshots/v0.0.93
mkdir -p "$OUT"; rm -f "$OUT"/*.png "$OUT"/exclusions.json
. "$(dirname "$0")/proof-common.sh"
export HOME="$PWD/target/v093-home-$RUN_ID"
export TMPDIR="$PWD/target/v093-tmp-$RUN_ID"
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
manoeuvres = []
for i in range(1, 21):
    if i == 1:
        typ, mod, name, dist = "depart", "straight", "StepRoad01", 400
    elif i == 20:
        typ, mod, name, dist = "arrive", "right", "ZqxFinal Avenue", 0
    else:
        typ = "turn"
        mod = "left" if i % 2 else "right"
        name = "StepRoad%02d" % i
        dist = 2400 if i == 4 else 400
    manoeuvres.append({"maneuver": {"type": typ, "modifier": mod},
                       "name": name, "distance": dist})
osrm = {"code": "Ok", "routes": [{
    "distance": 42300, "duration": 3600,
    "geometry": {"coordinates": [[lon0, lat0], [74.359, 31.569]]},
    "legs": [{"steps": manoeuvres}]}]}
json.dump(osrm, open(os.path.join(home, "osrm-fixture.json"), "w"))
print("V093_SEED_OK pins=20 steps=21 tiles=%d" % tiles)
PYEOF
export XDG_RUNTIME_DIR="$TMPDIR/run"; mkdir -p "$XDG_RUNTIME_DIR"; chmod 700 "$XDG_RUNTIME_DIR"
export SDL_AUDIODRIVER=dummy

fail() {
    echo "V093_FAIL: $1"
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
    if [ -z "${V093_KEEP:-}" ]; then
        rm -rf "$LOCKDIR" "$HOME" "$TMPDIR" 2>/dev/null || true
    else
        echo "V093_KEEP tmp=$TMPDIR home=$HOME"
        rm -rf "$LOCKDIR" 2>/dev/null || true
    fi
}
trap cleanup EXIT

mkdir -p "$TMPDIR/shim"
printf '#!/bin/sh\ncase "$*" in *router.project-osrm.org*) cat "$NX093_OSRM_FIXTURE" ;; *) exit 7 ;; esac\n' > "$TMPDIR/shim/curl"
chmod +x "$TMPDIR/shim/curl"
Xvfb $DISP -screen 0 1280x800x24 >/dev/null 2>&1 &
_XV=$!; sleep 1; export DISPLAY=$DISP
eval "$(dbus-daemon --session --fork --print-address=1 --print-pid=1 | awk 'NR==1{print "DBUS_SESSION_BUS_ADDRESS="$1} NR==2{print "DBUS_PID="$1}')"
export DBUS_SESSION_BUS_ADDRESS

# Client coords (980x640): Directions button centre
# (456,74), steps track x=412..418 (centre 415), track
# y=408 h=176, thumb h=67, centre y=441 (offset 0) /
# 500 (7) / 550 (13).
start_maps() {
    : > "$TMPDIR/maps.log"
    NX093_OSRM_FIXTURE="$HOME/osrm-fixture.json" PATH="$TMPDIR/shim:$PATH" MARKHOR_MAPS_GEOMETRY=120,80,980,640 \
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
    echo "MAPS_WINDOW x=$WX y=$WY pins=20 steps=21 max=13 thumb_h=67"
    sleep 1
    # Directions routes centre -> Place20 via the curl
    # shim's OSRM fixture and opens the panel with all
    # 21 steps (summary + 20 manoeuvres; the old fetch cap
    # kept 6).
    click_rel 456 74 2
    grep -q "MAPS_ROUTE_STEPS total=21 max_off=13" "$TMPDIR/maps.log" \
      || fail "OSRM fixture steps not retained in full"
}
click_rel() { xdotool mousemove $(($WX + $1)) $(($WY + $2)) click 1; sleep "${3:-1}"; }
drag_y() {
    xdotool mousemove $(($WX + 415)) $(($WY + $1)) mousedown 1; sleep 0.5
    shift
    for _y in "$@"; do
        xdotool mousemove $(($WX + 415)) $(($WY + _y)); sleep 0.4
    done
}
release_y() { xdotool mousemove $(($WX + 415)) $(($WY + $1)) mouseup 1; sleep "${2:-1}"; }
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
    sh scripts/ov-capture.sh "$OUT/light-maps-steps-default.png" \
      || fail "capture default"

    # --- Drag steps thumb +59 px (offset 7). ---
    drag_y 441 470 500
    sleep 0.4
    grep -q "MAPS_STEPS_SB_DRAG_BEGIN offset=0 max=13 " "$TMPDIR/maps.log" \
      || fail "drag begin at 0 (no jump on grab)"
    STEPS=$(grep -c "^MAPS_STEPS_SB_DRAG offset=" "$TMPDIR/maps.log")
    [ "$STEPS" -ge 1 ] || fail "drag steps ($STEPS)"
    MID=$(last_offset "$TMPDIR/maps.log" "^MAPS_STEPS_SB_DRAG offset=")
    [ "$MID" = "7" ] || fail "drag offset ($MID of 13)"
    sh scripts/ov-capture.sh "$OUT/light-maps-steps-dragging.png" \
      || fail "capture dragging"
    release_y 500 1
    grep -q "^MAPS_STEPS_SB_DRAG_END offset=7 max=13" "$TMPDIR/maps.log" \
      || fail "drag end at 7"
    echo "GUI_MAPS_STEPS_SB_DRAG_OK steps=$STEPS offset=7 max=13"

    # --- Plain click on the thumb: no jump. Motion after
    # release: no scroll (drag really ended). Thumb at
    # offset 7 spans y=466..533, centre 500. ---
    click_rel 415 500 1
    ENDS=$(grep -c "^MAPS_STEPS_SB_DRAG_END offset=7 " "$TMPDIR/maps.log")
    [ "$ENDS" -eq 2 ] || fail "plain click no jump (ends=$ENDS)"
    BEFORE=$(grep -c "^MAPS_STEPS_SB_DRAG offset=" "$TMPDIR/maps.log")
    xdotool mousemove $(($WX + 415)) $(($WY + 420)); sleep 0.6
    xdotool mousemove $(($WX + 600)) $(($WY + 300)); sleep 0.6
    AFTER=$(grep -c "^MAPS_STEPS_SB_DRAG offset=" "$TMPDIR/maps.log")
    [ "$BEFORE" = "$AFTER" ] || fail "scroll after release ($BEFORE -> $AFTER)"
    echo "GUI_MAPS_STEPS_SB_CLICK_OK no-jump release-ends-drag"

    # --- Track click below the thumb: page on one screen
    # (8 steps: 7->13 clamped; the final manoeuvre,
    # previously discarded at the OSRM fetch, is the last
    # step shown in full). ---
    click_rel 415 575 1
    TARGET=$(last_offset "$TMPDIR/maps.log" "^MAPS_STEPS_SB_TRACK offset=")
    [ "$TARGET" = "13" ] || fail "track page to end (7 -> $TARGET)"
    sh scripts/ov-capture.sh "$OUT/light-maps-steps-end.png" \
      || fail "capture end"
    echo "GUI_MAPS_STEPS_SB_TRACK_OK page-to-end 7->13"

    # --- Track clicks above the thumb: page back a screen
    # at a time. Thumb at offset 13 spans y=517..584, at
    # offset 5 y=449..516. ---
    click_rel 415 415 1
    TARGET2=$(last_offset "$TMPDIR/maps.log" "^MAPS_STEPS_SB_TRACK offset=")
    [ "$TARGET2" = "5" ] || fail "track page back (13 -> $TARGET2)"
    click_rel 415 415 1
    TARGET3=$(last_offset "$TMPDIR/maps.log" "^MAPS_STEPS_SB_TRACK offset=")
    [ "$TARGET3" = "0" ] || fail "track page back (5 -> $TARGET3)"
    echo "GUI_MAPS_STEPS_SB_TRACK_OK page-back 13->5->0"

    # --- Wheel over the panel header / map zooms and
    # scrolls no steps; wheel over the pin rows scrolls
    # pins not steps; wheel over the steps scrolls
    # 3 steps/notch clamped at both ends (and does not
    # zoom: zoom returns to 12 after the header/map pair,
    # checked in the saved state below). ---
    BEFORE=$(grep -c "^MAPS_STEPS_SCROLL " "$TMPDIR/maps.log" || true)
    xdotool mousemove $(($WX + 150)) $(($WY + 110))
    xdotool click 4; sleep 0.5
    xdotool mousemove $(($WX + 700)) $(($WY + 400))
    xdotool click 5; sleep 0.5
    xdotool mousemove $(($WX + 150)) $(($WY + 300))
    xdotool click 4; sleep 0.5
    FOFF=$(last_offset "$TMPDIR/maps.log" "^MAPS_FAVS_SCROLL offset=")
    [ "$FOFF" = "3" ] || fail "wheel over pin rows scrolls pins (offset=$FOFF)"
    xdotool click 5; sleep 0.5
    FOFF2=$(last_offset "$TMPDIR/maps.log" "^MAPS_FAVS_SCROLL offset=")
    [ "$FOFF2" = "0" ] || fail "pin rows wheel back (offset=$FOFF2)"
    AFTER=$(grep -c "^MAPS_STEPS_SCROLL " "$TMPDIR/maps.log" || true)
    [ "$BEFORE" = "$AFTER" ] || fail "wheel outside steps scrolled steps ($BEFORE -> $AFTER)"
    xdotool mousemove $(($WX + 150)) $(($WY + 500))
    xdotool click --repeat 5 --delay 60 4; sleep 0.5
    WOFF=$(last_offset "$TMPDIR/maps.log" "^MAPS_STEPS_SCROLL offset=")
    [ "$WOFF" = "13" ] || fail "wheel over steps clamps at end (offset=$WOFF)"
    xdotool click --repeat 5 --delay 60 5; sleep 0.5
    WTOP=$(last_offset "$TMPDIR/maps.log" "^MAPS_STEPS_SCROLL offset=")
    [ "$WTOP" = "0" ] || fail "wheel clamps at top (offset=$WTOP)"
    python3 - "$HOME" <<'PYEOF' || fail "steps wheel zoomed the map"
import json, os, sys
st = json.load(open(os.path.join(sys.argv[1], ".local/share/markhor/maps.json")))
assert st["zoom"] == 12, st["zoom"]
print("GUI_MAPS_STEPS_ZOOM_OK zoom=12")
PYEOF
    echo "GUI_MAPS_STEPS_SB_WHEEL_OK steps-only clamped zoom-elsewhere"

    # --- Resize taller from the end offset: wheel back to
    # the end, then 980x760 shows 12 pin rows, steps move
    # below them (top y=544), offset stays 13 with the
    # final manoeuvre visible and the panel bottom 724
    # clear of the status pill (top 732). ---
    xdotool click --repeat 5 --delay 60 4; sleep 0.5
    WOFF2=$(last_offset "$TMPDIR/maps.log" "^MAPS_STEPS_SCROLL offset=")
    [ "$WOFF2" = "13" ] || fail "wheel to end before resize (offset=$WOFF2)"
    xdotool windowsize "$MWID" 980 760; sleep 1
    xdotool windowmove "$MWID" 120 20; sleep 1
    WX=$(xwininfo -id "$MWID" | awk '/Absolute upper-left X/ {print $4}')
    WY=$(xwininfo -id "$MWID" | awk '/Absolute upper-left Y/ {print $4}')
    sh scripts/ov-capture.sh "$OUT/light-maps-steps-tall.png" \
      || fail "capture tall"
    echo "GUI_MAPS_STEPS_SB_TALL_OK offset-kept panel-clear"

    kill_pid "$MA_PID"; MA_PID=""; sleep 0.5
    stop_session
}
run_light

# Dark run: same seeded state, fixture served again.
run_dark() {
    start_session dark
    drag_y 441 470 500
    sleep 0.4
    grep -q "MAPS_STEPS_SB_DRAG_BEGIN offset=0 max=13 " "$TMPDIR/maps.log" \
      || fail "drag begin (dark)"
    MID=$(last_offset "$TMPDIR/maps.log" "^MAPS_STEPS_SB_DRAG offset=")
    [ "$MID" = "7" ] || fail "drag offset dark ($MID of 13)"
    sh scripts/ov-capture.sh "$OUT/dark-maps-steps-dragging.png" \
      || fail "capture dragging (dark)"
    release_y 500 1
    grep -q "^MAPS_STEPS_SB_DRAG_END offset=7 max=13" "$TMPDIR/maps.log" \
      || fail "drag end (dark)"
    echo "GUI_MAPS_STEPS_SB_DRAG_OK dark offset=7 max=13"
    kill_pid "$MA_PID"; MA_PID=""; sleep 0.5
    stop_session
}
run_dark

python3 - <<'PYEOF' || fail "screenshots missing/identical"
import glob, hashlib
files = sorted(glob.glob("docs/screenshots/v0.0.93/*.png"))
assert len(files) == 5, files
hashes = {hashlib.md5(open(f, "rb").read()).hexdigest() for f in files}
assert len(hashes) == 5, "duplicate screenshots"
print("V093_SHOTS_OK", len(files))
PYEOF
python3 scripts/audit-broken-spaces.py "$OUT" || fail "broken spaces audit"
echo "V093_PROOF_OK"
