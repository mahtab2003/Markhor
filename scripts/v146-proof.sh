#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# v146-proof.sh — v0.0.146 proof: Music
# now-playing lines boxed (no-backend /
# elapsed / Volume / Equaliser preset).
#
# Audit (measured ink, Inter): the player bar
# painted the no-backend line at px=248, the
# elapsed clock at px, "Volume N%" at
# bx=px+pw-250 and the EQ preset name at
# ex+spacing_lg+92 unbounded via draw_text.
# At the default text size "Volume 100%"
# (85 px) already ran 1 px under the volume
# slider fixed at bx+84 with no gap; at
# font_size 17 the no-backend line is 519 px
# (past a 760-wide window's edge), the
# elapsed clock "59:59 / 59:59" 115 px (under
# Shuffle fixed at px+96), "Volume 100%"
# 126 px (42 px under the slider) and the
# "Equaliser" heading 113 px, so the preset
# name overlapped the heading ink by 21 px.
# v0.0.146 ellipsises every line into a
# derived bound and moves the neighbours
# instead of truncating canonical labels:
# Shuffle/Repeat/EQ shift right for the
# elapsed clock, the slider shifts right of
# "Volume 100%" (the volume block shifting
# left if needed), the preset name starts
# after the measured heading
# (music_lines_geometry / eq_lines_geometry).
# Default geometry unchanged except the
# slider, 9 px right (slider_x=719).
#
# Deterministic gate: GUI under Xvfb, seeded
# scratch HOME (one track, volume 100, Treble
# Booster preset), real session + real
# markhor-music launched with ffplay off its PATH
# so the no-backend line shows; EQ clicked
# for real so the preset line shows.
# Geometry checked arithmetically from the
# MUSIC_LINES log (which measures every
# canonical line) at the default text size
# and at font_size 17 (light + dark captures
# in docs/screenshots/v0.0.146/), then a real
# resize to 320 wide proves the bounds cap
# inside the margins. PID-scoped cleanup.
set -e
cd "$(dirname "$0")/.."
export PATH="$HOME/.cargo/bin:$PWD/target/apt-tools/root/usr/bin:$PATH"
export LD_LIBRARY_PATH="$PWD/target/apt-tools/root/usr/lib/x86_64-linux-gnu${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}"
export CARGO_BUILD_JOBS=2 LIBRARY_PATH="$PWD/tools/lib"
export TMPDIR="$PWD/target/tmp-build"; mkdir -p "$TMPDIR"
cargo build 2>/dev/null
cargo build --examples 2>/dev/null
export PATH="$PWD/target/debug:$PATH"
OUT=docs/screenshots/v0.0.146
mkdir -p "$OUT"; rm -f "$OUT"/*.png "$OUT"/exclusions.json
. "$(dirname "$0")/proof-common.sh"
export HOME="$PWD/target/v146-home-$RUN_ID"
export TMPDIR="$PWD/target/v146-tmp-$RUN_ID"
rm -rf "$HOME" "$TMPDIR"
mkdir -p "$HOME/.config/markhor" "$HOME/Desktop" "$HOME/Documents" \
  "$HOME/Downloads" "$HOME/Pictures" "$HOME/Music" \
  "$HOME/.local/share/markhor" \
  "$HOME/.local/share/applications" "$TMPDIR"
printf 'comp_mode = "on"\n' > "$HOME/.config/markhor/wm.toml"
printf 'not audio' > "$HOME/Music/Fixture Tone.mp3"
printf '{"volume":100,"eq_preset":"Treble Booster"}\n' \
  > "$HOME/.local/share/markhor/music.json"
echo "V146_SEED_OK tracks=1 volume=100 preset=treble-booster"
export XDG_RUNTIME_DIR="$TMPDIR/run"; mkdir -p "$XDG_RUNTIME_DIR"; chmod 700 "$XDG_RUNTIME_DIR"
export SDL_AUDIODRIVER=dummy

fail() {
    echo "V146_FAIL: $1"
    tail -20 "$TMPDIR/session.log" 2>/dev/null || true
    tail -30 "$TMPDIR/music.log" 2>/dev/null || true
    exit 1
}
kill_pid() { [ -n "${1:-}" ] && kill "$1" 2>/dev/null || true; }
stop_session() {
    if [ -n "${SES_PID:-}" ]; then
        for c in $(pgrep -P "$SES_PID" 2>/dev/null || true); do kill_pid "$c"; done
        kill_pid "$SES_PID"; SES_PID=""
    fi
    kill_pid "${MU_PID:-}"; MU_PID=""
    sleep 1
}
cleanup() {
    stop_session
    kill_pid "${_XV:-}"; kill_pid "${DBUS_PID:-}"
    if [ -z "${V146_KEEP:-}" ]; then
        rm -rf "$LOCKDIR" "$HOME" "$TMPDIR" 2>/dev/null || true
    else
        echo "V146_KEEP tmp=$TMPDIR home=$HOME"
        rm -rf "$LOCKDIR" 2>/dev/null || true
    fi
}
trap cleanup EXIT

Xvfb $DISP -screen 0 1280x800x24 >/dev/null 2>&1 &
_XV=$!; sleep 1; export DISPLAY=$DISP
eval "$(dbus-daemon --session --fork --print-address=1 --print-pid=1 | awk 'NR==1{print "DBUS_SESSION_BUS_ADDRESS="$1} NR==2{print "DBUS_PID="$1}')"
export DBUS_SESSION_BUS_ADDRESS

check_lines() { # $1 mode-tag, $2 default|large|narrow, $3 font_size_x10, $4 width
    python3 - "$TMPDIR/music.log" "$2" "$3" "$4" <<'PYEOF' || fail "music lines geometry ($1 $2)"
import re, sys
rows = []
for l in open(sys.argv[1], errors="replace"):
    if l.startswith("MUSIC_LINES "):
        rows.append(dict((k, int(v)) for k, v in
                         re.findall(r"(\w+)=(-?\d+)", l)))
rows = [r for r in rows
        if r.get("font_size_x10") == int(sys.argv[3])
        and r.get("w") == int(sys.argv[4])]
assert rows, "no MUSIC_LINES line font_size_x10=%s w=%s" % (sys.argv[3], sys.argv[4])
m = rows[-1]
w = int(sys.argv[4])
px, pw = 248, max(0, w - 248 - 24)
# No-backend line boxes into pw, ending at the
# spacing_xl right margin.
assert m["nobackend_max_w"] == pw, m
assert px + m["nobackend_max_w"] == w - 24 or pw == 0, m
# Elapsed ends the spacing_sm gap before
# Shuffle and inside the spacing_lg margin.
assert m["elapsed_max_w"] <= m["shuffle_off"] - 8, m
assert px + m["elapsed_max_w"] <= w - 16, m
# Volume label ends the gap before the slider;
# slider (120 token width) inside the margin
# at the widths checked here.
assert m["vol_x"] + m["vol_max_w"] + 8 == m["slider_x"], m
assert m["slider_x"] + 120 <= w - 16, m
# Preset starts after the heading ink plus the
# gap and boxes inside the panel inset.
assert m["eq_preset_off"] >= 16 + m["heading_w"] + 8 or \
    m["eq_preset_off"] == 108, m
assert m["eq_preset_off"] + m["eq_preset_max_w"] <= pw - 16 or \
    m["eq_preset_max_w"] == 0, m
if sys.argv[2] == "default":
    # Old origins; only the slider moved (9 px
    # right) so "Volume 100%" clears it.
    assert (m["nobackend_max_w"], m["elapsed_max_w"],
            m["shuffle_off"]) == (628, 88, 96), m
    assert (m["vol_x"], m["slider_x"]) == (626, 719), m
    assert m["eq_preset_off"] == 108, m
    for k, bound in (("nobackend_w", "nobackend_max_w"),
                     ("elapsed_w", "elapsed_max_w"),
                     ("volume_w", "vol_max_w"),
                     ("preset_w", "eq_preset_max_w")):
        assert m[k] <= m[bound], (k, m)
elif sys.argv[2] == "large":
    # font_size 17: neighbours moved, canonical
    # labels fit whole.
    assert m["shuffle_off"] == m["elapsed_w"] + 8, m
    assert m["elapsed_max_w"] == m["elapsed_w"], m
    assert m["vol_max_w"] == m["volume_w"], m
    assert m["slider_x"] + 120 == 876, m
    assert m["eq_preset_off"] == 16 + m["heading_w"] + 8, m
    assert m["nobackend_w"] <= m["nobackend_max_w"], m
    assert m["preset_w"] <= m["eq_preset_max_w"], m
else:
    # Narrow 320 at font_size 17: bounds cap
    # inside the margins; the no-backend line
    # is the one that genuinely overflowed.
    assert m["nobackend_max_w"] == 48, m
    assert m["nobackend_w"] > m["nobackend_max_w"], m
    assert m["elapsed_max_w"] == 56, m
    assert m["eq_preset_max_w"] == 0, m
    assert m["eq_heading_max_w"] == 16, m
print("GUI_MUSIC_LINES_OK %s w=%d nobackend=%d/%d elapsed=%d/%d shuffle_off=%d vol_x=%d volume=%d/%d slider_x=%d heading_w=%d preset_off=%d preset=%d/%d"
      % (sys.argv[2], w, m["nobackend_w"], m["nobackend_max_w"],
         m["elapsed_w"], m["elapsed_max_w"], m["shuffle_off"],
         m["vol_x"], m["volume_w"], m["vol_max_w"], m["slider_x"],
         m["heading_w"], m["eq_preset_off"],
         m["preset_w"], m["eq_preset_max_w"]))
PYEOF
}

rows_of() { # $1 font_size_x10, $2 width
    grep "^MUSIC_LINES font_size_x10=$1 " "$TMPDIR/music.log" 2>/dev/null \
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
    : > "$TMPDIR/music.log"
    # ffplay off PATH: the no-backend line shows.
    MARKHOR_MUSIC_GEOMETRY=130,90,900,580 \
      PATH="$PWD/target/debug" \
      markhor-music >"$TMPDIR/music.log" 2>&1 &
    MU_PID=$!
    i=0
    while [ $i -lt 30 ]; do
        grep -q "MUSIC_READY" "$TMPDIR/music.log" && break
        sleep 1; i=$((i + 1))
    done
    grep -q "MUSIC_READY tracks=1 backend=none" "$TMPDIR/music.log" \
      || fail "music did not start no-backend ($1)"
    MWID=$(xdotool search --class Markhor-music | head -1)
    [ -n "$MWID" ] || MWID=$(xdotool search --class markhor-music | head -1)
    [ -n "$MWID" ] || MWID=$(xdotool search --name "Music" | head -1)
    [ -n "$MWID" ] || fail "music window not found ($1)"
    WX=$(xwininfo -id "$MWID" | awk '/Absolute upper-left X/ {print $4}')
    WY=$(xwininfo -id "$MWID" | awk '/Absolute upper-left Y/ {print $4}')
    echo "MUSIC_WINDOW x=$WX y=$WY w=900 ($1)"
    # EQ button at sx+202=546, by+62=546, 44x26:
    # centre 568,559. Opening the panel paints
    # the heading + preset line.
    xdotool mousemove $((WX + 568)) $((WY + 559)) click 1
    i=0
    while [ $i -lt 30 ]; do
        grep -q "MUSIC_EQ_PANEL open=true" "$TMPDIR/music.log" && break
        sleep 1; i=$((i + 1))
    done
    grep -q "MUSIC_EQ_PANEL open=true" "$TMPDIR/music.log" \
      || fail "EQ panel did not open ($1)"
    sleep 1
    check_lines "$1" default 110 900
    # Larger text size: neighbours move, labels
    # fit whole; capture.
    before=$(rows_of 170 900)
    printf 'font_size = 17.0\n' > "$HOME/.config/markhor/metrics.toml"
    wait_rows 170 900 "music lines geometry not logged ($1 large)" "$before"
    sleep 1
    check_lines "$1" large 170 900
    sh scripts/ov-capture.sh "$OUT/$2" || fail "capture ($1)"
    # Real resize to 320 wide: bounds cap inside
    # the margins.
    before=$(rows_of 170 320)
    xdotool windowsize "$MWID" 320 580; sleep 1
    wait_rows 170 320 "music lines geometry not logged ($1 narrow)" "$before"
    sleep 1
    check_lines "$1" narrow 170 320
    kill_pid "$MU_PID"; MU_PID=""; sleep 0.5
    stop_session
}

run_mode light "light-music-lines.png"
run_mode dark "dark-music-lines.png"

python3 - <<'PYEOF' || fail "screenshots missing/identical"
import glob, hashlib
files = sorted(glob.glob("docs/screenshots/v0.0.146/*.png"))
assert len(files) == 2, files
hashes = {hashlib.md5(open(f, "rb").read()).hexdigest() for f in files}
assert len(hashes) == 2, "duplicate screenshots"
print("V146_SHOTS_OK", len(files))
PYEOF
python3 scripts/audit-broken-spaces.py "$OUT" || fail "broken spaces audit"
echo "V146_PROOF_OK"
