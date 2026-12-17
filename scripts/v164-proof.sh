#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# v164-proof.sh — v0.0.164 proof. (1) Reminders Add
# button under the Dock at default size on a 720p
# screen: WM clamped the frame but not the client
# (620 px client in a 572 px frame interior, Add at
# 636..662 vs Dock top 640), and the app default
# geometry ignored the work area. Now the WM applies
# the clamped size to the client at manage time and
# Reminders caps its token-driven default geometry
# to the work area (panel/titlebar/Dock-band tokens
# + dock.toml icon/autohide). (2) Podcasts first
# paint blocked ~15 s on a synchronous curl inside
# draw(); fetches now run on worker threads, the
# shell paints immediately with an honest loading
# state, real episodes land via poll_fetch().
#
# Deterministic gate: GUI under Xvfb 1280x720 (the
# defect height) + a 1280x800 neighbour run, seeded
# scratch HOME, a local HTTP feed server that delays
# 6 s so loading vs loaded is measurable; geometry
# from REMINDERS_LINES + xwininfo, timings from
# launch->READY and PODCASTS_FIRST_PAINT; light+dark
# captures docs/screenshots/v0.0.164/. PID-scoped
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
OUT=docs/screenshots/v0.0.164
mkdir -p "$OUT"; rm -f "$OUT"/*.png "$OUT"/exclusions.json
. "$(dirname "$0")/proof-common.sh"
export HOME="$PWD/target/v164-home-$RUN_ID"
export TMPDIR="$PWD/target/v164-tmp-$RUN_ID"
rm -rf "$HOME" "$TMPDIR"
mkdir -p "$HOME/.config/markhor" "$HOME/.cache/markhor" "$HOME/Desktop" \
  "$HOME/Documents" "$HOME/Downloads" "$HOME/Pictures" "$HOME/Music" \
  "$HOME/.local/share/markhor" "$HOME/.local/share/applications" "$TMPDIR"
printf 'comp_mode = "on"\n' > "$HOME/.config/markhor/wm.toml"
printf 'dnd = true\n' > "$HOME/.config/markhor/notify.toml"
export XDG_RUNTIME_DIR="$TMPDIR/run"; mkdir -p "$XDG_RUNTIME_DIR"; chmod 700 "$XDG_RUNTIME_DIR"
export SDL_AUDIODRIVER=dummy
CFG="$HOME/.config/markhor"

fail() {
    echo "V164_FAIL: $1"
    tail -20 "$TMPDIR/session.log" 2>/dev/null || true
    tail -20 "$TMPDIR/reminders.log" 2>/dev/null || true
    tail -20 "$TMPDIR/podcasts.log" 2>/dev/null || true
    exit 1
}
kill_pid() { [ -n "${1:-}" ] && kill "$1" 2>/dev/null || true; }
APP_PID=""
stop_app() { kill_pid "$APP_PID"; APP_PID=""; sleep 1; }
cleanup() {
    stop_app
    kill_pid "${FEED_PID:-}"
    if [ -n "${SES_PID:-}" ]; then
        for c in $(pgrep -P "$SES_PID" 2>/dev/null || true); do kill_pid "$c"; done
        kill_pid "$SES_PID"
    fi
    sleep 1
    kill_pid "${_XV:-}"; kill_pid "${_XV2:-}"; kill_pid "${DBUS_PID:-}"
    if [ -z "${V164_KEEP:-}" ]; then
        rm -rf "$LOCKDIR" "$HOME" "$TMPDIR" 2>/dev/null || true
    else
        echo "V164_KEEP tmp=$TMPDIR home=$HOME"
        rm -rf "$LOCKDIR" 2>/dev/null || true
    fi
}
trap cleanup EXIT

# Slow real feed: local HTTP server, 6 s delay, real
# RSS with 3 episodes. The delay is what makes the
# old synchronous first paint measurable.
python3 - "$TMPDIR/feed-port" <<'PYEOF' &
import sys, time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
RSS = """<?xml version="1.0" encoding="UTF-8"?>
<rss version="2.0"><channel><title>Proof Cast</title>
<item><title>Episode One - Slow Feed, Fast Paint</title>
<enclosure url="http://127.0.0.1/ep1.mp3" type="audio/mpeg"/>
<pubDate>Mon, 14 Dec 2026 10:00:00 GMT</pubDate></item>
<item><title>Episode Two - Loading States</title>
<enclosure url="http://127.0.0.1/ep2.mp3" type="audio/mpeg"/>
<pubDate>Mon, 07 Dec 2026 10:00:00 GMT</pubDate></item>
<item><title>Episode Three - Dock Bands</title>
<enclosure url="http://127.0.0.1/ep3.mp3" type="audio/mpeg"/>
<pubDate>Mon, 30 Nov 2026 10:00:00 GMT</pubDate></item>
</channel></rss>"""
class H(BaseHTTPRequestHandler):
    def do_GET(self):
        time.sleep(6)
        body = RSS.encode()
        self.send_response(200)
        self.send_header("Content-Type", "application/rss+xml")
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)
    def log_message(self, *a):
        pass
srv = ThreadingHTTPServer(("127.0.0.1", 0), H)
open(sys.argv[1], "w").write(str(srv.server_address[1]))
srv.serve_forever()
PYEOF
FEED_PID=$!
i=0; while [ $i -lt 40 ] && [ ! -s "$TMPDIR/feed-port" ]; do sleep 0.25; i=$((i + 1)); done
[ -s "$TMPDIR/feed-port" ] || fail "feed server did not start"
FEED_URL="http://127.0.0.1:$(cat "$TMPDIR/feed-port")/feed.xml"
python3 - "$FEED_URL" <<'PYEOF' || fail "seed podcasts store"
import json, os, sys
home = os.environ["HOME"]
json.dump({"feeds": [{"title": "Proof Cast", "url": sys.argv[1]}],
           "progress": {}, "speed": 1.0, "volume": 80,
           "downloads": {}, "played": []},
          open(os.path.join(home, ".local/share/markhor/podcasts.json"), "w"))
print("V164_SEED_OK feed=%s delay_s=6" % sys.argv[1])
PYEOF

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
win_xy() { # $1 class $2 name-regex; sets WID WX WY WW WH
    WID=$(xdotool search --class "$1" | head -1)
    [ -n "$WID" ] || WID=$(xdotool search --name "$2" | head -1)
    [ -n "$WID" ] || fail "window $1 not found"
    WX=$(xwininfo -id "$WID" | awk '/Absolute upper-left X/ {print $4}')
    WY=$(xwininfo -id "$WID" | awk '/Absolute upper-left Y/ {print $4}')
    WW=$(xwininfo -id "$WID" | awk '/Width:/ {print $2}')
    WH=$(xwininfo -id "$WID" | awk '/Height:/ {print $2}')
}
click_rel() { xdotool mousemove $(($WX + $1)) $(($WY + $2)) click 1; sleep "${3:-1}"; }
shot720() { sh scripts/ov-capture.sh "$OUT/$1" 1280 720 || fail "capture $1"; [ -s "$OUT/$1" ] || fail "capture $1 empty"; }
wait_log() { # $1 file $2 pattern $3 tag $4 tries
    i=0
    while [ $i -lt "${4:-40}" ]; do
        grep -q "$2" "$1" 2>/dev/null && return 0
        sleep 0.5; i=$((i + 1))
    done
    fail "$3"
}
now_ms() { python3 -c 'import time; print(int(time.time() * 1000))'; }

# Dock top at default tokens on 720: 720-(48+16+10)-6.
DOCK_TOP=640

check_reminders() { # $1 tag $2 font_x10 $3 screen_h
    python3 - "$TMPDIR/reminders.log" "$1" "$2" "$3" "$WX" "$WY" "$WW" "$WH" <<'PYEOF' || fail "reminders geometry ($1)"
import re, sys
rows = []
for l in open(sys.argv[1], errors="replace"):
    if l.startswith("REMINDERS_LINES "):
        rows.append(dict((k, int(v)) for k, v in re.findall(r"(\w+)=(-?\d+)", l)))
rows = [r for r in rows if r.get("font_size_x10") == int(sys.argv[3])]
assert rows, "no REMINDERS_LINES font=%s" % sys.argv[3]
m = rows[-1]; tag = sys.argv[2]; screen_h = int(sys.argv[4])
wx, wy, ww, wh = (int(sys.argv[i]) for i in range(5, 9))
# Client size the app paints == size on screen.
assert (m["w"], m["h"]) == (ww, wh), (m, ww, wh)
assert m["bottom_gap"] == 14, m
dock_top = screen_h - (48 + 2 * 8 + 10) - 6
add_bottom_abs = wy + m["add_bottom"]
# Whole window and the Add button clear the Dock
# band with the spacing_md breathing room.
assert wy + wh <= dock_top - 12, (wy, wh, dock_top)
assert add_bottom_abs <= dock_top - 12, (add_bottom_abs, dock_top)
if screen_h == 720:
    # Work-area cap: 720-28-28-92 = 572, y=56.
    assert (wy, wh) == (56, 572), (wy, wh)
else:
    # Roomy neighbour: preferred geometry unchanged.
    assert (wx, wy, ww, wh) == (110, 70, 900, 620), (wx, wy, ww, wh)
print("GUI_REMINDERS_DOCK_OK %s win=%d,%d %dx%d add_bottom_abs=%d dock_top=%d clearance=%d"
      % (tag, wx, wy, ww, wh, add_bottom_abs, dock_top, dock_top - add_bottom_abs))
PYEOF
}

run_reminders() { # $1 shot $2 tag $3 font_x10 $4 screen_h $5 click-or--
    : > "$TMPDIR/reminders.log"
    markhor-reminders >"$TMPDIR/reminders.log" 2>&1 &
    APP_PID=$!
    wait_log "$TMPDIR/reminders.log" "REMINDERS_READY" "reminders did not start ($2)"
    sleep 1
    win_xy markhor-reminders "^Reminders$"
    check_reminders "$2" "$3" "$4"
    if [ "$4" = "720" ]; then shot720 "$1"; else
        sh scripts/ov-capture.sh "$OUT/$1" 1280 800 || fail "capture $1"
    fi
    if [ "$5" = "click" ]; then
        # Real Add click: title field, type, Add button
        # (painted rect from REMINDERS_LINES: x=px=276,
        # w=120, add_y..add_bottom). The click point
        # itself must sit above the Dock band.
        eval "$(python3 - "$TMPDIR/reminders.log" <<'PYEOF'
import re, sys
rows = []
for l in open(sys.argv[1], errors="replace"):
    if l.startswith("REMINDERS_LINES "):
        rows.append(dict((k, int(v)) for k, v in re.findall(r"(\w+)=(-?\d+)", l)))
m = rows[-1]
print("ADD_Y=%d ADD_H=%d" % (m["add_y"], m["add_h"]))
PYEOF
)"
        xdotool windowactivate --sync "$WID" 2>/dev/null || true
        click_rel 400 $((WH - 268 + 38)) 1
        xdotool type "Proof164 task"; sleep 1
        _ay=$((WY + ADD_Y + ADD_H / 2))
        [ "$_ay" -lt "$DOCK_TOP" ] || fail "Add click point $_ay under Dock top $DOCK_TOP"
        click_rel 336 $((ADD_Y + ADD_H / 2)) 1
        grep -q "Proof164 task" "$HOME/.local/share/markhor/reminders.json" \
            || fail "Add click did not save the reminder"
        echo "GUI_REMINDERS_ADD_CLICK_OK click_y_abs=$_ay dock_top=$DOCK_TOP saved=1"
        shot720 "light-reminders-added.png"
    fi
    stop_app
}

run_podcasts() { # $1 tag $2 loading-shot $3 loaded-shot
    _tag=$1; _loading_shot=$2; _loaded_shot=$3
    : > "$TMPDIR/podcasts.log"
    _t0=$(now_ms)
    markhor-podcasts >"$TMPDIR/podcasts.log" 2>&1 &
    APP_PID=$!
    wait_log "$TMPDIR/podcasts.log" "PODCASTS_READY" "podcasts did not start ($1)" 20
    _ready_ms=$(( $(now_ms) - _t0 ))
    # First paint must beat the 6 s feed delay by a
    # wide margin (old code: READY after ~6 s here,
    # ~15 s on the owner's feed).
    [ "$_ready_ms" -lt 3000 ] || fail "podcasts READY took ${_ready_ms}ms ($_tag)"
    grep -q "PODCASTS_FEED_LOADING" "$TMPDIR/podcasts.log" \
        || fail "no PODCASTS_FEED_LOADING ($_tag)"
    _fp=$(sed -n 's/.*PODCASTS_FIRST_PAINT ms=\([0-9]*\) loading=\([0-9]\).*/\1 \2/p' \
        "$TMPDIR/podcasts.log" | head -1)
    [ -n "$_fp" ] || fail "no PODCASTS_FIRST_PAINT ($_tag)"
    set -- $_fp
    [ "$1" -lt 2000 ] && [ "$2" = "1" ] || fail "first paint ms=$1 loading=$2"
    _fp_ms=$1
    # Loading-state capture while the fetch is in flight.
    shot720 "$_loading_shot"
    grep -q "PODCASTS_FEED_LOADED" "$TMPDIR/podcasts.log" \
        && fail "feed loaded before loading capture (delay lost?)"
    wait_log "$TMPDIR/podcasts.log" "PODCASTS_FEED_LOADED episodes=3" \
        "feed did not load ($_tag)" 40
    _loaded_ms=$(( $(now_ms) - _t0 ))
    [ "$_loaded_ms" -ge 5000 ] || fail "feed loaded suspiciously fast ${_loaded_ms}ms"
    sleep 1
    shot720 "$_loaded_shot"
    echo "GUI_PODCASTS_PAINT_OK $_tag first_paint_ms=$_fp_ms ready_ms=$_ready_ms loaded_ms=$_loaded_ms episodes=3"
    stop_app
}

# Light, default text size, 720p.
rm -f "$CFG/metrics.toml"
start_session light
run_podcasts light light-podcasts-loading.png light-podcasts-loaded.png
run_reminders light-reminders.png light 110 720 click

# Light, font_size 17 (geometry text-independent,
# still proven at the defect height).
printf 'font_size = 17.0\n' > "$CFG/metrics.toml"
run_reminders light-reminders-large.png large 170 720 -
rm -f "$CFG/metrics.toml"
stop_session

# Dark, default text size, 720p.
start_session dark
run_reminders dark-reminders.png dark 110 720 -
run_podcasts dark dark-podcasts-loading.png dark-podcasts-loaded.png
stop_session
kill_pid "${_XV:-}"; _XV=""; sleep 1

# Neighbour: 1280x800 roomy screen, preferred
# geometry unchanged.
Xvfb $DISP2 -screen 0 1280x800x24 >/dev/null 2>&1 &
_XV2=$!; sleep 1; export DISPLAY=$DISP2
start_session light
run_reminders light-reminders-800.png neighbour800 110 800 -
stop_session

python3 - <<'PYEOF' || fail "screenshots missing/identical"
import glob, hashlib
files = sorted(glob.glob("docs/screenshots/v0.0.164/*.png"))
assert len(files) == 9, files
hashes = {hashlib.md5(open(f, "rb").read()).hexdigest() for f in files}
assert len(hashes) == 9, "duplicate screenshots"
print("V164_SHOTS_OK", len(files))
PYEOF
python3 scripts/audit-broken-spaces.py "$OUT" || fail "broken spaces audit"
echo "V164_PROOF_OK"
