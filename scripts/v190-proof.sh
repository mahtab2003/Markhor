#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# v190-proof.sh — v0.0.190 proof. The Podcasts
# library empty states used the fixed 600 px
# box centred at (sw+w)/2 and the Discover
# states the same box centred at (ex+w)/2, so
# the families disagreed about the pane centre
# by 14 px at the default 920 width (585 vs
# 599) and at narrow 700 both clipped over the
# sidebar and past the window edge (library
# box 185..785, Discover 189..789, against the
# 278..684 episodes pane). Now every box is
# pane-bounded (podcasts_empty_max_width) and
# centred on the one episodes pane, measured
# controls are bounded inside their pane, and
# neighbour widths clamp at 0.
#
# Deterministic gate: GUI under Xvfb 1280x720,
# seeded scratch HOME (no subscriptions, then
# one unreachable 127.0.0.1:9 feed for the real
# Couldn't Load Feed state), light+dark,
# default + font_size 17, Podcasts 920 wide +
# real resize to narrow 700, real clicks on
# Discover / the directory field / the feed
# row / Refresh / the episode search field /
# Speed. PODCASTS_EMPTY geometry is
# machine-checked at every capture. Captures
# docs/screenshots/v0.0.190/. PID-scoped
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
OUT=docs/screenshots/v0.0.190
mkdir -p "$OUT"; rm -f "$OUT"/*.png "$OUT"/exclusions.json
. "$(dirname "$0")/proof-common.sh"
export HOME="$PWD/target/v190-home-$RUN_ID"
export TMPDIR="$PWD/target/v190-tmp-$RUN_ID"
rm -rf "$HOME" "$TMPDIR"
mkdir -p "$HOME/.config/markhor" "$HOME/.cache/markhor" "$HOME/Desktop" \
  "$HOME/Documents" "$HOME/Downloads" "$HOME/Pictures" "$HOME/Music" \
  "$HOME/.local/share/markhor" "$HOME/.local/share/applications" \
  "$TMPDIR"
printf 'comp_mode = "on"\n' > "$HOME/.config/markhor/wm.toml"
printf 'dnd = true\n' > "$HOME/.config/markhor/notify.toml"
export XDG_RUNTIME_DIR="$TMPDIR/run"; mkdir -p "$XDG_RUNTIME_DIR"; chmod 700 "$XDG_RUNTIME_DIR"
export SDL_AUDIODRIVER=dummy
CFG="$HOME/.config/markhor"

fail() {
    echo "V190_FAIL: $1"
    tail -30 "$TMPDIR/session.log" 2>/dev/null || true
    tail -30 "$TMPDIR/podcasts.log" 2>/dev/null || true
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
    if [ -z "${V190_KEEP:-}" ]; then
        rm -rf "$LOCKDIR" "$HOME" "$TMPDIR" 2>/dev/null || true
    else
        echo "V190_KEEP tmp=$TMPDIR home=$HOME"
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
    WID=$(xdotool search --class markhor-podcasts | head -1)
    [ -n "$WID" ] || fail "podcasts window not found"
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
start_podcasts() { # $1 geometry
    : > "$TMPDIR/podcasts.log"
    MARKHOR_PODCASTS_GEOMETRY=$1 markhor-podcasts >"$TMPDIR/podcasts.log" 2>&1 &
    APP_PID=$!
    wait_log "$TMPDIR/podcasts.log" "PODCASTS_READY" "podcasts did not start"
    wait_log "$TMPDIR/podcasts.log" "PODCASTS_EMPTY " "empty state did not paint"
    sleep 1
    win_xy
}
resize_podcasts() { # $1 width
    xdotool windowsize "$WID" "$1" 600
    sleep 1.5
    win_xy
}

# Machine-check the last PODCASTS_EMPTY line:
# box capped at podcasts_empty_max_width
# (600), centred on the pane, inside it;
# header row and player group inside the
# window, title clear of the group.
# exact = default 920 (600 box, cx 591);
# bounded = narrow 700 (406 box, cx 481).
check_empty() { # $1 tag $2 mode $3 window width
    python3 - "$TMPDIR/podcasts.log" "$1" "$2" "$3" <<'PYEOF' || fail "empty ($1)"
import re, sys
rows = []
for l in open(sys.argv[1], errors="replace"):
    if l.startswith("PODCASTS_EMPTY "):
        rows.append(dict(re.findall(r"(\w+)=(-?\w+)", l)))
assert rows, "no PODCASTS_EMPTY line"
m = rows[-1]
ex, pw, cx, w = (int(m[k]) for k in ("ex", "pw", "cx", "w"))
win = int(sys.argv[4])
assert w == min(600, pw), m
assert cx == ex + pw // 2, m
assert cx - w // 2 >= ex and cx + w // 2 <= ex + pw, m
assert ex + pw == win - 16, m
sx, swd = int(m["search_x"]), int(m["search_w"])
rx, rw = int(m["refresh_x"]), int(m["refresh_w"])
assert sx >= ex and sx + swd + 10 == rx and rx + rw == win - 14, m
assert rw >= 122 and int(m["title_max"]) == max(0, sx - 8 - ex), m
vx, vw = int(m["vol_x"]), int(m["vol_w"])
assert vx >= 24 and vw == 120, m
assert 24 + int(m["player_title_max"]) <= vx - 4, m
mode = sys.argv[3]
if mode == "exact":
    assert (ex, pw, cx, w) == (278, 626, 591, 600), m
    assert (sx, swd, rx, rw) == (564, 210, 784, 122), m
elif mode == "bounded":
    assert (ex, pw, cx, w) == (278, 406, 481, 406), m
    assert (sx, swd, rx, rw) == (344, 210, 564, 122), m
else:
    raise AssertionError(mode)
print("GUI_PODCASTS_EMPTY_OK %s mode=%s ex=%d pw=%d cx=%d w=%d search=%d+%d refresh=%d+%d vol_x=%d"
      % (sys.argv[2], mode, ex, pw, cx, w, sx, swd, rx, rw, vx))
PYEOF
}

# Podcasts, light, default text, 920 wide, no
# subscriptions: exact 600 box centred on the
# pane.
rm -f "$CFG/metrics.toml"
start_session light
start_podcasts 180,60,920,600
shot podcasts-light.png
check_empty podcasts-light exact 920
stop_app

# Light, font_size 17, 920 wide: exact box;
# real resize to narrow 700: pane-bounded.
printf 'font_size = 17.0\n' > "$CFG/metrics.toml"
start_podcasts 180,60,920,600
check_empty podcasts-light-large exact 920
resize_podcasts 700
shot podcasts-light-large-narrow.png
check_empty podcasts-light-large-narrow bounded 700
# Real click on Discover (sidebar row centre
# 125,26): Find Podcasts bounded; real click
# into the directory field (278..~580, y 52)
# and type a term (not submitted, no network).
click_rel 125 26 1
wait_log "$TMPDIR/podcasts.log" "PODCASTS_DISCOVER" "discover did not open"
click_rel 400 67 1
xdotool type --delay 5 "history"
sleep 1
shot podcasts-light-large-narrow-discover.png
check_empty podcasts-light-large-narrow-discover bounded 700
stop_app

# Seed one unreachable feed, restart at narrow
# 700 / font_size 17: the first feed is
# auto-selected and its real fetch fails
# honestly (Couldn't Load Feed bounded); real
# click on the feed row re-runs it.
printf '%s\n' '{"feeds":[{"title":"Offline Test Feed","url":"http://127.0.0.1:9/feed.xml"}],"progress":{},"speed":1.0,"volume":80,"downloads":{},"played":[]}' \
  > "$HOME/.local/share/markhor/podcasts.json"
start_podcasts 290,60,700,600
shot podcasts-light-large-narrow-seeded.png
check_empty podcasts-light-large-narrow-seeded bounded 700
click_rel 125 64 1
wait_log "$TMPDIR/podcasts.log" "PODCASTS_FEED_ERROR" "feed error state not reached"
sleep 1
shot podcasts-light-large-narrow-error.png
check_empty podcasts-light-large-narrow-error bounded 700
# Real click on Refresh (564..686, y 13..39):
# the fetch re-runs and fails again; real
# click into the episode search field
# (344..554) and type; real click on Speed
# (parsed from the geometry log) cycles it.
ERR_BEFORE=$(grep -c "PODCASTS_FEED_ERROR" "$TMPDIR/podcasts.log")
click_rel 625 26 1
wait_log "$TMPDIR/podcasts.log" "PODCASTS_REFRESH_START" "refresh did not fire"
i=0
while [ $i -lt 60 ]; do
    [ "$(grep -c "PODCASTS_FEED_ERROR" "$TMPDIR/podcasts.log")" -gt "$ERR_BEFORE" ] && break
    sleep 0.5; i=$((i + 1))
done
[ "$(grep -c "PODCASTS_FEED_ERROR" "$TMPDIR/podcasts.log")" -gt "$ERR_BEFORE" ] \
  || fail "refresh fetch did not fail again"
click_rel 449 27 1
xdotool type --delay 5 "test"
sleep 1
SPEED_XY=$(python3 - "$TMPDIR/podcasts.log" <<'PYEOF'
import re, sys
m = None
for l in open(sys.argv[1], errors="replace"):
    if l.startswith("PODCASTS_EMPTY "):
        m = dict(re.findall(r"(\w+)=(-?\w+)", l))
print(int(m["speed_x"]) + int(m["speed_w"]) // 2)
PYEOF
)
click_rel "$SPEED_XY" $((WH - 64 + 23)) 1
wait_log "$TMPDIR/podcasts.log" "PODCASTS_SPEED" "speed button did not fire"
shot podcasts-light-large-narrow-refresh.png
check_empty podcasts-light-large-narrow-refresh bounded 700
# Real click on Unsubscribe (sidebar row,
# centre parsed from the geometry log): the
# last subscription goes and the bounded No
# Subscriptions Yet state shows.
UNSUB_X=$(python3 - "$TMPDIR/podcasts.log" <<'PYEOF'
import re, sys
m = None
for l in open(sys.argv[1], errors="replace"):
    if l.startswith("PODCASTS_EMPTY "):
        m = dict(re.findall(r"(\w+)=(-?\w+)", l))
add_w = int(m["add_w"])
print(12 + add_w + 8 + (226 - add_w - 8) // 2)
PYEOF
)
click_rel "$UNSUB_X" $((WH - 104 + 13)) 1
shot podcasts-light-large-narrow-nosubs.png
check_empty podcasts-light-large-narrow-nosubs bounded 700
echo "GUI_PODCASTS_CLICKS_OK"
stop_app
stop_session

# Dark, font_size 17, narrow 700: bounded
# Couldn't Load Feed (seed restored; the
# Unsubscribe click above removed it).
printf '%s\n' '{"feeds":[{"title":"Offline Test Feed","url":"http://127.0.0.1:9/feed.xml"}],"progress":{},"speed":1.0,"volume":80,"downloads":{},"played":[]}' \
  > "$HOME/.local/share/markhor/podcasts.json"
start_session dark
start_podcasts 290,60,700,600
shot podcasts-dark-large-narrow.png
check_empty podcasts-dark-large-narrow bounded 700
stop_app
rm -f "$CFG/metrics.toml"
stop_session

# Dark, default text, 920 wide: exact 600 box.
start_session dark
start_podcasts 180,60,920,600
shot podcasts-dark.png
check_empty podcasts-dark exact 920
stop_app
stop_session

python3 - <<'PYEOF' || fail "screenshots missing/identical"
import glob, hashlib
files = sorted(glob.glob("docs/screenshots/v0.0.190/*.png"))
assert len(files) == 9, files
hashes = {hashlib.md5(open(f, "rb").read()).hexdigest() for f in files}
assert len(hashes) == 9, "duplicate screenshots"
print("V190_SHOTS_OK", len(files))
PYEOF
python3 scripts/audit-broken-spaces.py "$OUT" || fail "broken spaces audit"
echo "V190_PROOF_OK"
