#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# v075-proof.sh — v0.0.75 proof: Podcasts sidebar
# subscription-list scrollbar.
#
# Audit: the sidebar offset (scroll_sub) was wheel-only
# (ButtonPress detail 4/5, +-3 rows, clamped only at the
# top — wheeling down ran past the end into a blank
# sidebar) with no painted thumb, no thumb drag and no
# track click, exactly the episode list's pre-v0.0.74
# state. v0.0.75 paints the thumb (scrollbar_visibility
# token), shared appkit scrollbar math in row units, one
# sub_scrollbar geometry helper for paint + hit-test,
# press-on-thumb drag (grab offset preserved, no jump),
# track click pages/jumps per scrollbar_click checked
# before subscription row hits, wheel clamped at both
# ends. Discover results remain wheel-only (different
# row geometry, named in STATUS.md).
#
# Deterministic gate: GUI under Xvfb, fixture store of
# 25 subscriptions (first a real file:// feed, the rest
# seeded titles), 920x600 window, sidebar 250 (token),
# rows from y=48 at 46 px pitch, 9 visible, max offset
# 16 rows, track x=240..246 y=44 h=410, thumb h=147,
# xdotool real press-move-release drags: drag to half,
# plain thumb click (no jump), motion after release (no
# scroll), track clicks page back and on, wheel clamps
# at both ends. Dark run repeats the drag. Captures
# docs/screenshots/v0.0.75/ (light + dark). PID-scoped
# cleanup.
set -e
cd "$(dirname "$0")/.."
export PATH="$HOME/.cargo/bin:$PWD/target/apt-tools/root/usr/bin:$PATH"
export CARGO_BUILD_JOBS=2 LIBRARY_PATH="$PWD/tools/lib"
export TMPDIR="$PWD/target/tmp-build"; mkdir -p "$TMPDIR"
cargo build 2>/dev/null
cargo build --examples 2>/dev/null
export PATH="$PWD/target/debug:$PATH"
OUT=docs/screenshots/v0.0.75
mkdir -p "$OUT"; rm -f "$OUT"/*.png "$OUT"/exclusions.json
. "$(dirname "$0")/proof-common.sh"
export HOME="$PWD/target/v075-home-$RUN_ID"
export TMPDIR="$PWD/target/v075-tmp-$RUN_ID"
rm -rf "$HOME" "$TMPDIR"
mkdir -p "$HOME/.config/markhor" "$HOME/Desktop" "$HOME/Documents" \
  "$HOME/Downloads" "$HOME/Pictures" "$HOME/Music" \
  "$HOME/.local/share/markhor" "$TMPDIR"
printf 'comp_mode = "on"\n' > "$HOME/.config/markhor/wm.toml"
export XDG_RUNTIME_DIR="$TMPDIR/run"; mkdir -p "$XDG_RUNTIME_DIR"; chmod 700 "$XDG_RUNTIME_DIR"
export SDL_AUDIODRIVER=dummy
# Fixture: 25 subscriptions; the first is a real
# file:// feed with 3 episodes, the rest seeded titles
# (only the selected feed is fetched).
python3 - <<'PYEOF2'
import json, os
tmp = os.environ["TMPDIR"]
items = "".join(
    "<item><title>Episode %02d</title>"
    "<pubDate>Sat, 12 Dec 2026 00:00:00 GMT</pubDate>"
    "<itunes:duration>30:00</itunes:duration>"
    '<enclosure url="%s/ep%02d.mp3" type="audio/mpeg"/></item>'
    % (i, tmp, i) for i in range(1, 4))
feed = ('<?xml version="1.0" encoding="UTF-8"?>'
        '<rss version="2.0" '
        'xmlns:itunes="http://www.itunes.com/dtds/podcast-1.0.dtd">'
        '<channel><title>Cast 01</title>' + items +
        '</channel></rss>')
with open(os.path.join(tmp, "feed.xml"), "w") as f:
    f.write(feed)
feeds = [{"title": "Cast 01", "url": "file://" + tmp + "/feed.xml"}]
feeds += [{"title": "Cast %02d" % i,
           "url": "file://" + tmp + "/feed%02d.xml" % i}
          for i in range(2, 26)]
path = os.path.join(os.environ["HOME"],
                    ".local/share/markhor/podcasts.json")
with open(path, "w") as f:
    json.dump({"feeds": feeds,
               "progress": {}, "speed": 1.0, "volume": 80,
               "downloads": {}, "played": []}, f)
PYEOF2
fail() {
    echo "V075_FAIL: $1"
    tail -20 "$TMPDIR/session.log" 2>/dev/null || true
    tail -30 "$TMPDIR/podcasts.log" 2>/dev/null || true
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
    kill_pid "${_XV:-}"; kill_pid "${DBUS_PID:-}"
    if [ -z "${V075_KEEP:-}" ]; then
        rm -rf "$LOCKDIR" "$HOME" "$TMPDIR" 2>/dev/null || true
    else
        echo "V075_KEEP tmp=$TMPDIR home=$HOME"
        rm -rf "$LOCKDIR" 2>/dev/null || true
    fi
}
trap cleanup EXIT

Xvfb $DISP -screen 0 1280x800x24 >/dev/null 2>&1 &
_XV=$!; sleep 1; export DISPLAY=$DISP
eval "$(dbus-daemon --session --fork --print-address=1 --print-pid=1 | awk 'NR==1{print "DBUS_SESSION_BUS_ADDRESS="$1} NR==2{print "DBUS_PID="$1}')"
export DBUS_SESSION_BUS_ADDRESS

start_podcasts() {
    : > "$TMPDIR/podcasts.log"
    MARKHOR_PODCASTS_GEOMETRY=110,60,920,600 markhor-podcasts >"$TMPDIR/podcasts.log" 2>&1 &
    POD_PID=$!
    sleep 3
    grep -q "PODCASTS_READY feeds=25" "$TMPDIR/podcasts.log" \
      || fail "podcasts did not start with fixture"
    PWID=$(xdotool search --class Markhor-podcasts | head -1)
    [ -n "$PWID" ] || PWID=$(xdotool search --class markhor-podcasts | head -1)
    [ -n "$PWID" ] || PWID=$(xdotool search --name Podcasts | head -1)
    [ -n "$PWID" ] || fail "podcasts window not found"
    WX=$(xwininfo -id "$PWID" | awk '/Absolute upper-left X/ {print $4}')
    WY=$(xwininfo -id "$PWID" | awk '/Absolute upper-left Y/ {print $4}')
    echo "PODCASTS_WINDOW x=$WX y=$WY"
}
# Client coords (920x600): sidebar scrollbar track
# x=240..246 (centre 243), track y=44 h=410; 25 subs,
# 9 visible, max offset 16, thumb h=147, centre y=117 at
# offset 0; half travel (+131) ends y=248 at offset 8.
click_rel() { xdotool mousemove $(($WX + $1)) $(($WY + $2)) click 1; sleep "${3:-1}"; }
drag_y() {
    xdotool mousemove $(($WX + 243)) $(($WY + $1)) mousedown 1; sleep 0.5
    shift
    for _y in "$@"; do
        xdotool mousemove $(($WX + 243)) $(($WY + _y)); sleep 0.4
    done
}
release_y() { xdotool mousemove $(($WX + 243)) $(($WY + $1)) mouseup 1; sleep "${2:-1}"; }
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
    start_podcasts
}

run_light() {
    start_session light

    # --- Drag thumb to ~half. ---
    drag_y 117 161 204 248
    sleep 0.4
    grep -q "PODCASTS_SUB_SB_DRAG_BEGIN offset=0 max=16 " "$TMPDIR/podcasts.log" \
      || fail "drag begin at 0 (no jump on grab)"
    STEPS=$(grep -c "^PODCASTS_SUB_SB_DRAG offset=" "$TMPDIR/podcasts.log")
    [ "$STEPS" -ge 2 ] || fail "drag steps ($STEPS)"
    MID=$(last_offset "$TMPDIR/podcasts.log" "^PODCASTS_SUB_SB_DRAG offset=")
    [ "$MID" -ge 7 ] && [ "$MID" -le 8 ] || fail "half offset ($MID of 16)"
    sh scripts/ov-capture.sh "$OUT/light-podcasts-dragging.png" || fail "capture dragging"
    release_y 248 1
    grep -q "^PODCASTS_SUB_SB_DRAG_END offset=$MID max=16" "$TMPDIR/podcasts.log" \
      || fail "drag end at $MID"
    echo "GUI_PODCASTS_SUB_SB_DRAG_OK steps=$STEPS offset=$MID max=16"

    # --- Plain click on the thumb: no jump. Motion after
    # release: no scroll (drag really ended). ---
    click_rel 243 248 1
    ENDS=$(grep -c "^PODCASTS_SUB_SB_DRAG_END offset=$MID " "$TMPDIR/podcasts.log")
    [ "$ENDS" -eq 2 ] || fail "plain click no jump (ends=$ENDS)"
    BEFORE=$(grep -c "^PODCASTS_SUB_SB_DRAG offset=" "$TMPDIR/podcasts.log")
    xdotool mousemove $(($WX + 243)) $(($WY + 150)); sleep 0.6
    xdotool mousemove $(($WX + 500)) $(($WY + 200)); sleep 0.6
    AFTER=$(grep -c "^PODCASTS_SUB_SB_DRAG offset=" "$TMPDIR/podcasts.log")
    [ "$BEFORE" = "$AFTER" ] || fail "scroll after release ($BEFORE -> $AFTER)"
    echo "GUI_PODCASTS_SUB_SB_CLICK_OK no-jump release-ends-drag"

    # --- Track click above the thumb: page back one
    # viewport of rows. Then below: page on again. ---
    click_rel 243 54 1
    TARGET=$(last_offset "$TMPDIR/podcasts.log" "^PODCASTS_SUB_SB_TRACK offset=")
    [ -n "$TARGET" ] && [ "$TARGET" -lt "$MID" ] || fail "track page back ($MID -> $TARGET)"
    sh scripts/ov-capture.sh "$OUT/light-podcasts-paged-back.png" || fail "capture paged back"
    echo "GUI_PODCASTS_SUB_SB_TRACK_OK page-back $MID->$TARGET"
    click_rel 243 444 1
    TARGET2=$(last_offset "$TMPDIR/podcasts.log" "^PODCASTS_SUB_SB_TRACK offset=")
    [ -n "$TARGET2" ] && [ "$TARGET2" -gt "$TARGET" ] || fail "track page on ($TARGET -> $TARGET2)"
    echo "GUI_PODCASTS_SUB_SB_TRACK_OK page-on $TARGET->$TARGET2"

    # --- Wheel clamps at both ends (was clamped only at
    # the top, offset ran past the end). ---
    xdotool mousemove $(($WX + 120)) $(($WY + 300))
    i=0; while [ "$i" -lt 10 ]; do xdotool click 5; sleep 0.15; i=$((i + 1)); done
    sleep 0.5
    WEND=$(last_offset "$TMPDIR/podcasts.log" "^PODCASTS_SUB_SCROLL offset=")
    [ "$WEND" = "16" ] || fail "wheel clamps at end (offset=$WEND)"
    OVER=$(grep "^PODCASTS_SUB_SCROLL offset=" "$TMPDIR/podcasts.log" \
      | sed -n 's/.*offset=\([0-9]*\).*/\1/p' | sort -n | tail -1)
    [ "$OVER" -le 16 ] || fail "wheel offset past end ($OVER)"
    i=0; while [ "$i" -lt 10 ]; do xdotool click 4; sleep 0.15; i=$((i + 1)); done
    sleep 0.5
    WTOP=$(last_offset "$TMPDIR/podcasts.log" "^PODCASTS_SUB_SCROLL offset=")
    [ "$WTOP" = "0" ] || fail "wheel clamps at top (offset=$WTOP)"
    echo "GUI_PODCASTS_SUB_SB_WHEEL_CLAMP_OK end=16 top=0"

    kill_pid "$POD_PID"; POD_PID=""; sleep 0.5
    stop_session
}
run_light

run_dark() {
    start_session dark
    drag_y 117 182 248
    sleep 0.4
    grep -q "PODCASTS_SUB_SB_DRAG_BEGIN offset=0 max=16 " "$TMPDIR/podcasts.log" \
      || fail "drag begin (dark)"
    MID=$(last_offset "$TMPDIR/podcasts.log" "^PODCASTS_SUB_SB_DRAG offset=")
    [ "$MID" -ge 7 ] && [ "$MID" -le 8 ] || fail "half offset dark ($MID of 16)"
    sh scripts/ov-capture.sh "$OUT/dark-podcasts-dragging.png" || fail "capture dragging (dark)"
    release_y 248 1
    grep -q "^PODCASTS_SUB_SB_DRAG_END offset=$MID max=16" "$TMPDIR/podcasts.log" \
      || fail "drag end (dark)"
    echo "GUI_PODCASTS_SUB_SB_DRAG_OK dark offset=$MID max=16"
    kill_pid "$POD_PID"; POD_PID=""; sleep 0.5
    stop_session
}
run_dark

python3 - <<'PYEOF' || fail "screenshots missing/identical"
import glob, hashlib
files = sorted(glob.glob("docs/screenshots/v0.0.75/*.png"))
assert len(files) == 3, files
hashes = {hashlib.md5(open(f, "rb").read()).hexdigest() for f in files}
assert len(hashes) == 3, "duplicate screenshots"
print("V075_SHOTS_OK", len(files))
PYEOF
python3 scripts/audit-broken-spaces.py "$OUT" || fail "broken spaces audit"
echo "V075_PROOF_OK"
