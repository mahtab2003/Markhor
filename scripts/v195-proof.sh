#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# v195-proof.sh — v0.0.195 proof. The Player
# No Video Open empty state was the last
# fixed-600 px empty_state caller, centred at
# w/2, so at narrow 480 the box ran -60..540
# and the hint clipped at both window edges
# (at the default 860 cx 430, box 130..730,
# exact). Now the box is window-bounded
# (player_empty_max_width) and centred, the
# heading ellipsises clear of the boxed
# Backend label, the path row keeps Open/Add
# inside the window while the field shrinks,
# and the transport + subtitles/Restart rows
# shrink proportionally inside the window.
#
# Deterministic gate: GUI under Xvfb
# 1280x720, seeded scratch HOME, light+dark,
# default + font_size 17, Player 860 wide +
# real resize to narrow 480, real clicks on
# the path field (typed), Add to List and
# the Speed button with a real generated
# video open (MARKHOR_PLAYER_NO_AUTOPLAY, so no
# playback window). PLAYER_EMPTY geometry is
# machine-checked at every capture. Captures
# docs/screenshots/v0.0.195/. PID-scoped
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
OUT=docs/screenshots/v0.0.195
mkdir -p "$OUT"; rm -f "$OUT"/*.png "$OUT"/exclusions.json
. "$(dirname "$0")/proof-common.sh"
export HOME="$PWD/target/v195-home-$RUN_ID"
export TMPDIR="$PWD/target/v195-tmp-$RUN_ID"
rm -rf "$HOME" "$TMPDIR"
mkdir -p "$HOME/.config/markhor" "$HOME/.cache/markhor" "$HOME/Desktop" \
  "$HOME/Documents" "$HOME/Downloads" "$HOME/Pictures" "$HOME/Music" \
  "$HOME/Videos" "$HOME/.local/share/applications" "$TMPDIR"
printf 'comp_mode = "on"\n' > "$HOME/.config/markhor/wm.toml"
printf 'dnd = true\n' > "$HOME/.config/markhor/notify.toml"
export XDG_RUNTIME_DIR="$TMPDIR/run"; mkdir -p "$XDG_RUNTIME_DIR"; chmod 700 "$XDG_RUNTIME_DIR"
export SDL_AUDIODRIVER=dummy
export MARKHOR_PLAYER_NO_AUTOPLAY=1
CFG="$HOME/.config/markhor"

fail() {
    echo "V195_FAIL: $1"
    tail -30 "$TMPDIR/session.log" 2>/dev/null || true
    tail -30 "$TMPDIR/player.log" 2>/dev/null || true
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
    if [ -z "${V195_KEEP:-}" ]; then
        rm -rf "$LOCKDIR" "$HOME" "$TMPDIR" 2>/dev/null || true
    else
        echo "V195_KEEP tmp=$TMPDIR home=$HOME"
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
    WID=$(xdotool search --class Markhor-player | head -1)
    [ -n "$WID" ] || WID=$(xdotool search --class markhor-player | head -1)
    [ -n "$WID" ] || fail "player window not found"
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
start_player() { # $1 geometry, $2 optional source
    : > "$TMPDIR/player.log"
    if [ -n "${2:-}" ]; then
        MARKHOR_PLAYER_GEOMETRY=$1 markhor-player "$2" >"$TMPDIR/player.log" 2>&1 &
    else
        MARKHOR_PLAYER_GEOMETRY=$1 markhor-player >"$TMPDIR/player.log" 2>&1 &
    fi
    APP_PID=$!
    wait_log "$TMPDIR/player.log" "PLAYER_READY" "player did not start"
    wait_log "$TMPDIR/player.log" "PLAYER_EMPTY " "geometry did not paint"
    sleep 1
    win_xy
}
resize_player() { # $1 width
    xdotool windowsize "$WID" "$1" 560
    sleep 1.5
    win_xy
}

# Machine-check the last PLAYER_EMPTY line:
# box capped at player_empty_max_width
# (600), centred on the window, inside it;
# neighbour rows inside the window. exact =
# 860 wide; bounded = narrow 480.
check_empty() { # $1 tag $2 mode $3 shown $4 cy
    python3 - "$TMPDIR/player.log" "$1" "$2" "$3" "$4" <<'PYEOF' || fail "empty ($1)"
import re, sys
rows = []
for l in open(sys.argv[1], errors="replace"):
    if l.startswith("PLAYER_EMPTY "):
        rows.append(dict(re.findall(r"(\w+)=(-?\w+)", l)))
assert rows, "no PLAYER_EMPTY line"
m = rows[-1]
cx, w, win_w = int(m["cx"]), int(m["w"]), int(m["win_w"])
assert int(m["shown"]) == int(sys.argv[4]), m
assert int(m["cy"]) == int(sys.argv[5]), m
assert w == min(600, win_w), m
assert cx == win_w // 2, m
assert cx - w // 2 >= 0, m
assert cx + w // 2 <= win_w, m
assert int(m["path_right"]) <= win_w, m
assert int(m["transport_right"]) <= win_w, m
assert int(m["volume_right"]) <= win_w, m
assert 24 + int(m["heading_max"]) <= int(m["backend_x"]), m
mode = sys.argv[3]
if mode == "exact":
    assert (win_w, cx, w) == (860, 430, 600), m
    assert int(m["backend_x"]) == 640, m
    assert int(m["path_right"]) == 836, m
    assert int(m["transport_right"]) == 832, m
    assert int(m["volume_right"]) == 528, m
elif mode == "bounded":
    assert (win_w, cx, w) == (480, 240, 480), m
    assert int(m["backend_x"]) == 260, m
    assert int(m["path_right"]) == 456, m
    assert int(m["transport_right"]) == 456, m
    assert int(m["volume_right"]) == 456, m
else:
    raise AssertionError(mode)
print("GUI_PLAYER_EMPTY_OK %s mode=%s shown=%s win_w=%d cx=%d w=%d path_right=%s transport_right=%s volume_right=%s"
      % (sys.argv[2], mode, m["shown"], win_w, cx, w,
         m["path_right"], m["transport_right"], m["volume_right"]))
PYEOF
}

# Light, default text, no source, 860 wide:
# exact 600 box centred (No Video Open).
rm -f "$CFG/metrics.toml"
start_session light
start_player 210,80,860,560
shot player-light.png
check_empty player-light exact 1 186
stop_app

# Light, font_size 17, 860 exact; real
# resize to narrow 480 bounded.
printf 'font_size = 17.0\n' > "$CFG/metrics.toml"
start_player 210,80,860,560
shot player-light-large-empty.png
check_empty player-light-large-empty exact 1 164
resize_player 480
shot player-light-large-narrow-empty.png
check_empty player-light-large-narrow-empty bounded 1 164
stop_app
stop_session

# Dark, font_size 17, narrow 480 bounded,
# then real resize to 860 exact.
start_session dark
start_player 400,80,480,560
shot player-dark-large-narrow-empty.png
check_empty player-dark-large-narrow-empty bounded 1 164
resize_player 860
shot player-dark-large-empty.png
check_empty player-dark-large-empty exact 1 164
stop_app
stop_session

# Seed a real video; open it (no autoplay)
# at narrow 480 / font_size 17 so the
# transport + volume rows paint bounded,
# real clicks on the path field (typed),
# Add to List and the Speed button.
ffmpeg -y -v error -f lavfi -i testsrc=duration=3:size=320x240:rate=10 \
    -c:v libx264 -pix_fmt yuv420p "$HOME/Videos/sample-clip.mp4" \
    || fail "seed video"
echo "V195_SEED_OK video=1"
start_session light
start_player 400,80,480,560 "$HOME/Videos/sample-clip.mp4"
grep -q "PLAYER_OPEN " "$TMPDIR/player.log" || fail "video did not open"
shot player-light-large-narrow-open.png
check_empty player-light-large-narrow-open bounded 0 164
click_rel 100 72 1
xdotool key ctrl+a
xdotool type --delay 5 "https://example.com/clip.mp4"
sleep 1
click_rel 400 72 1
wait_log "$TMPDIR/player.log" "PLAYER_PLAYLIST_ADD" "add to list failed"
# Speed button in the bounded transport row:
# xs shrink proportionally, 6th button.
click_rel 320 218 1
wait_log "$TMPDIR/player.log" "PLAYER_SPEED" "speed click failed"
shot player-light-large-narrow-clicks.png
check_empty player-light-large-narrow-clicks bounded 0 164
echo "GUI_PLAYER_CLICKS_OK"
stop_app
stop_session

# Dark, default text, video open, 860 exact.
rm -f "$CFG/metrics.toml"
start_session dark
start_player 210,80,860,560 "$HOME/Videos/sample-clip.mp4"
shot player-dark.png
check_empty player-dark exact 0 186
stop_app
stop_session

python3 - <<'PYEOF' || fail "screenshots missing/identical"
import glob, hashlib
files = sorted(glob.glob("docs/screenshots/v0.0.195/*.png"))
assert len(files) == 8, files
hashes = {hashlib.md5(open(f, "rb").read()).hexdigest() for f in files}
assert len(hashes) == 8, "duplicate screenshots"
print("V195_SHOTS_OK", len(files))
PYEOF
python3 scripts/audit-broken-spaces.py "$OUT" || fail "broken spaces audit"
echo "V195_PROOF_OK"
