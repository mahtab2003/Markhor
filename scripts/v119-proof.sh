#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# v119-proof.sh — v0.0.119 proof: Voice Notes
# status line never runs past the window edge.
#
# Audit: draw_body painted the status line
# unbounded via draw_text at (24, h - 24); the
# line carries the memo name ("Playing <name>",
# "Deleted <name>"), the exported path and error
# text, so a long name/path ran past the edge.
# v0.0.119 measures the line and ellipsises it
# via draw_text_box into the width left after
# the spacing_lg right margin (max_w=720 at the
# default 760-wide window, x=24, ending 16
# before the edge); a short status paints
# unchanged, ink at the same origin.
#
# Deterministic gate: GUI under Xvfb, seeded
# scratch HOME with one memo whose name is
# 139 chars; clicking its Delete button sets
# the 147-char "Deleted <name>" status
# (ellipsised), and a short-named memo gives
# the 20-char line (unchanged), light + dark;
# geometry checked arithmetically from the
# VOICEMEMOS_STATUS log, captures
# docs/screenshots/v0.0.119/. PID-scoped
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
OUT=docs/screenshots/v0.0.119
mkdir -p "$OUT"; rm -f "$OUT"/*.png "$OUT"/exclusions.json
. "$(dirname "$0")/proof-common.sh"
export HOME="$PWD/target/v119-home-$RUN_ID"
export TMPDIR="$PWD/target/v119-tmp-$RUN_ID"
rm -rf "$HOME" "$TMPDIR"
mkdir -p "$HOME/.config/markhor" "$HOME/Desktop" "$HOME/Documents" \
  "$HOME/Downloads" "$HOME/Pictures" "$HOME/Music" \
  "$HOME/.local/share/markhor" "$TMPDIR"
printf 'comp_mode = "on"\n' > "$HOME/.config/markhor/wm.toml"
export XDG_RUNTIME_DIR="$TMPDIR/run"; mkdir -p "$XDG_RUNTIME_DIR"; chmod 700 "$XDG_RUNTIME_DIR"
export SDL_AUDIODRIVER=dummy

fail() {
    echo "V119_FAIL: $1"
    tail -20 "$TMPDIR/session.log" 2>/dev/null || true
    tail -30 "$TMPDIR/voicememos.log" 2>/dev/null || true
    exit 1
}
kill_pid() { [ -n "${1:-}" ] && kill "$1" 2>/dev/null || true; }
stop_session() {
    if [ -n "${SES_PID:-}" ]; then
        for c in $(pgrep -P "$SES_PID" 2>/dev/null || true); do kill_pid "$c"; done
        kill_pid "$SES_PID"; SES_PID=""
    fi
    kill_pid "${VM_PID:-}"; VM_PID=""
    sleep 1
}
cleanup() {
    stop_session
    kill_pid "${_XV:-}"; kill_pid "${DBUS_PID:-}"
    if [ -z "${V119_KEEP:-}" ]; then
        rm -rf "$LOCKDIR" "$HOME" "$TMPDIR" 2>/dev/null || true
    else
        echo "V119_KEEP tmp=$TMPDIR home=$HOME"
        rm -rf "$LOCKDIR" 2>/dev/null || true
    fi
}
trap cleanup EXIT

Xvfb $DISP -screen 0 1280x800x24 >/dev/null 2>&1 &
_XV=$!; sleep 1; export DISPLAY=$DISP
eval "$(dbus-daemon --session --fork --print-address=1 --print-pid=1 | awk 'NR==1{print "DBUS_SESSION_BUS_ADDRESS="$1} NR==2{print "DBUS_PID="$1}')"
export DBUS_SESSION_BUS_ADDRESS

seed_memo() { # $1 name-kind (long|short)
    python3 - "$1" <<'PYEOF' || fail "seed memo ($1)"
import os, struct, sys
if sys.argv[1] == "long":
    name = ("Extraordinarily Long Fixture Memo Name That Keeps "
            "Going And Going Across The Whole Status Line And "
            "Well Past The Window Edge Of Voice Notes")
    assert len(name) == 139, len(name)
else:
    name = "Fixture Memo"
base = os.path.join(os.environ["HOME"], ".local/share/markhor/memos")
os.makedirs(base, exist_ok=True)
for f in os.listdir(base):
    os.remove(os.path.join(base, f))
# Minimal 16-bit mono 8 kHz PCM WAV, 1 s.
rate, frames = 8000, 8000
data = b"".join(struct.pack("<h", ((i % 80) - 40) * 400)
                for i in range(frames))
wav = (b"RIFF" + struct.pack("<I", 36 + len(data)) + b"WAVEfmt " +
       struct.pack("<IHHIIHH", 16, 1, 1, rate, rate * 2, 2, 16) +
       b"data" + struct.pack("<I", len(data)) + data)
with open(os.path.join(base, name + ".wav"), "wb") as f:
    f.write(wav)
print("V119_SEED_OK kind=%s name_chars=%d" % (sys.argv[1], len(name)))
PYEOF
}

check_status() { # $1 mode-tag, $2 name-kind
    python3 - "$TMPDIR/voicememos.log" "$2" <<'PYEOF' || fail "status geometry ($1 $2)"
import re, sys
rows = []
for l in open(sys.argv[1]):
    if l.startswith("VOICEMEMOS_STATUS "):
        rows.append(dict((k, int(v)) for k, v in
                         re.findall(r"(\w+)=(-?\d+)", l)))
assert rows, "no VOICEMEMOS_STATUS line"
m = rows[-1]
assert m["x"] == 24 and m["w"] == 760, m
# Box ends a spacing_lg (16) margin before edge.
assert m["x"] + m["max_w"] <= m["w"] - 16 + 1, m
if sys.argv[2] == "long":
    # Deleted 139-char memo name, ellipsised.
    assert m["chars"] == 147, m
    assert m["line_w"] > m["max_w"], m
else:
    # Short deleted name fits, unchanged.
    assert m["chars"] == 20, m
    assert m["line_w"] <= m["max_w"], m
print("GUI_VOICEMEMOS_STATUS_OK kind=%s line_w=%d max_w=%d x=24 w=760"
      % (sys.argv[2], m["line_w"], m["max_w"]))
PYEOF
}

run_mode() { # $1 mode, $2 shot (or -), $3 name-kind
    printf 'mode = "%s"\n' "$1" > "$HOME/.config/markhor/theme.toml"
    seed_memo "$3"
    : > "$TMPDIR/session.log"
    markhor-session >"$TMPDIR/session.log" 2>&1 &
    SES_PID=$!
    sleep 5
    grep -q "SESSION_STARTED" "$TMPDIR/session.log" || fail "session did not start ($1)"
    : > "$TMPDIR/voicememos.log"
    MARKHOR_VOICEMEMOS_GEOMETRY=170,110,760,540 markhor-voicememos >"$TMPDIR/voicememos.log" 2>&1 &
    VM_PID=$!
    i=0
    while [ $i -lt 30 ]; do
        grep -q "VOICEMEMOS_READY" "$TMPDIR/voicememos.log" && break
        sleep 1; i=$((i + 1))
    done
    grep -q "VOICEMEMOS_READY" "$TMPDIR/voicememos.log" \
      || fail "voicememos did not start ($1)"
    MWID=$(xdotool search --class Markhor-voicememos | head -1)
    [ -n "$MWID" ] || MWID=$(xdotool search --class markhor-voicememos | head -1)
    [ -n "$MWID" ] || MWID=$(xdotool search --name "Voice Notes" | head -1)
    [ -n "$MWID" ] || fail "voicememos window not found ($1)"
    WX=$(xwininfo -id "$MWID" | awk '/Absolute upper-left X/ {print $4}')
    WY=$(xwininfo -id "$MWID" | awk '/Absolute upper-left Y/ {print $4}')
    echo "VOICEMEMOS_WINDOW x=$WX y=$WY kind=$3"
    # First (only) memo row: list_y=162, Delete
    # button at w-150=610, y+9=171, 110 wide.
    # Clicking it sets "Deleted <name>".
    xdotool mousemove $((WX + 665)) $((WY + 184)) click 1
    i=0
    while [ $i -lt 30 ]; do
        grep -q "VOICEMEMOS_STATUS .*chars=147" "$TMPDIR/voicememos.log" && break
        grep -q "VOICEMEMOS_STATUS .*chars=20" "$TMPDIR/voicememos.log" && break
        sleep 1; i=$((i + 1))
    done
    sleep 1
    check_status "$1" "$3"
    if [ "$2" != "-" ]; then
        sh scripts/ov-capture.sh "$OUT/$2" || fail "capture ($1)"
    fi
    kill_pid "$VM_PID"; VM_PID=""; sleep 0.5
    stop_session
}

run_mode light "light-voicememos-status.png" long
run_mode light "-" short
run_mode dark "dark-voicememos-status.png" long
run_mode dark "-" short

python3 - <<'PYEOF' || fail "screenshots missing/identical"
import glob, hashlib
files = sorted(glob.glob("docs/screenshots/v0.0.119/*.png"))
assert len(files) == 2, files
hashes = {hashlib.md5(open(f, "rb").read()).hexdigest() for f in files}
assert len(hashes) == 2, "duplicate screenshots"
print("V119_SHOTS_OK", len(files))
PYEOF
python3 scripts/audit-broken-spaces.py "$OUT" || fail "broken spaces audit"
echo "V119_PROOF_OK"
