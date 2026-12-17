#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# v110-proof.sh — v0.0.110 proof: Files Get Info
# (multi) header "size · kinds" line never runs past
# the window edge.
#
# Audit: draw_info_multi painted that line unbounded
# via draw_text at x=100 in the 440-wide window, so a
# selection spanning many kinds ran straight past the
# edge (the "N items" title above and the Kind row
# below were already boxed). v0.0.110 measures the
# line and ellipsises it into the width left after
# the spacing_lg right margin (max_w=324 at the
# default tokens); a short line paints unchanged.
#
# Deterministic gate: GUI under Xvfb, seeded scratch
# HOME with 16 files of 16 distinct kinds (header
# line far wider than the box: ellipsised, geometry
# checked arithmetically from the
# FILES_INFO_MULTI_HEADER log, light + dark captures
# docs/screenshots/v0.0.110/) and a 2-file single-kind
# folder (short line, line_w <= max_w, unchanged).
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
OUT=docs/screenshots/v0.0.110
mkdir -p "$OUT"; rm -f "$OUT"/*.png "$OUT"/exclusions.json
. "$(dirname "$0")/proof-common.sh"
export HOME="$PWD/target/v110-home-$RUN_ID"
export TMPDIR="$PWD/target/v110-tmp-$RUN_ID"
rm -rf "$HOME" "$TMPDIR"
mkdir -p "$HOME/.config/markhor" "$HOME/Desktop" "$HOME/Documents" \
  "$HOME/Downloads" "$HOME/Pictures" "$HOME/Music" \
  "$HOME/.local/share/markhor" "$HOME/work" "$HOME/short" "$TMPDIR"
printf 'comp_mode = "on"\n' > "$HOME/.config/markhor/wm.toml"
python3 - "$HOME" <<'PYEOF'
import os, sys
home = sys.argv[1]
exts = ["png", "jpg", "gif", "bmp", "webp", "pdf", "txt", "md",
        "mp3", "mp4", "zip", "docx", "xlsx", "pptx", "csv", "json"]
for i, ext in enumerate(exts):
    open(os.path.join(home, "work", "kind%02d.%s" % (i, ext)), "w").write("kinds proof\n")
for name in ["one.txt", "two.txt"]:
    open(os.path.join(home, "short", name), "w").write("short proof\n")
print("V110_SEED_OK kinds=16 short=2")
PYEOF
export XDG_RUNTIME_DIR="$TMPDIR/run"; mkdir -p "$XDG_RUNTIME_DIR"; chmod 700 "$XDG_RUNTIME_DIR"
export SDL_AUDIODRIVER=dummy
fail() {
    echo "V110_FAIL: $1"
    tail -20 "$TMPDIR/session.log" 2>/dev/null || true
    tail -30 "$TMPDIR/files.log" 2>/dev/null || true
    exit 1
}
kill_pid() { [ -n "${1:-}" ] && kill "$1" 2>/dev/null || true; }
stop_session() {
    if [ -n "${SES_PID:-}" ]; then
        for c in $(pgrep -P "$SES_PID" 2>/dev/null || true); do kill_pid "$c"; done
        kill_pid "$SES_PID"; SES_PID=""
    fi
    kill_pid "${FIL_PID:-}"; FIL_PID=""
    sleep 1
}
cleanup() {
    stop_session
    kill_pid "${_XV:-}"; kill_pid "${DBUS_PID:-}"
    if [ -z "${V110_KEEP:-}" ]; then
        rm -rf "$LOCKDIR" "$HOME" "$TMPDIR" 2>/dev/null || true
    else
        echo "V110_KEEP tmp=$TMPDIR home=$HOME"
        rm -rf "$LOCKDIR" 2>/dev/null || true
    fi
}
trap cleanup EXIT

Xvfb $DISP -screen 0 1280x800x24 >/dev/null 2>&1 &
_XV=$!; sleep 1; export DISPLAY=$DISP
eval "$(dbus-daemon --session --fork --print-address=1 --print-pid=1 | awk 'NR==1{print "DBUS_SESSION_BUS_ADDRESS="$1} NR==2{print "DBUS_PID="$1}')"
export DBUS_SESSION_BUS_ADDRESS

check_header() { # $1 mode-tag $2 expect: ellipsised|short $3 items
    python3 - "$TMPDIR/files.log" "$2" "$3" <<'PYEOF' || fail "header geometry ($1 $2)"
import re, sys
lines = [l for l in open(sys.argv[1]) if l.startswith("FILES_INFO_MULTI_HEADER ")]
assert lines, "no FILES_INFO_MULTI_HEADER line"
m = dict(re.findall(r"(\w+)=(-?\d+)", lines[-1]))
items, lw, mw, x, iw = (int(m[k]) for k in ("items", "line_w", "max_w", "x", "iw"))
assert items == int(sys.argv[3]), (items, sys.argv[3])
assert x == 100 and iw == 440, (x, iw)
# Box ends a spacing_lg (16) margin inside the window.
assert x + mw <= iw - 16 + 1, (x, mw, iw)
expect = sys.argv[2]
if expect == "ellipsised":
    assert lw > mw, (lw, mw)
else:
    assert lw <= mw, (lw, mw)
print("GUI_INFO_HEADER_OK %s items=%d line_w=%d max_w=%d x=%d iw=%d"
      % (expect, items, lw, mw, x, iw))
PYEOF
}

open_info() { # $1 mode $2 dir $3 count
    : > "$TMPDIR/files.log"
    MARKHOR_FILES_GEOMETRY=110,70,980,680 markhor-files "$HOME/$2" >"$TMPDIR/files.log" 2>&1 &
    FIL_PID=$!
    sleep 3
    grep -q "FILES_READY" "$TMPDIR/files.log" || fail "files did not start ($1 $2)"
    PWID=$(xdotool search --class markhor-files | head -1)
    [ -n "$PWID" ] || PWID=$(xdotool search --name "^$2\$" | head -1)
    [ -n "$PWID" ] || fail "files window not found ($1 $2)"
    FX=$(xwininfo -id "$PWID" | awk '/Absolute upper-left X/ {print $4}')
    FY=$(xwininfo -id "$PWID" | awk '/Absolute upper-left Y/ {print $4}')
    xdotool mousemove $(($FX + 270)) $(($FY + 210)) click 1; sleep 1
    xdotool key ctrl+a; sleep 1
    grep -q "^FILES_SELECT_ALL count=$3\$" "$TMPDIR/files.log" \
      || fail "select all $3 ($1 $2): $(grep '^FILES_SELECT_ALL ' "$TMPDIR/files.log" | tail -1)"
    xdotool key ctrl+i; sleep 1.5
    grep -q "FILES_INFO path=.* items=$3" "$TMPDIR/files.log" \
      || fail "get info multi $3 items ($1 $2)"
    PWID=$(xdotool search --class markhor-files-info | head -1)
    [ -n "$PWID" ] || PWID=$(xdotool search --name "^Get Info\$" | head -1)
    [ -n "$PWID" ] || fail "info window not found ($1 $2)"
    WX=$(xwininfo -id "$PWID" | awk '/Absolute upper-left X/ {print $4}')
    WY=$(xwininfo -id "$PWID" | awk '/Absolute upper-left Y/ {print $4}')
    echo "INFO_MULTI_WINDOW x=$WX y=$WY items=$3"
    sleep 1
}

run_mode() { # $1 mode, $2 shot
    printf 'mode = "%s"\n' "$1" > "$HOME/.config/markhor/theme.toml"
    : > "$TMPDIR/session.log"
    markhor-session >"$TMPDIR/session.log" 2>&1 &
    SES_PID=$!
    sleep 5
    grep -q "SESSION_STARTED" "$TMPDIR/session.log" || fail "session did not start ($1)"
    # Many kinds: header line ellipsised inside the box.
    open_info "$1" work 16
    check_header "$1" ellipsised 16
    sh scripts/ov-capture.sh "$OUT/$2" || fail "capture ($1)"
    kill_pid "$FIL_PID"; FIL_PID=""; sleep 1
    # Short single-kind selection: line unchanged.
    open_info "$1" short 2
    check_header "$1" short 2
    kill_pid "$FIL_PID"; FIL_PID=""; sleep 0.5
    stop_session
}

run_mode light "light-files-info-header.png"
run_mode dark "dark-files-info-header.png"

python3 - <<'PYEOF' || fail "screenshots missing/identical"
import glob, hashlib
files = sorted(glob.glob("docs/screenshots/v0.0.110/*.png"))
assert len(files) == 2, files
hashes = {hashlib.md5(open(f, "rb").read()).hexdigest() for f in files}
assert len(hashes) == 2, "duplicate screenshots"
print("V110_SHOTS_OK", len(files))
PYEOF
python3 scripts/audit-broken-spaces.py "$OUT" || fail "broken spaces audit"
echo "V110_PROOF_OK"
