#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# v185-proof.sh — v0.0.185 proof. All four Store
# empty states (Browse loading / no-results,
# Installed, Updates) used the fixed 600 px box
# centred at (px+w)/2, so at narrow widths it
# clipped past the pane off-centre (at 700 wide:
# box 160..760 against the 220..680 pane). Now the
# empty box is pane-bounded
# (store_empty_max_width) and centred on the pane,
# neighbour text/hit widths clamp at 0, the
# Installed/Updates headings ellipsise inside the
# pane, and the Browse search field yields to the
# measured toolbar instead of overlapping Sort.
#
# Deterministic gate: GUI under Xvfb 1280x720,
# seeded scratch HOME, real apt catalogue (no
# network), light+dark, default + font_size 17,
# Store 980 wide + real resize to narrow 700,
# non-matching query typed into the real search
# field (empty state), real clicks on the
# Installed and Updates tabs. STORE_EMPTY geometry
# is machine-checked at every empty capture.
# Captures docs/screenshots/v0.0.185/. PID-scoped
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
OUT=docs/screenshots/v0.0.185
mkdir -p "$OUT"; rm -f "$OUT"/*.png "$OUT"/exclusions.json
. "$(dirname "$0")/proof-common.sh"
export HOME="$PWD/target/v185-home-$RUN_ID"
export TMPDIR="$PWD/target/v185-tmp-$RUN_ID"
rm -rf "$HOME" "$TMPDIR"
mkdir -p "$HOME/.config/markhor" "$HOME/.cache/markhor" "$HOME/Desktop" \
  "$HOME/Documents" "$HOME/Downloads" "$HOME/Pictures" "$HOME/Music" \
  "$HOME/.local/share/markhor" "$HOME/.local/share/applications" "$TMPDIR"
printf 'comp_mode = "on"\n' > "$HOME/.config/markhor/wm.toml"
printf 'dnd = true\n' > "$HOME/.config/markhor/notify.toml"
export XDG_RUNTIME_DIR="$TMPDIR/run"; mkdir -p "$XDG_RUNTIME_DIR"; chmod 700 "$XDG_RUNTIME_DIR"
export SDL_AUDIODRIVER=dummy
CFG="$HOME/.config/markhor"
QUERY="zzzzqqxxnomatch185"

fail() {
    echo "V185_FAIL: $1"
    tail -30 "$TMPDIR/session.log" 2>/dev/null || true
    tail -30 "$TMPDIR/store.log" 2>/dev/null || true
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
    if [ -z "${V185_KEEP:-}" ]; then
        rm -rf "$LOCKDIR" "$HOME" "$TMPDIR" 2>/dev/null || true
    else
        echo "V185_KEEP tmp=$TMPDIR home=$HOME"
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
    WID=$(xdotool search --class markhor-store | head -1)
    [ -n "$WID" ] || WID=$(xdotool search --name "Markhor Store" | head -1)
    [ -n "$WID" ] || fail "store window not found"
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
start_store() { # $1 geometry
    : > "$TMPDIR/store.log"
    MARKHOR_STORE_GEOMETRY=$1 markhor-store >"$TMPDIR/store.log" 2>&1 &
    APP_PID=$!
    wait_log "$TMPDIR/store.log" "STORE_READY" "store did not load catalogue"
    sleep 1
    win_xy
    # Real click into the search field (px=220,
    # y=14), then type the non-matching query.
    xdotool mousemove $(($WX + 280)) $(($WY + 28)) click 1
    sleep 0.5
    xdotool type --delay 5 "$QUERY"
    sleep 1.5
    wait_log "$TMPDIR/store.log" "STORE_EMPTY kind=browse" \
        "browse empty state did not paint"
    win_xy
}
resize_store() { # $1 width
    xdotool windowsize "$WID" "$1" 620
    sleep 1.5
    win_xy
}

# Machine-check the last STORE_EMPTY line: box
# capped at store_empty_max_width (600), centred
# on the pane, inside it. mode exact = default
# 980 (600 box); bounded = narrow 700.
check_empty() { # $1 tag $2 mode(exact|bounded)
    python3 - "$TMPDIR/store.log" "$1" "$2" <<'PYEOF' || fail "empty ($1)"
import re, sys
rows = []
for l in open(sys.argv[1], errors="replace"):
    if l.startswith("STORE_EMPTY "):
        rows.append(dict((k, int(v)) for k, v in
                         re.findall(r"(\w+)=(-?\d+)", l)))
assert rows, "no STORE_EMPTY line"
m = rows[-1]
px, pw, cx, w = m["px"], m["pw"], m["cx"], m["w"]
assert px == 220, m
assert w == min(600, pw), m
assert cx == px + pw // 2, m
assert cx - w // 2 >= px and cx + w // 2 <= px + pw, m
if sys.argv[3] == "exact":
    assert (pw, cx, w) == (740, 590, 600), m
elif sys.argv[3] == "bounded":
    assert (pw, cx, w) == (460, 450, 460), m
else:
    raise AssertionError(sys.argv[3])
print("GUI_STORE_EMPTY_OK %s mode=%s px=%d pw=%d cx=%d w=%d"
      % (sys.argv[2], sys.argv[3], px, pw, cx, w))
PYEOF
}

# Store, light, default text, 980 wide, catalogue
# list then non-matching search: exact 600 box.
rm -f "$CFG/metrics.toml"
start_session light
: > "$TMPDIR/store.log"
MARKHOR_STORE_GEOMETRY=150,50,980,620 markhor-store >"$TMPDIR/store.log" 2>&1 &
APP_PID=$!
wait_log "$TMPDIR/store.log" "STORE_READY" "store did not load catalogue"
sleep 1; win_xy
shot store-light-catalogue.png
xdotool mousemove $(($WX + 280)) $(($WY + 28)) click 1
sleep 0.5
xdotool type --delay 5 "$QUERY"
sleep 1.5
wait_log "$TMPDIR/store.log" "STORE_EMPTY kind=browse" \
    "browse empty state did not paint"
shot store-light.png
check_empty store-light exact
stop_app

# Store, light, font_size 17, 980 wide: exact box,
# larger empty-state text inside it.
printf 'font_size = 17.0\n' > "$CFG/metrics.toml"
start_store 150,50,980,620
shot store-light-large.png
check_empty store-light-large exact
# Real resize to narrow 700: pane-bounded box.
resize_store 700
shot store-light-large-narrow.png
check_empty store-light-large-narrow bounded
# Real click on the Installed tab (sidebar row 2):
# heading/rows bounded at narrow/font 17.
xdotool mousemove $(($WX + 100)) $(($WY + 56)) click 1
sleep 1
wait_log "$TMPDIR/store.log" "STORE_TAB installed" \
    "installed tab click did not switch"
shot store-light-large-narrow-installed.png
# Real click on the Updates tab (sidebar row 3).
xdotool mousemove $(($WX + 100)) $(($WY + 87)) click 1
sleep 1
wait_log "$TMPDIR/store.log" "STORE_TAB updates" \
    "updates tab click did not switch"
shot store-light-large-narrow-updates.png
echo "GUI_STORE_TAB_CLICKS_OK"
stop_app
rm -f "$CFG/metrics.toml"
stop_session

# Dark, font_size 17, 980 then narrow 700: bounded.
printf 'font_size = 17.0\n' > "$CFG/metrics.toml"
start_session dark
start_store 150,50,980,620
resize_store 700
shot store-dark-large-narrow.png
check_empty store-dark-large-narrow bounded
stop_app
rm -f "$CFG/metrics.toml"
stop_session

# Dark, default text, 980 wide: exact 600 box.
start_session dark
start_store 150,50,980,620
shot store-dark.png
check_empty store-dark exact
stop_app
stop_session

python3 - <<'PYEOF' || fail "screenshots missing/identical"
import glob, hashlib
files = sorted(glob.glob("docs/screenshots/v0.0.185/*.png"))
assert len(files) == 8, files
hashes = {hashlib.md5(open(f, "rb").read()).hexdigest() for f in files}
assert len(hashes) == 8, "duplicate screenshots"
print("V185_SHOTS_OK", len(files))
PYEOF
python3 scripts/audit-broken-spaces.py "$OUT" || fail "broken spaces audit"
echo "V185_PROOF_OK"
