#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# v196-proof.sh — v0.0.196 proof. markhor-maps
# bounded-geometry pass: at narrow 480 /
# font_size 17 the toolbar search field and
# Search button overlapped the right-anchored
# zoom/Drop Pin/Clear Pins group, the actions
# row backing pill was a fixed 792 px with
# Directions/My Location/Transit past the
# edge, the Favourite Places empty line
# painted unbounded, and the veil card /
# loading pill could cross the edge. Now
# both rows shrink proportionally inside the
# window (exact at the default 980), the
# pill is capped by maps_actions_max_width,
# and the panel/card/pill are window-bounded.
#
# Deterministic gate: GUI under Xvfb
# 1280x720, seeded scratch HOME (long-label
# pins), light+dark, default + font_size 17,
# Maps 980 wide + real resize to narrow 480,
# real clicks on Places (panel opens), the
# search field (typed) and My Location.
# MAPS_GEOM geometry is machine-checked at
# every capture. Captures
# docs/screenshots/v0.0.196/. PID-scoped
# cleanup.
set -e
cd "$(dirname "$0")/.."
export PATH="$HOME/.cargo/bin:$PWD/target/apt-tools/root/usr/bin:$PATH"
export LD_LIBRARY_PATH="$PWD/target/apt-tools/root/usr/lib/x86_64-linux-gnu${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}"
export CARGO_BUILD_JOBS=2 LIBRARY_PATH="$PWD/tools/lib"
export TMPDIR="$PWD/target/tmp-build"; mkdir -p "$TMPDIR"
cargo build 2>/dev/null
cargo build --examples 2>/dev/null
export PATH="$PWD/target/debug:$PATH"
OUT=docs/screenshots/v0.0.196
mkdir -p "$OUT"; rm -f "$OUT"/*.png "$OUT"/exclusions.json
. "$(dirname "$0")/proof-common.sh"
export HOME="$PWD/target/v196-home-$RUN_ID"
export TMPDIR="$PWD/target/v196-tmp-$RUN_ID"
rm -rf "$HOME" "$TMPDIR"
mkdir -p "$HOME/.config/markhor" "$HOME/.cache/markhor" "$HOME/Desktop" \
  "$HOME/Documents" "$HOME/Downloads" "$HOME/Pictures" "$HOME/Music" \
  "$HOME/Videos" "$HOME/.local/share/markhor" \
  "$HOME/.local/share/applications" "$TMPDIR"
printf 'comp_mode = "on"\n' > "$HOME/.config/markhor/wm.toml"
printf 'dnd = true\n' > "$HOME/.config/markhor/notify.toml"
export XDG_RUNTIME_DIR="$TMPDIR/run"; mkdir -p "$XDG_RUNTIME_DIR"; chmod 700 "$XDG_RUNTIME_DIR"
export SDL_AUDIODRIVER=dummy
CFG="$HOME/.config/markhor"
# Seed long-label pins so the Favourite
# Places panel rows paint (and ellipsise).
cat > "$HOME/.local/share/markhor/maps.json" <<'EOF'
{"lat": 31.55, "lon": 74.34, "zoom": 12, "map_type": "standard",
 "pins": [
  {"lat": 31.55, "lon": 74.34, "label": "A very long favourite place label that must ellipsise inside the panel row"},
  {"lat": 31.56, "lon": 74.35, "label": "Second seeded place with an equally long descriptive label for the row"},
  {"lat": 31.54, "lon": 74.33, "label": "31.5400, 74.3300"}],
 "favourites": []}
EOF

fail() {
    echo "V196_FAIL: $1"
    tail -30 "$TMPDIR/session.log" 2>/dev/null || true
    tail -30 "$TMPDIR/maps.log" 2>/dev/null || true
    exit 1
}
kill_pid() { [ -n "${1:-}" ] && kill "$1" 2>/dev/null || true; }
APP_PID=""
stop_app() { kill_pid "$APP_PID"; APP_PID=""; sleep 1; }
cleanup() {
    stop_app
    if [ -n "${SES_PID:-}" ]; then
        for c in $(pgrep -P "$SES_PID" 2>/dev/null || true); do kill_pid "$c"; done
        kill_pid "$SES_PID"
    fi
    sleep 1
    kill_pid "${_XV:-}"; kill_pid "${DBUS_PID:-}"
    if [ -z "${V196_KEEP:-}" ]; then
        rm -rf "$LOCKDIR" "$HOME" "$TMPDIR" 2>/dev/null || true
    else
        echo "V196_KEEP tmp=$TMPDIR home=$HOME"
        rm -rf "$LOCKDIR" 2>/dev/null || true
    fi
}
trap cleanup EXIT

Xvfb $DISP -screen 0 1280x720x24 >/dev/null 2>&1 &
_XV=$!; sleep 1; export DISPLAY=$DISP
eval "$(dbus-daemon --session --fork --print-address=1 --print-pid=1 | awk 'NR==1{print "DBUS_SESSION_BUS_ADDRESS="$1} NR==2{print "DBUS_PID="$1}')"
export DBUS_SESSION_BUS_ADDRESS

start_session() { # $1 mode
    printf 'mode = "%s"\n' "$1" > "$CFG/theme.toml"
    : > "$TMPDIR/session.log"
    markhor-session >"$TMPDIR/session.log" 2>&1 &
    SES_PID=$!
    i=0
    while [ $i -lt 60 ]; do
        grep -q "SESSION_STARTED" "$TMPDIR/session.log" 2>/dev/null && break
        sleep 0.5; i=$((i + 1))
    done
    grep -q "SESSION_STARTED" "$TMPDIR/session.log" || fail "session did not start ($1)"
    sleep 2
}
stop_session() {
    if [ -n "${SES_PID:-}" ]; then
        for c in $(pgrep -P "$SES_PID" 2>/dev/null || true); do kill_pid "$c"; done
        kill_pid "$SES_PID"; SES_PID=""
    fi
    sleep 1
}
win_xy() {
    WID=$(xdotool search --class Markhor-maps | head -1)
    [ -n "$WID" ] || WID=$(xdotool search --class markhor-maps | head -1)
    [ -n "$WID" ] || fail "maps window not found"
    WX=$(xwininfo -id "$WID" | awk '/Absolute upper-left X/ {print $4}')
    WY=$(xwininfo -id "$WID" | awk '/Absolute upper-left Y/ {print $4}')
    WW=$(xwininfo -id "$WID" | awk '/Width:/ {print $2}')
    WH=$(xwininfo -id "$WID" | awk '/Height:/ {print $2}')
}
shot() { sh scripts/ov-capture.sh "$OUT/$1" 1280 720 || fail "capture $1"; [ -s "$OUT/$1" ] || fail "capture $1 empty"; }
wait_log() {
    i=0
    while [ $i -lt 60 ]; do
        grep -q "$2" "$1" 2>/dev/null && return 0
        sleep 0.5; i=$((i + 1))
    done
    fail "$3"
}
click_rel() { xdotool mousemove $(($WX + $1)) $(($WY + $2)) click 1; sleep "${3:-1}"; }
start_maps() { # $1 geometry
    : > "$TMPDIR/maps.log"
    MARKHOR_MAPS_GEOMETRY=$1 markhor-maps >"$TMPDIR/maps.log" 2>&1 &
    APP_PID=$!
    wait_log "$TMPDIR/maps.log" "MAPS_READY" "maps did not start"
    wait_log "$TMPDIR/maps.log" "MAPS_GEOM " "geometry did not paint"
    sleep 3
    win_xy
}
resize_maps() { # $1 width
    xdotool windowsize "$WID" "$1" 640
    sleep 2
    win_xy
}

# Machine-check the last MAPS_GEOM line:
# exact = 980 wide default geometry;
# bounded = narrow 480, every row/panel/
# card inside the window, no toolbar
# overlap (search ends clear of zoom).
check_geom() { # $1 tag $2 mode
    python3 - "$TMPDIR/maps.log" "$1" "$2" <<'PYEOF' || fail "geom ($1)"
import re, sys
rows = []
for l in open(sys.argv[1], errors="replace"):
    if l.startswith("MAPS_GEOM "):
        rows.append(dict(re.findall(r"(\w+)=(-?\d+)", l)))
assert rows, "no MAPS_GEOM line"
m = {k: int(v) for k, v in rows[-1].items()}
win = m["win_w"]
assert m["field_x"] >= 0 and m["field_w"] >= 0, m
assert m["search_x"] + m["search_w"] <= m["zoomout_x"], m
assert m["clear_right"] <= win, m
assert m["actions_right"] <= win, m
assert m["pill_right"] <= win, m
assert 12 + m["panel_w"] <= win, m
assert 12 + m["panel_steps_w"] <= win, m
assert m["card_w"] <= win, m
mode = sys.argv[3]
if mode == "exact":
    assert win == 980, m
    assert (m["field_x"], m["field_w"]) == (12, 300), m
    assert (m["search_x"], m["search_w"]) == (320, 84), m
    assert m["clear_right"] == 968, m
    assert m["actions_right"] == 792, m
    assert m["pill_right"] == 800, m
    assert (m["panel_w"], m["panel_steps_w"]) == (300, 410), m
    assert m["card_w"] == 440, m
elif mode == "bounded":
    assert win == 480, m
    assert m["clear_right"] == 468, m
    assert m["actions_right"] == 468, m
    assert m["pill_right"] == 472, m
    assert (m["panel_w"], m["panel_steps_w"]) == (300, 410), m
    assert m["card_w"] == 432, m
else:
    raise AssertionError(mode)
print("GUI_MAPS_GEOM_OK %s mode=%s win_w=%d field=%d/%d search=%d/%d clear_right=%d actions_right=%d pill_right=%d panel=%d/%d card_w=%d"
      % (sys.argv[2], mode, win, m["field_x"], m["field_w"],
         m["search_x"], m["search_w"], m["clear_right"],
         m["actions_right"], m["pill_right"],
         m["panel_w"], m["panel_steps_w"], m["card_w"]))
PYEOF
}

# Light, default text, 980 exact; real
# resize to narrow 480 bounded.
rm -f "$CFG/metrics.toml"
start_session light
start_maps 150,40,980,640
shot maps-light.png
check_geom maps-light exact
resize_maps 480
shot maps-light-narrow.png
check_geom maps-light-narrow bounded
stop_app
stop_session

# Light, font_size 17, 980 exact; resize to
# narrow 480, real Places click (panel with
# long-label rows), search field typed, My
# Location click (honest status).
printf 'font_size = 17.0\n' > "$CFG/metrics.toml"
start_session light
start_maps 150,40,980,640
shot maps-light-large.png
check_geom maps-light-large exact
resize_maps 480
click_rel 118 74 1
shot maps-light-large-narrow-places.png
check_geom maps-light-large-narrow-places bounded
click_rel 80 26 1
xdotool type --delay 5 "Lahore old city"
sleep 1
click_rel 353 74 1
wait_log "$TMPDIR/maps.log" "MAPS_LOCATION" "my location click failed"
shot maps-light-large-narrow-clicks.png
check_geom maps-light-large-narrow-clicks bounded
echo "GUI_MAPS_CLICKS_OK"
stop_app
stop_session

# Dark, font_size 17, narrow 480 bounded,
# then real resize to 980 exact.
start_session dark
start_maps 150,40,480,640
shot maps-dark-large-narrow.png
check_geom maps-dark-large-narrow bounded
resize_maps 980
shot maps-dark-large.png
check_geom maps-dark-large exact
stop_app
stop_session

# Dark, default text, 980 exact.
rm -f "$CFG/metrics.toml"
start_session dark
start_maps 150,40,980,640
shot maps-dark.png
check_geom maps-dark exact
stop_app
stop_session

python3 - <<'PYEOF' || fail "screenshots missing/identical"
import glob, hashlib
files = sorted(glob.glob("docs/screenshots/v0.0.196/*.png"))
assert len(files) == 8, files
hashes = {hashlib.md5(open(f, "rb").read()).hexdigest() for f in files}
assert len(hashes) == 8, "duplicate screenshots"
print("V196_SHOTS_OK", len(files))
PYEOF
python3 scripts/audit-broken-spaces.py "$OUT" || fail "broken spaces audit"
echo "V196_PROOF_OK"
