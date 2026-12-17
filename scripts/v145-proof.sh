#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# v145-proof.sh — v0.0.145 proof: Voice Notes
# status lines boxed (the last unbounded
# draw_text in the app).
#
# Audit: draw_body painted the Recording line,
# "No microphone found — playback only", the
# device label (all at x=24), the trim range
# label at x=146 and "Waveform available for
# PCM WAV memos" at x=24 unbounded via
# draw_text, so at larger customised text
# sizes / narrow widths they ran past the
# window edge, and the trim label could run
# under the Save Copy button fixed at x=330.
# v0.0.145 ellipsises the x=24 lines into the
# width left after the spacing_lg right margin
# (max_w=720 at the default 760-wide window,
# 280 at 320 wide) and the trim label into the
# smaller of that margin bound and the space
# before Save Copy less the spacing_sm gap
# (176 default, 158 at 320 wide), ink at the
# same origins (voice_lines_geometry).
#
# Deterministic gate: GUI under Xvfb, seeded
# scratch HOME with one non-PCM memo (peaks
# empty, so the waveform line shows; no mic in
# the sandbox, so the No-microphone line
# shows), real session + real markhor-voicememos;
# Trim… clicked for real so the trim label
# shows. Geometry checked arithmetically from
# the VOICEMEMOS_LINES log (which measures
# every canonical line, including the
# Recording/device lines this machine cannot
# show) at the default text size and at
# font_size 17 (light + dark captures in
# docs/screenshots/v0.0.145/), then a real
# resize to 320 wide proves both bounds cap
# inside the margin. PID-scoped cleanup.
set -e
cd "$(dirname "$0")/.."
export PATH="$HOME/.cargo/bin:$PWD/target/apt-tools/root/usr/bin:$PATH"
export LD_LIBRARY_PATH="$PWD/target/apt-tools/root/usr/lib/x86_64-linux-gnu${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}"
export CARGO_BUILD_JOBS=2 LIBRARY_PATH="$PWD/tools/lib"
export TMPDIR="$PWD/target/tmp-build"; mkdir -p "$TMPDIR"
cargo build 2>/dev/null
cargo build --examples 2>/dev/null
export PATH="$PWD/target/debug:$PATH"
OUT=docs/screenshots/v0.0.145
mkdir -p "$OUT"; rm -f "$OUT"/*.png "$OUT"/exclusions.json
. "$(dirname "$0")/proof-common.sh"
export HOME="$PWD/target/v145-home-$RUN_ID"
export TMPDIR="$PWD/target/v145-tmp-$RUN_ID"
rm -rf "$HOME" "$TMPDIR"
mkdir -p "$HOME/.config/markhor" "$HOME/Desktop" "$HOME/Documents" \
  "$HOME/Downloads" "$HOME/Pictures" "$HOME/Music" \
  "$HOME/.local/share/markhor/memos" \
  "$HOME/.local/share/applications" "$TMPDIR"
printf 'comp_mode = "on"\n' > "$HOME/.config/markhor/wm.toml"
# One non-PCM memo: listed + auto-selected,
# peaks empty so the waveform line paints.
printf 'not audio' > "$HOME/.local/share/markhor/memos/Fixture Memo.mp3"
echo "V145_SEED_OK memos=1 pcm=0"
export XDG_RUNTIME_DIR="$TMPDIR/run"; mkdir -p "$XDG_RUNTIME_DIR"; chmod 700 "$XDG_RUNTIME_DIR"
export SDL_AUDIODRIVER=dummy

fail() {
    echo "V145_FAIL: $1"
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
    if [ -z "${V145_KEEP:-}" ]; then
        rm -rf "$LOCKDIR" "$HOME" "$TMPDIR" 2>/dev/null || true
    else
        echo "V145_KEEP tmp=$TMPDIR home=$HOME"
        rm -rf "$LOCKDIR" 2>/dev/null || true
    fi
}
trap cleanup EXIT

Xvfb $DISP -screen 0 1280x800x24 >/dev/null 2>&1 &
_XV=$!; sleep 1; export DISPLAY=$DISP
eval "$(dbus-daemon --session --fork --print-address=1 --print-pid=1 | awk 'NR==1{print "DBUS_SESSION_BUS_ADDRESS="$1} NR==2{print "DBUS_PID="$1}')"
export DBUS_SESSION_BUS_ADDRESS

check_lines() { # $1 mode-tag, $2 default|large|narrow, $3 font_size_x10, $4 width
    python3 - "$TMPDIR/voicememos.log" "$2" "$3" "$4" <<'PYEOF' || fail "voice lines geometry ($1 $2)"
import re, sys
rows = []
for l in open(sys.argv[1], errors="replace"):
    if l.startswith("VOICEMEMOS_LINES "):
        rows.append(dict((k, int(v)) for k, v in
                         re.findall(r"(\w+)=(-?\d+)", l)))
rows = [r for r in rows
        if r.get("font_size_x10") == int(sys.argv[3])
        and r.get("w") == int(sys.argv[4])]
assert rows, "no VOICEMEMOS_LINES line font_size_x10=%s w=%s" % (sys.argv[3], sys.argv[4])
m = rows[-1]
w = int(sys.argv[4])
# x=24 lines keep the spacing_lg=16 right margin;
# trim label ends a spacing_sm=8 gap before the
# Save Copy button at x=330 and inside the margin.
assert m["line_max_w"] == w - 24 - 16, m
assert 24 + m["line_max_w"] == w - 16, m
assert m["trim_max_w"] == min(330 - 8 - 146, w - 146 - 16), m
assert 146 + m["trim_max_w"] <= 330 - 8, m
assert 146 + m["trim_max_w"] <= w - 16, m
if sys.argv[2] == "default":
    # Old origins, every line fits unellipsised.
    assert (m["line_max_w"], m["trim_max_w"]) == (720, 176), m
    for k in ("rec_w", "nomic_w", "device_w", "wave_w"):
        assert m[k] <= m["line_max_w"], (k, m)
    assert m["trim_w"] <= m["trim_max_w"], m
elif sys.argv[2] == "large":
    # font_size 17: bounds unchanged at 760 wide.
    assert (m["line_max_w"], m["trim_max_w"]) == (720, 176), m
else:
    # Narrow 320 at font_size 17: both cap inside
    # the margin; the No-microphone line is the
    # one that genuinely overflowed unbounded.
    assert (m["line_max_w"], m["trim_max_w"]) == (280, 158), m
    assert m["nomic_w"] > m["line_max_w"], m
print("GUI_VOICEMEMOS_LINES_OK %s w=%d line_max_w=%d trim_max_w=%d rec_w=%d nomic_w=%d device_w=%d trim_w=%d wave_w=%d"
      % (sys.argv[2], w, m["line_max_w"], m["trim_max_w"],
         m["rec_w"], m["nomic_w"], m["device_w"],
         m["trim_w"], m["wave_w"]))
PYEOF
}

rows_of() { # $1 font_size_x10, $2 width
    grep "^VOICEMEMOS_LINES font_size_x10=$1 " "$TMPDIR/voicememos.log" 2>/dev/null \
        | grep -c " w=$2 " || true
}

wait_rows() { # $1 font, $2 width, $3 fail-tag, $4 rows-before
    i=0
    while [ $i -lt 60 ]; do
        [ "$(rows_of "$1" "$2")" -gt "$4" ] && return 0
        sleep 1; i=$((i + 1))
    done
    fail "$3"
}

run_mode() { # $1 mode, $2 shot
    printf 'mode = "%s"\n' "$1" > "$HOME/.config/markhor/theme.toml"
    rm -f "$HOME/.config/markhor/metrics.toml"
    : > "$TMPDIR/session.log"
    markhor-session >"$TMPDIR/session.log" 2>&1 &
    SES_PID=$!
    sleep 5
    grep -q "SESSION_STARTED" "$TMPDIR/session.log" || fail "session did not start ($1)"
    : > "$TMPDIR/voicememos.log"
    MARKHOR_VOICEMEMOS_GEOMETRY=170,110,760,540 \
      markhor-voicememos >"$TMPDIR/voicememos.log" 2>&1 &
    VM_PID=$!
    i=0
    while [ $i -lt 30 ]; do
        grep -q "VOICEMEMOS_READY" "$TMPDIR/voicememos.log" && break
        sleep 1; i=$((i + 1))
    done
    grep -q "VOICEMEMOS_READY device=none" "$TMPDIR/voicememos.log" \
      || fail "voicememos did not start no-mic ($1)"
    MWID=$(xdotool search --class Markhor-voicememos | head -1)
    [ -n "$MWID" ] || MWID=$(xdotool search --class markhor-voicememos | head -1)
    [ -n "$MWID" ] || MWID=$(xdotool search --name "Voice Notes" | head -1)
    [ -n "$MWID" ] || fail "voicememos window not found ($1)"
    WX=$(xwininfo -id "$MWID" | awk '/Absolute upper-left X/ {print $4}')
    WY=$(xwininfo -id "$MWID" | awk '/Absolute upper-left Y/ {print $4}')
    echo "VOICEMEMOS_WINDOW x=$WX y=$WY w=760 ($1)"
    # Trim button at 24,128, 110 wide: centre
    # 79,141. Entering trim mode paints the trim
    # range label beside Save Copy.
    xdotool mousemove $((WX + 79)) $((WY + 141)) click 1
    i=0
    while [ $i -lt 30 ]; do
        grep -q "VOICEMEMOS_TRIM_MODE on=true" "$TMPDIR/voicememos.log" && break
        sleep 1; i=$((i + 1))
    done
    grep -q "VOICEMEMOS_TRIM_MODE on=true" "$TMPDIR/voicememos.log" \
      || fail "trim mode did not engage ($1)"
    sleep 1
    check_lines "$1" default 110 760
    # Larger text size: same bounds, lines still
    # inside them; capture.
    before=$(rows_of 170 760)
    printf 'font_size = 17.0\n' > "$HOME/.config/markhor/metrics.toml"
    wait_rows 170 760 "voice lines geometry not logged ($1 large)" "$before"
    sleep 1
    check_lines "$1" large 170 760
    sh scripts/ov-capture.sh "$OUT/$2" || fail "capture ($1)"
    # Real resize to 320 wide: both bounds cap
    # inside the spacing_lg margin.
    before=$(rows_of 170 320)
    xdotool windowsize "$MWID" 320 540; sleep 1
    wait_rows 170 320 "voice lines geometry not logged ($1 narrow)" "$before"
    sleep 1
    check_lines "$1" narrow 170 320
    kill_pid "$VM_PID"; VM_PID=""; sleep 0.5
    stop_session
}

run_mode light "light-voicememos-lines.png"
run_mode dark "dark-voicememos-lines.png"

python3 - <<'PYEOF' || fail "screenshots missing/identical"
import glob, hashlib
files = sorted(glob.glob("docs/screenshots/v0.0.145/*.png"))
assert len(files) == 2, files
hashes = {hashlib.md5(open(f, "rb").read()).hexdigest() for f in files}
assert len(hashes) == 2, "duplicate screenshots"
print("V145_SHOTS_OK", len(files))
PYEOF
python3 scripts/audit-broken-spaces.py "$OUT" || fail "broken spaces audit"
echo "V145_PROOF_OK"
