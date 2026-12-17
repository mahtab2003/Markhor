#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# v188-proof.sh — v0.0.188 proof. The Photos
# No Photos state used the fixed 600 px box
# centred at (gx+w)/2 and Cannot display the
# same box centred at area_w/2, so at narrow
# widths both clipped past their pane (No
# Photos at 700 wide: box 166..766 against the
# 232..700 grid pane). Now both boxes are
# pane-bounded (photos_empty_max_width) and
# centred on their pane, the grid-header
# controls bound inside the pane, and
# neighbour widths clamp at 0.
#
# Deterministic gate: GUI under Xvfb 1280x720,
# seeded scratch HOME (empty Pictures + a
# corrupt-image folder added through the real
# sidebar field), light+dark, default +
# font_size 17, Photos 980 wide + real resize
# to narrow 700, real clicks on the search
# field / Add Folder / grid cell / Info /
# Edit. PHOTOS_EMPTY geometry is
# machine-checked at every capture. Captures
# docs/screenshots/v0.0.188/. PID-scoped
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
OUT=docs/screenshots/v0.0.188
mkdir -p "$OUT"; rm -f "$OUT"/*.png "$OUT"/exclusions.json
. "$(dirname "$0")/proof-common.sh"
export HOME="$PWD/target/v188-home-$RUN_ID"
export TMPDIR="$PWD/target/v188-tmp-$RUN_ID"
rm -rf "$HOME" "$TMPDIR"
mkdir -p "$HOME/.config/markhor" "$HOME/.cache/markhor" "$HOME/Desktop" \
  "$HOME/Documents" "$HOME/Downloads" "$HOME/Pictures" "$HOME/Music" \
  "$HOME/.local/share/markhor" "$HOME/.local/share/applications" \
  "$HOME/corrupt-pics" "$TMPDIR"
printf 'not a real png, deliberately undecodable\n' \
  > "$HOME/corrupt-pics/corrupt.png"
printf 'comp_mode = "on"\n' > "$HOME/.config/markhor/wm.toml"
printf 'dnd = true\n' > "$HOME/.config/markhor/notify.toml"
export XDG_RUNTIME_DIR="$TMPDIR/run"; mkdir -p "$XDG_RUNTIME_DIR"; chmod 700 "$XDG_RUNTIME_DIR"
export SDL_AUDIODRIVER=dummy
CFG="$HOME/.config/markhor"

fail() {
    echo "V188_FAIL: $1"
    tail -30 "$TMPDIR/session.log" 2>/dev/null || true
    tail -30 "$TMPDIR/photos.log" 2>/dev/null || true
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
    if [ -z "${V188_KEEP:-}" ]; then
        rm -rf "$LOCKDIR" "$HOME" "$TMPDIR" 2>/dev/null || true
    else
        echo "V188_KEEP tmp=$TMPDIR home=$HOME"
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
    WID=$(xdotool search --class markhor-photos | head -1)
    [ -n "$WID" ] || fail "photos window not found"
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
start_photos() { # $1 geometry $2 photos count
    : > "$TMPDIR/photos.log"
    MARKHOR_PHOTOS_GEOMETRY=$1 markhor-photos >"$TMPDIR/photos.log" 2>&1 &
    APP_PID=$!
    wait_log "$TMPDIR/photos.log" "PHOTOS_READY photos=$2" "photos did not start ($2)"
    wait_log "$TMPDIR/photos.log" "PHOTOS_EMPTY " "empty state did not paint"
    sleep 1
    win_xy
}
resize_photos() { # $1 width
    xdotool windowsize "$WID" "$1" 620
    sleep 1.5
    win_xy
}

# Machine-check the last PHOTOS_EMPTY line:
# box capped at photos_empty_max_width (600),
# centred on its pane, inside it; grid mode
# also checks the header controls stay inside
# the window. exact = default 980 grid (600
# box, cx 606); bounded = narrow 700 grid
# (468 box, cx 466); viewer700 = Cannot
# display at 700 (600 box fits, cx 350);
# panels = Info+Edit open at narrow 700 /
# font_size 17 (image area 146, cx 73).
check_empty() { # $1 tag $2 mode
    python3 - "$TMPDIR/photos.log" "$1" "$2" <<'PYEOF' || fail "empty ($1)"
import re, sys
rows = []
for l in open(sys.argv[1], errors="replace"):
    if l.startswith("PHOTOS_EMPTY "):
        rows.append(dict(re.findall(r"(\w+)=(-?\w+)", l)))
assert rows, "no PHOTOS_EMPTY line"
m = rows[-1]
px, pw, cx, w = (int(m[k]) for k in ("px", "pw", "cx", "w"))
assert w == min(600, pw), m
assert cx == px + pw // 2, m
assert cx - w // 2 >= px and cx + w // 2 <= px + pw, m
mode = sys.argv[3]
if mode == "exact":
    assert m["kind"] == "grid", m
    assert (px, pw, cx, w) == (232, 748, 606, 600), m
    assert int(m["search_x"]) + int(m["search_w"]) + 10 \
        + int(m["show_w"]) == 980 - 14, m
elif mode == "bounded":
    assert m["kind"] == "grid", m
    assert (px, pw, cx, w) == (232, 468, 466, 468), m
    assert int(m["search_x"]) + int(m["search_w"]) + 10 \
        + int(m["show_w"]) == 700 - 14, m
    assert int(m["search_x"]) >= 232, m
elif mode == "viewer700":
    assert m["kind"] == "viewer", m
    assert (px, pw, cx, w) == (0, 700, 350, 600), m
elif mode == "panels":
    assert m["kind"] == "viewer", m
    assert (px, pw, cx, w) == (0, 146, 73, 146), m
    assert (int(m["info_w"]), int(m["edit_w"])) == (240, 314), m
else:
    raise AssertionError(mode)
print("GUI_PHOTOS_EMPTY_OK %s mode=%s kind=%s px=%d pw=%d cx=%d w=%d"
      % (sys.argv[2], mode, m["kind"], px, pw, cx, w))
PYEOF
}

# Photos, light, default text, 980 wide: exact
# 600 box centred on the grid pane.
rm -f "$CFG/metrics.toml"
start_session light
start_photos 150,50,980,620 0
shot photos-light.png
check_empty photos-light exact
stop_app

# Photos, light, font_size 17, 980 wide: exact
# box; real resize to narrow 700: pane-bounded.
printf 'font_size = 17.0\n' > "$CFG/metrics.toml"
start_photos 150,50,980,620 0
shot photos-light-large.png
check_empty photos-light-large exact
resize_photos 700
shot photos-light-large-narrow.png
check_empty photos-light-large-narrow bounded
# Real click into the search field (header
# right, x 344..554 at narrow), type a query:
# still the bounded empty state, field usable.
click_rel 449 24 1
xdotool type --delay 5 "zzzz188"
sleep 1
shot photos-light-large-narrow-search.png
check_empty photos-light-large-narrow-search bounded
xdotool key End
_i=0; while [ $_i -lt 7 ]; do xdotool key BackSpace; _i=$((_i + 1)); done
sleep 0.5
# Real click into the sidebar folder field
# (stacked footer at font_size 17: field
# y 397..425), type the corrupt-image folder,
# real click on Add Folder (y 433..459): the
# grid gains the undecodable photo.
click_rel 108 411 1
xdotool type --delay 2 "$HOME/corrupt-pics"
sleep 0.5
click_rel 108 446 1
wait_log "$TMPDIR/photos.log" "PHOTOS_READY\|Folder added" "folder not added" || true
sleep 1
grep -q "PHOTOS_EMPTY" "$TMPDIR/photos.log" || fail "log lost"
# Real click on the first grid cell: viewer
# Cannot display, bounded inside the 700 area.
click_rel 306 126 2
shot photos-light-large-narrow-viewer.png
wait_log "$TMPDIR/photos.log" "PHOTOS_EMPTY kind=viewer" "viewer empty state did not paint"
check_empty photos-light-large-narrow-viewer viewer700
# Widen, real clicks on Info + Edit toolbar
# buttons, resize back to narrow 700: the
# image area squeezes to 146 and the empty
# box bounds inside it, clear of both panels.
resize_photos 980
click_rel 860 30 1
click_rel 772 30 1
resize_photos 700
shot photos-light-large-narrow-panels.png
check_empty photos-light-large-narrow-panels panels
echo "GUI_PHOTOS_CLICKS_OK"
stop_app
rm -f "$CFG/photos.toml" "$CFG/metrics.toml"
stop_session

# Dark, font_size 17, 980 then narrow 700: bounded.
printf 'font_size = 17.0\n' > "$CFG/metrics.toml"
start_session dark
start_photos 150,50,980,620 0
resize_photos 700
shot photos-dark-large-narrow.png
check_empty photos-dark-large-narrow bounded
stop_app
rm -f "$CFG/metrics.toml"
stop_session

# Dark, default text, 980 wide: exact 600 box.
start_session dark
start_photos 150,50,980,620 0
shot photos-dark.png
check_empty photos-dark exact
stop_app
stop_session

python3 - <<'PYEOF' || fail "screenshots missing/identical"
import glob, hashlib
files = sorted(glob.glob("docs/screenshots/v0.0.188/*.png"))
assert len(files) == 8, files
hashes = {hashlib.md5(open(f, "rb").read()).hexdigest() for f in files}
assert len(hashes) == 8, "duplicate screenshots"
print("V188_SHOTS_OK", len(files))
PYEOF
python3 scripts/audit-broken-spaces.py "$OUT" || fail "broken spaces audit"
echo "V188_PROOF_OK"
