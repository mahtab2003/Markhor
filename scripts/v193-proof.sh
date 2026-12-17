#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# v193-proof.sh — v0.0.193 proof. The Preview
# Cannot display / Cannot render empty state
# used the fixed 600 px box centred on the
# canvas, so at narrow 700 with the sidebar
# shown (canvas 150..700) the box ran
# 125..725 and the canvas clip cut the hint
# at both edges (at the default 860 the old
# centre already was the canvas centre, cx
# 505). Now the box is pane-bounded
# (preview_empty_max_width) and centred on
# the canvas, both toolbar rows shrink inside
# the window clear of their left block, and
# neighbour widths clamp at 0.
#
# Deterministic gate: GUI under Xvfb 1280x720,
# seeded scratch HOME, light+dark, default +
# font_size 17, Preview 860 wide + real resize
# to narrow 700, real clicks on the search
# field (typed), the Sidebar toggle and the
# next button. The empty state is reached for
# real from a corrupt image file. PREVIEW_EMPTY
# geometry is machine-checked at every capture.
# Captures docs/screenshots/v0.0.193/.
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
OUT=docs/screenshots/v0.0.193
mkdir -p "$OUT"; rm -f "$OUT"/*.png "$OUT"/exclusions.json
. "$(dirname "$0")/proof-common.sh"
export HOME="$PWD/target/v193-home-$RUN_ID"
export TMPDIR="$PWD/target/v193-tmp-$RUN_ID"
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
    echo "V193_FAIL: $1"
    tail -30 "$TMPDIR/session.log" 2>/dev/null || true
    tail -30 "$TMPDIR/preview.log" 2>/dev/null || true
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
    if [ -z "${V193_KEEP:-}" ]; then
        rm -rf "$LOCKDIR" "$HOME" "$TMPDIR" 2>/dev/null || true
    else
        echo "V193_KEEP tmp=$TMPDIR home=$HOME"
        rm -rf "$LOCKDIR" 2>/dev/null || true
    fi
}
trap cleanup EXIT

# Seed two real PNGs and one corrupt image
# (the real Cannot display this image state).
python3 - <<'PYEOF' || fail "seed images"
import os, struct, zlib
def png(path, w, h, rgb):
    def chunk(tag, data):
        c = struct.pack(">I", len(data)) + tag + data
        return c + struct.pack(">I", zlib.crc32(tag + data) & 0xffffffff)
    raw = b"".join(b"\x00" + bytes(rgb) * w for _ in range(h))
    data = (b"\x89PNG\r\n\x1a\n"
            + chunk(b"IHDR", struct.pack(">IIBBBBB", w, h, 8, 2, 0, 0, 0))
            + chunk(b"IDAT", zlib.compress(raw))
            + chunk(b"IEND", b""))
    with open(path, "wb") as f:
        f.write(data)
pic = os.path.join(os.environ["HOME"], "Pictures")
png(os.path.join(pic, "a-lake.png"), 480, 320, (64, 128, 192))
png(os.path.join(pic, "b-hill.png"), 480, 320, (96, 176, 96))
with open(os.path.join(pic, "c-broken.png"), "wb") as f:
    f.write(b"this is not a png at all")
print("seeded 3 images")
PYEOF
echo "V193_SEED_OK images=3"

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
    WID=$(xdotool search --class Markhor-preview | head -1)
    [ -n "$WID" ] || WID=$(xdotool search --class markhor-preview | head -1)
    [ -n "$WID" ] || fail "preview window not found"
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
start_preview() { # $1 geometry $2 file
    : > "$TMPDIR/preview.log"
    MARKHOR_PREVIEW_GEOMETRY=$1 markhor-preview "$HOME/Pictures/$2" >"$TMPDIR/preview.log" 2>&1 &
    APP_PID=$!
    wait_log "$TMPDIR/preview.log" "PREVIEW_READY" "preview did not start"
    wait_log "$TMPDIR/preview.log" "PREVIEW_EMPTY " "geometry did not paint"
    sleep 1
    win_xy
}
resize_preview() { # $1 width
    xdotool windowsize "$WID" "$1" 600
    sleep 1.5
    win_xy
}

# Machine-check the last PREVIEW_EMPTY line:
# box capped at preview_empty_max_width (600),
# centred on the canvas, inside it; toolbar
# rows inside the window clear of the left
# blocks. exact = 860 sidebar shown; bounded
# = 700 sidebar shown; hidden = 700 sidebar
# hidden (600 box exact again).
check_empty() { # $1 tag $2 mode $3 shown
    python3 - "$TMPDIR/preview.log" "$1" "$2" "$3" <<'PYEOF' || fail "empty ($1)"
import re, sys
rows = []
for l in open(sys.argv[1], errors="replace"):
    if l.startswith("PREVIEW_EMPTY "):
        rows.append(dict(re.findall(r"(\w+)=(-?\w+)", l)))
assert rows, "no PREVIEW_EMPTY line"
m = rows[-1]
cx, w = int(m["cx"]), int(m["w"])
canvas_x, canvas_w = int(m["canvas_x"]), int(m["canvas_w"])
win_w = int(m["win_w"])
assert int(m["shown"]) == int(sys.argv[4]), m
assert w == min(600, canvas_w), m
assert cx == canvas_x + canvas_w // 2, m
assert cx - w // 2 >= canvas_x, m
assert cx + w // 2 <= canvas_x + canvas_w, m
assert int(m["row1_right"]) == win_w - 10, m
assert int(m["tools_right"]) == win_w - 10, m
assert int(m["row1_x"]) >= 378, m
assert int(m["tools_x"]) >= 328, m
mode = sys.argv[3]
if mode == "exact":
    assert (canvas_x, canvas_w, cx, w) == (150, 710, 505, 600), m
    assert int(m["row1_x"]) == 440, m
elif mode == "bounded":
    assert (canvas_x, canvas_w, cx, w) == (150, 550, 425, 550), m
    assert int(m["row1_x"]) == 386, m
    assert int(m["tools_x"]) == 328, m
elif mode == "hidden":
    assert (canvas_x, canvas_w, cx, w) == (0, 700, 350, 600), m
else:
    raise AssertionError(mode)
print("GUI_PREVIEW_EMPTY_OK %s mode=%s shown=%s canvas=%d+%d cx=%d w=%d row1_x=%d tools_x=%d"
      % (sys.argv[2], mode, m["shown"], canvas_x, canvas_w, cx, w,
         int(m["row1_x"]), int(m["tools_x"])))
PYEOF
}

# Preview, light, default text, real image,
# 860 wide: exact 600 box centred on canvas.
rm -f "$CFG/metrics.toml"
start_session light
start_preview 210,60,860,600 a-lake.png
shot preview-light.png
check_empty preview-light exact 0
stop_app

# Light, font_size 17, corrupt image, 860
# wide exact; real resize to narrow 700
# bounded; real clicks: search field typed,
# Sidebar toggle (canvas full width, 600 box
# exact again), Sidebar back on.
printf 'font_size = 17.0\n' > "$CFG/metrics.toml"
start_preview 210,60,860,600 c-broken.png
shot preview-light-large-empty.png
check_empty preview-light-large-empty exact 1
resize_preview 700
shot preview-light-large-narrow-empty.png
check_empty preview-light-large-narrow-empty bounded 1
click_rel 126 60 1
xdotool type --delay 5 "lake"
sleep 1
# Sidebar button at narrow 700: row1 cluster
# 386..690, Sidebar is the 5th button; click
# from the logged geometry via its centre
# estimate (bounded widths keep it reachable).
python3 - "$TMPDIR/preview.log" > "$TMPDIR/sidebar_xy" <<'PYEOF'
import re, sys
rows = [dict(re.findall(r"(\w+)=(-?\w+)", l))
        for l in open(sys.argv[1], errors="replace")
        if l.startswith("PREVIEW_EMPTY ")]
m = rows[-1]
# Sidebar centre: row1_x + Fit+100%+minus+plus
# bounded widths + gaps, approximated from the
# cluster span (exact centre not needed, the
# button is wide).
x = int(m["sb_x"]) + int(m["sb_w"]) // 2
print(x)
PYEOF
SBX=$(cat "$TMPDIR/sidebar_xy")
click_rel "$SBX" 24 1
shot preview-light-large-narrow-actions.png
check_empty preview-light-large-narrow-actions hidden 1
echo "GUI_PREVIEW_CLICKS_OK"
stop_app

# Light, font_size 17, real image at narrow
# 700: bounded toolbar neighbours, image
# inside the canvas; next button click pages
# to the second image.
start_preview 290,60,700,600 a-lake.png
shot preview-light-large-narrow.png
check_empty preview-light-large-narrow bounded 0
click_rel 668 24 1
wait_log "$TMPDIR/preview.log" "PREVIEW_PAGE page=2" "next did not page"
echo "GUI_PREVIEW_NEXT_OK"
stop_app
stop_session

# Dark, font_size 17, corrupt image, narrow
# 700 bounded, then real resize to 860 exact.
start_session dark
start_preview 290,60,700,600 c-broken.png
shot preview-dark-large-narrow-empty.png
check_empty preview-dark-large-narrow-empty bounded 1
resize_preview 860
shot preview-dark-large-empty.png
check_empty preview-dark-large-empty exact 1
stop_app
rm -f "$CFG/metrics.toml"
stop_session

# Dark, default text, real image, 860 exact.
start_session dark
start_preview 210,60,860,600 b-hill.png
shot preview-dark.png
check_empty preview-dark exact 0
stop_app
stop_session

python3 - <<'PYEOF' || fail "screenshots missing/identical"
import glob, hashlib
files = sorted(glob.glob("docs/screenshots/v0.0.193/*.png"))
assert len(files) == 8, files
hashes = {hashlib.md5(open(f, "rb").read()).hexdigest() for f in files}
assert len(hashes) == 8, "duplicate screenshots"
print("V193_SHOTS_OK", len(files))
PYEOF
python3 scripts/audit-broken-spaces.py "$OUT" || fail "broken spaces audit"
echo "V193_PROOF_OK"
