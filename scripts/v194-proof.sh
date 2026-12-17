#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# v194-proof.sh — v0.0.194 proof. The Voice
# Memos No microphone found / No Recordings
# Yet empty state used the fixed 600 px box
# centred at w/2, so at narrow 480 the box
# ran -60..540 and the hint clipped at both
# window edges (at the default 760 cx 380,
# box 80..680, exact). Now the box is
# window-bounded (voicememos_empty_max_width)
# and centred, the heading ellipsises clear
# of the search field, the rename/trim rows
# shrink inside the window, memo name/
# duration ellipsise clear of Play, and
# neighbour widths clamp at 0.
#
# Deterministic gate: GUI under Xvfb
# 1280x720, seeded scratch HOME, light+dark,
# default + font_size 17, Voice Notes 760
# wide + real resize to narrow 480, real
# clicks on a memo row, the search field
# (typed) and the Trim toggle. The empty
# state reached for real is No microphone
# found (no input device in the sandbox);
# No Recordings Yet needs a real microphone
# and shares the same bounded geometry.
# VOICEMEMOS_EMPTY geometry is machine-
# checked at every capture. Captures
# docs/screenshots/v0.0.194/. PID-scoped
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
OUT=docs/screenshots/v0.0.194
mkdir -p "$OUT"; rm -f "$OUT"/*.png "$OUT"/exclusions.json
. "$(dirname "$0")/proof-common.sh"
export HOME="$PWD/target/v194-home-$RUN_ID"
export TMPDIR="$PWD/target/v194-tmp-$RUN_ID"
rm -rf "$HOME" "$TMPDIR"
mkdir -p "$HOME/.config/markhor" "$HOME/.cache/markhor" "$HOME/Desktop" \
  "$HOME/Documents" "$HOME/Downloads" "$HOME/Pictures" "$HOME/Music" \
  "$HOME/.local/share/markhor/memos" "$HOME/.local/share/applications" "$TMPDIR"
printf 'comp_mode = "on"\n' > "$HOME/.config/markhor/wm.toml"
printf 'dnd = true\n' > "$HOME/.config/markhor/notify.toml"
export XDG_RUNTIME_DIR="$TMPDIR/run"; mkdir -p "$XDG_RUNTIME_DIR"; chmod 700 "$XDG_RUNTIME_DIR"
export SDL_AUDIODRIVER=dummy
CFG="$HOME/.config/markhor"

fail() {
    echo "V194_FAIL: $1"
    tail -30 "$TMPDIR/session.log" 2>/dev/null || true
    tail -30 "$TMPDIR/voicememos.log" 2>/dev/null || true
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
    if [ -z "${V194_KEEP:-}" ]; then
        rm -rf "$LOCKDIR" "$HOME" "$TMPDIR" 2>/dev/null || true
    else
        echo "V194_KEEP tmp=$TMPDIR home=$HOME"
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
    WID=$(xdotool search --class Markhor-voicememos | head -1)
    [ -n "$WID" ] || WID=$(xdotool search --class markhor-voicememos | head -1)
    [ -n "$WID" ] || fail "voicememos window not found"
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
start_memos() { # $1 geometry
    : > "$TMPDIR/voicememos.log"
    MARKHOR_VOICEMEMOS_GEOMETRY=$1 markhor-voicememos >"$TMPDIR/voicememos.log" 2>&1 &
    APP_PID=$!
    wait_log "$TMPDIR/voicememos.log" "VOICEMEMOS_READY" "voicememos did not start"
    wait_log "$TMPDIR/voicememos.log" "VOICEMEMOS_EMPTY " "geometry did not paint"
    sleep 1
    win_xy
}
resize_memos() { # $1 width
    xdotool windowsize "$WID" "$1" 540
    sleep 1.5
    win_xy
}

# Machine-check the last VOICEMEMOS_EMPTY
# line: box capped at
# voicememos_empty_max_width (600), centred
# on the window, inside it; neighbour rows
# inside the window. exact = 760 wide;
# bounded = narrow 480.
check_empty() { # $1 tag $2 mode $3 shown
    python3 - "$TMPDIR/voicememos.log" "$1" "$2" "$3" <<'PYEOF' || fail "empty ($1)"
import re, sys
rows = []
for l in open(sys.argv[1], errors="replace"):
    if l.startswith("VOICEMEMOS_EMPTY "):
        rows.append(dict(re.findall(r"(\w+)=(-?\w+)", l)))
assert rows, "no VOICEMEMOS_EMPTY line"
m = rows[-1]
cx, w, win_w = int(m["cx"]), int(m["w"]), int(m["win_w"])
assert int(m["shown"]) == int(sys.argv[4]), m
assert w == min(600, win_w), m
assert cx == win_w // 2, m
assert cx - w // 2 >= 0, m
assert cx + w // 2 <= win_w, m
assert int(m["search_x"]) + int(m["search_w"]) <= win_w, m
assert int(m["sel_right"]) <= win_w, m
assert int(m["trim_right"]) <= win_w, m
assert 40 + int(m["name_max"]) <= int(m["play_x"]) + 8, m
mode = sys.argv[3]
if mode == "exact":
    assert (win_w, cx, w) == (760, 380, 600), m
    assert (int(m["search_x"]), int(m["search_w"])) == (514, 222), m
    assert int(m["sel_right"]) == 696, m
    assert int(m["trim_right"]) == 676, m
    assert (int(m["play_x"]), int(m["name_max"])) == (510, 300), m
elif mode == "bounded":
    assert (win_w, cx, w) == (480, 240, 480), m
    assert (int(m["search_x"]), int(m["search_w"])) == (234, 222), m
    assert int(m["sel_right"]) == 456, m
    assert int(m["trim_right"]) == 456, m
    assert (int(m["play_x"]), int(m["name_max"])) == (230, 182), m
else:
    raise AssertionError(mode)
print("GUI_VOICEMEMOS_EMPTY_OK %s mode=%s shown=%s win_w=%d cx=%d w=%d sel_right=%s trim_right=%s play_x=%s name_max=%s"
      % (sys.argv[2], mode, m["shown"], win_w, cx, w,
         m["sel_right"], m["trim_right"], m["play_x"], m["name_max"]))
PYEOF
}

# Light, default text, no memos, 760 wide:
# exact 600 box centred (No microphone
# found in the sandbox).
rm -f "$CFG/metrics.toml"
start_session light
start_memos 260,90,760,540
grep -q "VOICEMEMOS_READY device=none" "$TMPDIR/voicememos.log" \
    || fail "expected no microphone in sandbox"
shot voicememos-light.png
check_empty voicememos-light exact 1
stop_app

# Light, font_size 17, 760 exact; real
# resize to narrow 480 bounded.
printf 'font_size = 17.0\n' > "$CFG/metrics.toml"
start_memos 260,90,760,540
shot voicememos-light-large-empty.png
check_empty voicememos-light-large-empty exact 1
resize_memos 480
shot voicememos-light-large-narrow-empty.png
check_empty voicememos-light-large-narrow-empty bounded 1
stop_app
stop_session

# Dark, font_size 17, narrow 480 bounded,
# then real resize to 760 exact.
start_session dark
start_memos 400,90,480,540
shot voicememos-dark-large-narrow-empty.png
check_empty voicememos-dark-large-narrow-empty bounded 1
resize_memos 760
shot voicememos-dark-large-empty.png
check_empty voicememos-dark-large-empty exact 1
stop_app
stop_session

# Seed two real WAV memos (one long name):
# list + selected rename/trim rows bounded
# at narrow 480 / font_size 17, real clicks
# on the second row, the search field
# (typed) and the Trim toggle.
python3 - <<'PYEOF' || fail "seed memos"
import math, os, struct
def wav(path, secs, freq):
    rate = 8000
    frames = int(rate * secs)
    data = b"".join(
        struct.pack("<h", int(12000 * math.sin(2 * math.pi * freq * i / rate)))
        for i in range(frames))
    hdr = (b"RIFF" + struct.pack("<I", 36 + len(data)) + b"WAVEfmt "
           + struct.pack("<IHHIIHH", 16, 1, 1, rate, rate * 2, 2, 16)
           + b"data" + struct.pack("<I", len(data)))
    with open(path, "wb") as f:
        f.write(hdr + data)
d = os.path.join(os.environ["HOME"], ".local/share/markhor/memos")
wav(os.path.join(d, "alpha-very-long-memo-name-for-bounding.wav"), 2.0, 440)
wav(os.path.join(d, "beta-memo.wav"), 1.0, 660)
print("seeded 2 memos")
PYEOF
echo "V194_SEED_OK memos=2"
start_session light
start_memos 400,90,480,540
click_rel 100 240 1
click_rel 345 28 1
xdotool type --delay 5 "alpha"
sleep 1
shot voicememos-light-large-narrow.png
check_empty voicememos-light-large-narrow bounded 0
click_rel 79 142 1
wait_log "$TMPDIR/voicememos.log" "VOICEMEMOS_TRIM_MODE on=true" "trim did not open"
shot voicememos-light-large-narrow-trim.png
check_empty voicememos-light-large-narrow-trim bounded 0
echo "GUI_VOICEMEMOS_CLICKS_OK"
stop_app
stop_session

# Dark, default text, memos, 760 exact.
rm -f "$CFG/metrics.toml"
start_session dark
start_memos 260,90,760,540
shot voicememos-dark.png
check_empty voicememos-dark exact 0
stop_app
stop_session

python3 - <<'PYEOF' || fail "screenshots missing/identical"
import glob, hashlib
files = sorted(glob.glob("docs/screenshots/v0.0.194/*.png"))
assert len(files) == 8, files
hashes = {hashlib.md5(open(f, "rb").read()).hexdigest() for f in files}
assert len(hashes) == 8, "duplicate screenshots"
print("V194_SHOTS_OK", len(files))
PYEOF
python3 scripts/audit-broken-spaces.py "$OUT" || fail "broken spaces audit"
echo "V194_PROOF_OK"
