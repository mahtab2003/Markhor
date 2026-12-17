#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# v191-proof.sh — v0.0.191 proof. The Fonts
# No Fonts Found state used the fixed 600 px
# box centred at (px+w)/2, so it sat 12 px
# right of the preview-pane centre at the
# default 940 width (box 309..909 against the
# 278..916 pane) and at narrow 700 clipped
# over the sidebar and past the window edge
# (box 189..789 against the 278..676 pane).
# Now the box is pane-bounded
# (fonts_empty_max_width) and centred on the
# pane, the install row / size slider are
# measured and bounded inside the pane, and
# neighbour widths clamp at 0.
#
# Deterministic gate: GUI under Xvfb 1280x720,
# seeded scratch HOME, light+dark, default +
# font_size 17, Fonts 940 wide + real resize
# to narrow 700, real clicks on the
# collections / search field (typed) / family
# row / preview field (typed) / Validate /
# size slider. The No Fonts Found state is
# reached for real by launching markhor-fonts with
# an empty fontconfig (FONTCONFIG_FILE with no
# font dirs, so fc-list reports no families).
# FONTS_EMPTY geometry is machine-checked at
# every capture. Captures
# docs/screenshots/v0.0.191/. PID-scoped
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
OUT=docs/screenshots/v0.0.191
mkdir -p "$OUT"; rm -f "$OUT"/*.png "$OUT"/exclusions.json
. "$(dirname "$0")/proof-common.sh"
export HOME="$PWD/target/v191-home-$RUN_ID"
export TMPDIR="$PWD/target/v191-tmp-$RUN_ID"
rm -rf "$HOME" "$TMPDIR"
mkdir -p "$HOME/.config/markhor" "$HOME/.cache/markhor" "$HOME/Desktop" \
  "$HOME/Documents" "$HOME/Downloads" "$HOME/Pictures" "$HOME/Music" \
  "$HOME/.local/share/markhor" "$HOME/.local/share/applications" \
  "$HOME/.local/share/fonts" "$TMPDIR/fc-cache"
printf 'comp_mode = "on"\n' > "$HOME/.config/markhor/wm.toml"
printf 'dnd = true\n' > "$HOME/.config/markhor/notify.toml"
# Empty fontconfig: no font dirs, scratch cache
# only, so fc-list honestly reports no families.
printf '%s\n' '<?xml version="1.0"?>' \
  "<fontconfig><cachedir>$TMPDIR/fc-cache</cachedir></fontconfig>" \
  > "$TMPDIR/fonts-empty.conf"
export XDG_RUNTIME_DIR="$TMPDIR/run"; mkdir -p "$XDG_RUNTIME_DIR"; chmod 700 "$XDG_RUNTIME_DIR"
export SDL_AUDIODRIVER=dummy
CFG="$HOME/.config/markhor"

fail() {
    echo "V191_FAIL: $1"
    tail -30 "$TMPDIR/session.log" 2>/dev/null || true
    tail -30 "$TMPDIR/fonts.log" 2>/dev/null || true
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
    if [ -z "${V191_KEEP:-}" ]; then
        rm -rf "$LOCKDIR" "$HOME" "$TMPDIR" 2>/dev/null || true
    else
        echo "V191_KEEP tmp=$TMPDIR home=$HOME"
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
    WID=$(xdotool search --class markhor-fonts | head -1)
    [ -n "$WID" ] || fail "fonts window not found"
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
start_fonts() { # $1 geometry
    : > "$TMPDIR/fonts.log"
    MARKHOR_FONTS_GEOMETRY=$1 markhor-fonts >"$TMPDIR/fonts.log" 2>&1 &
    APP_PID=$!
    wait_log "$TMPDIR/fonts.log" "FONTS_READY" "fonts did not start"
    wait_log "$TMPDIR/fonts.log" "FONTS_EMPTY " "geometry did not paint"
    sleep 1
    win_xy
}
start_fonts_empty() { # $1 geometry, empty fontconfig
    : > "$TMPDIR/fonts.log"
    FONTCONFIG_FILE="$TMPDIR/fonts-empty.conf" \
      MARKHOR_FONTS_GEOMETRY=$1 markhor-fonts >"$TMPDIR/fonts.log" 2>&1 &
    APP_PID=$!
    wait_log "$TMPDIR/fonts.log" "FONTS_READY families=0" "empty fonts did not start"
    wait_log "$TMPDIR/fonts.log" "FONTS_EMPTY shown=1" "empty state did not paint"
    sleep 1
    win_xy
}
resize_fonts() { # $1 width
    xdotool windowsize "$WID" "$1" 600
    sleep 1.5
    win_xy
}
geom_val() { # $1 key: last FONTS_EMPTY value
    python3 - "$TMPDIR/fonts.log" "$1" <<'PYEOF'
import re, sys
m = None
for l in open(sys.argv[1], errors="replace"):
    if l.startswith("FONTS_EMPTY "):
        m = dict(re.findall(r"(\w+)=(-?\w+)", l))
print(m[sys.argv[2]])
PYEOF
}

# Machine-check the last FONTS_EMPTY line: box
# capped at fonts_empty_max_width (600),
# centred on the pane, inside it; install row
# and slider inside the pane.
# exact = default text 940; exact-large =
# font_size 17 at 940 (empty box exact, rows
# measured/bounded); bounded = narrow 700.
check_empty() { # $1 tag $2 mode $3 shown
    python3 - "$TMPDIR/fonts.log" "$1" "$2" "$3" <<'PYEOF' || fail "empty ($1)"
import re, sys
rows = []
for l in open(sys.argv[1], errors="replace"):
    if l.startswith("FONTS_EMPTY "):
        rows.append(dict(re.findall(r"(\w+)=(-?\w+)", l)))
assert rows, "no FONTS_EMPTY line"
m = rows[-1]
px, pw, cx, w = (int(m[k]) for k in ("px", "pw", "cx", "w"))
assert int(m["shown"]) == int(sys.argv[4]), m
assert w == min(600, pw), m
assert cx == px + pw // 2, m
assert cx - w // 2 >= px and cx + w // 2 <= px + pw, m
fx, fw = int(m["field_x"]), int(m["field_w"])
rx, rw = int(m["remove_x"]), int(m["remove_w"])
assert fx == px and fw >= 0 and rx + rw <= px + pw, m
assert int(m["validate_w"]) > 0 and int(m["install_w"]) > 0 and rw > 0, m
sx, swd = int(m["slider_x"]), int(m["slider_w"])
assert sx >= px and sx + swd == px + pw and int(m["label_max"]) >= 0, m
mode = sys.argv[3]
if mode == "exact":
    assert (px, pw, cx, w) == (278, 638, 597, 600), m
    assert (fx, fw) == (278, 318), m
    assert (int(m["validate_x"]), int(m["validate_w"])) == (604, 84), m
    assert (int(m["install_x"]), int(m["install_w"])) == (696, 104), m
    assert (rx, rw) == (808, 108), m
    assert (sx, swd) == (368, 548), m
elif mode == "exact-large":
    assert (px, pw, cx, w) == (278, 638, 597, 600), m
elif mode == "bounded":
    assert (px, pw, cx, w) == (278, 398, 477, 398), m
else:
    raise AssertionError(mode)
print("GUI_FONTS_EMPTY_OK %s mode=%s shown=%s px=%d pw=%d cx=%d w=%d field=%d+%d remove=%d+%d slider=%d+%d"
      % (sys.argv[2], mode, m["shown"], px, pw, cx, w, fx, fw, rx, rw, sx, swd))
PYEOF
}

# Fonts, light, default text, 940 wide: exact
# 600 box centred on the pane.
rm -f "$CFG/metrics.toml"
start_session light
start_fonts 170,60,940,600
shot fonts-light.png
check_empty fonts-light exact 0
stop_app

# Light, font_size 17, 940 wide: exact box;
# real resize to narrow 700: pane-bounded.
printf 'font_size = 17.0\n' > "$CFG/metrics.toml"
start_fonts 170,60,940,600
check_empty fonts-light-large exact-large 0
resize_fonts 700
shot fonts-light-large-narrow.png
check_empty fonts-light-large-narrow bounded 0
# Real clicks: User Fonts collection, back to
# All Fonts, search field typed, family row,
# preview field typed, Validate (empty path
# status), size slider.
click_rel 125 81 1
click_rel 125 51 1
click_rel 125 152 1
xdotool type --delay 5 "dej"
sleep 1
click_rel 125 187 1
click_rel 477 122 1
xdotool type --delay 5 " Ag"
sleep 1
VAL_X=$(( $(geom_val validate_x) + $(geom_val validate_w) / 2 ))
click_rel "$VAL_X" 510 1
SLIDER_X=$(( $(geom_val slider_x) + $(geom_val slider_w) * 2 / 5 ))
click_rel "$SLIDER_X" 151 1
wait_log "$TMPDIR/fonts.log" "FONTS_PREVIEW_SIZE" "slider did not fire"
shot fonts-light-large-narrow-actions.png
check_empty fonts-light-large-narrow-actions bounded 0
echo "GUI_FONTS_CLICKS_OK"
stop_app

# Real No Fonts Found (empty fontconfig),
# light, font_size 17, narrow 700 bounded,
# then real resize to 940 exact.
start_fonts_empty 290,60,700,600
shot fonts-light-large-narrow-empty.png
check_empty fonts-light-large-narrow-empty bounded 1
resize_fonts 940
shot fonts-light-large-empty.png
check_empty fonts-light-large-empty exact-large 1
stop_app
stop_session

# Dark, font_size 17, narrow 700: bounded;
# real empty state in dark at narrow too.
start_session dark
start_fonts 290,60,700,600
shot fonts-dark-large-narrow.png
check_empty fonts-dark-large-narrow bounded 0
stop_app
start_fonts_empty 290,60,700,600
shot fonts-dark-large-narrow-empty.png
check_empty fonts-dark-large-narrow-empty bounded 1
stop_app
rm -f "$CFG/metrics.toml"
stop_session

# Dark, default text, 940 wide: exact 600 box.
start_session dark
start_fonts 170,60,940,600
shot fonts-dark.png
check_empty fonts-dark exact 0
stop_app
stop_session

python3 - <<'PYEOF' || fail "screenshots missing/identical"
import glob, hashlib
files = sorted(glob.glob("docs/screenshots/v0.0.191/*.png"))
assert len(files) == 8, files
hashes = {hashlib.md5(open(f, "rb").read()).hexdigest() for f in files}
assert len(hashes) == 8, "duplicate screenshots"
print("V191_SHOTS_OK", len(files))
PYEOF
python3 scripts/audit-broken-spaces.py "$OUT" || fail "broken spaces audit"
echo "V191_PROOF_OK"
