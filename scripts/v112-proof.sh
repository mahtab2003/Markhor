#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# v112-proof.sh — v0.0.112 proof: Files Get Info
# (single) Open With app-name rows never run past
# their row / the window edge.
#
# Audit: draw_info painted each Open With app name
# unbounded via draw_text_vcenter at x=136 in the
# 300-wide row ending at 420 (440-wide window), so
# an app with a long .desktop Name ran past the row
# and window edge (the selection highlight behind
# it was already boxed). v0.0.112 measures the
# label (checkmark default prefix included) and
# ellipsises it via draw_text_box_vcenter into the
# width left after the spacing_lg right margin
# inside the row (max_w=268 at the default tokens);
# a short name paints unchanged, ink still
# vertically centred and left-aligned.
#
# Deterministic gate: GUI under Xvfb, seeded scratch
# HOME with a text file and two fake text/plain
# handlers in ~/.local/share/applications sorting
# first in the chooser: "Aaa" (short, unchanged) and
# an 88-char "Aardvark ..." name set as the
# mimeapps default (checkmark prefix, ellipsised;
# geometry checked arithmetically from the
# FILES_INFO_OW_NAME log, light + dark captures
# docs/screenshots/v0.0.112/). PID-scoped cleanup.
set -e
cd "$(dirname "$0")/.."
export PATH="$HOME/.cargo/bin:$PWD/target/apt-tools/root/usr/bin:$PATH"
export LD_LIBRARY_PATH="$PWD/target/apt-tools/root/usr/lib/x86_64-linux-gnu${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}"
export CARGO_BUILD_JOBS=2 LIBRARY_PATH="$PWD/tools/lib"
export TMPDIR="$PWD/target/tmp-build"; mkdir -p "$TMPDIR"
cargo build 2>/dev/null
cargo build --examples 2>/dev/null
export PATH="$PWD/target/debug:$PATH"
OUT=docs/screenshots/v0.0.112
mkdir -p "$OUT"; rm -f "$OUT"/*.png "$OUT"/exclusions.json
. "$(dirname "$0")/proof-common.sh"
export HOME="$PWD/target/v112-home-$RUN_ID"
export TMPDIR="$PWD/target/v112-tmp-$RUN_ID"
rm -rf "$HOME" "$TMPDIR"
mkdir -p "$HOME/.config/markhor" "$HOME/Desktop" "$HOME/Documents" \
  "$HOME/Downloads" "$HOME/Pictures" "$HOME/Music" \
  "$HOME/.local/share/markhor" "$HOME/work" "$TMPDIR"
printf 'comp_mode = "on"\n' > "$HOME/.config/markhor/wm.toml"
mkdir -p "$HOME/.local/share/applications"
python3 - "$HOME" <<'PYEOF'
import os, sys
home = sys.argv[1]
open(os.path.join(home, "work", "note.txt"), "w").write("open with proof\n")
long_name = ("Aardvark Extraordinarily Long Document Editor "
             "Application Name For Proof Purposes Always")
assert len(long_name) == 88, len(long_name)
def desktop(fname, name):
    with open(os.path.join(home, ".local", "share",
                           "applications", fname), "w") as f:
        f.write("[Desktop Entry]\nType=Application\n"
                "Name=%s\nExec=/bin/true %%f\n"
                "MimeType=text/plain;\n" % name)
desktop("aaa.desktop", "Aaa")
desktop("aardvark-long.desktop", long_name)
with open(os.path.join(home, ".config", "mimeapps.list"), "w") as f:
    f.write("[Default Applications]\n"
            "text/plain=aardvark-long.desktop;\n")
print("V112_SEED_OK long_chars=%d short=3" % len(long_name))
PYEOF
export XDG_RUNTIME_DIR="$TMPDIR/run"; mkdir -p "$XDG_RUNTIME_DIR"; chmod 700 "$XDG_RUNTIME_DIR"
export SDL_AUDIODRIVER=dummy
fail() {
    echo "V112_FAIL: $1"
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
    if [ -z "${V112_KEEP:-}" ]; then
        rm -rf "$LOCKDIR" "$HOME" "$TMPDIR" 2>/dev/null || true
    else
        echo "V112_KEEP tmp=$TMPDIR home=$HOME"
        rm -rf "$LOCKDIR" 2>/dev/null || true
    fi
}
trap cleanup EXIT

Xvfb $DISP -screen 0 1280x800x24 >/dev/null 2>&1 &
_XV=$!; sleep 1; export DISPLAY=$DISP
eval "$(dbus-daemon --session --fork --print-address=1 --print-pid=1 | awk 'NR==1{print "DBUS_SESSION_BUS_ADDRESS="$1} NR==2{print "DBUS_PID="$1}')"
export DBUS_SESSION_BUS_ADDRESS

check_ow() { # $1 mode-tag
    python3 - "$TMPDIR/files.log" <<'PYEOF' || fail "open-with geometry ($1)"
import re, sys
rows = []
for l in open(sys.argv[1]):
    if l.startswith("FILES_INFO_OW_NAME "):
        rows.append(dict((k, int(v)) for k, v in
                         re.findall(r"(\w+)=(-?\d+)", l)))
assert rows, "no FILES_INFO_OW_NAME line"
for m in rows:
    assert m["x"] == 136 and m["iw"] == 440 and m["row_end"] == 420, m
    # Box ends a spacing_lg (16) margin inside the row.
    assert m["x"] + m["max_w"] <= m["row_end"] - 16 + 1, m
    assert m["x"] + m["max_w"] <= m["iw"] - 16 + 1, m
# Seeded long default: 88-char Name + checkmark prefix
# = 90 chars, ellipsised into the box.
long_rows = [m for m in rows if m["chars"] == 90 and m["default"] == 1]
assert long_rows, rows
assert long_rows[-1]["line_w"] > long_rows[-1]["max_w"], long_rows[-1]
# Seeded short name: 3 chars, fits, unchanged.
short_rows = [m for m in rows if m["chars"] == 3 and m["default"] == 0]
assert short_rows, rows
assert short_rows[-1]["line_w"] <= short_rows[-1]["max_w"], short_rows[-1]
print("GUI_INFO_OW_NAME_OK long_w=%d max_w=%d short_w=%d x=136 iw=440"
      % (long_rows[-1]["line_w"], long_rows[-1]["max_w"],
         short_rows[-1]["line_w"]))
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
      || fail "get info $3 items ($1 $2)"
    PWID=$(xdotool search --class markhor-files-info | head -1)
    [ -n "$PWID" ] || PWID=$(xdotool search --name "^Get Info\$" | head -1)
    [ -n "$PWID" ] || fail "info window not found ($1 $2)"
    WX=$(xwininfo -id "$PWID" | awk '/Absolute upper-left X/ {print $4}')
    WY=$(xwininfo -id "$PWID" | awk '/Absolute upper-left Y/ {print $4}')
    echo "INFO_WINDOW x=$WX y=$WY items=$3"
    sleep 1
}

run_mode() { # $1 mode, $2 shot
    printf 'mode = "%s"\n' "$1" > "$HOME/.config/markhor/theme.toml"
    : > "$TMPDIR/session.log"
    markhor-session >"$TMPDIR/session.log" 2>&1 &
    SES_PID=$!
    sleep 5
    grep -q "SESSION_STARTED" "$TMPDIR/session.log" || fail "session did not start ($1)"
    # Open With rows: long default ellipsised, short
    # name unchanged, both in the same chooser.
    open_info "$1" work 1
    check_ow "$1"
    sh scripts/ov-capture.sh "$OUT/$2" || fail "capture ($1)"
    kill_pid "$FIL_PID"; FIL_PID=""; sleep 0.5
    stop_session
}

run_mode light "light-files-info-openwith.png"
run_mode dark "dark-files-info-openwith.png"

python3 - <<'PYEOF' || fail "screenshots missing/identical"
import glob, hashlib
files = sorted(glob.glob("docs/screenshots/v0.0.112/*.png"))
assert len(files) == 2, files
hashes = {hashlib.md5(open(f, "rb").read()).hexdigest() for f in files}
assert len(hashes) == 2, "duplicate screenshots"
print("V112_SHOTS_OK", len(files))
PYEOF
python3 scripts/audit-broken-spaces.py "$OUT" || fail "broken spaces audit"
echo "V112_PROOF_OK"
