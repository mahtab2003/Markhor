#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# v147-proof.sh — v0.0.147 proof: Music
# Shuffle/Repeat/EQ and EQ preset buttons
# sized to their labels.
#
# Audit (measured ink, Inter): the player-bar
# buttons were fixed at 78/108/44 px and the
# EQ preset buttons at the
# music_eq_preset_button_width token (132 px),
# labels ellipsising inside row_padding_x
# insets (boxes 58/88/24/112). At the default
# text size every label fits (Shuffle 48,
# widest Repeat "Repeat: One" 83, EQ 19,
# widest preset "Treble Reducer" 102); at
# font_size 17 they measure 74/132/31/160, so
# all four truncated ("Shu...", "Repea...",
# "...", "Bass Bo..." in the v0.0.146
# captures). v0.0.147 sizes each button to
# the larger of its old width and its widest
# canonical label plus the insets: the preset
# grid wraps to 3 per row / 4 rows and the EQ
# panel grows (266 -> 317) to keep the sliders
# inside it; the sized Shuffle row (313 px)
# cannot fit beside the elapsed clock and
# volume block at font_size 17 in a 900-wide
# window (243 px available), so the player bar
# grows a second row for it (96 -> 138)
# instead of truncating any label. Default
# geometry unchanged except the EQ panel,
# 1 px taller (267) for its bottom margin.
#
# Deterministic gate: GUI under Xvfb, seeded
# scratch HOME (one track, volume 100, Treble
# Booster preset), real session + real
# markhor-music launched with ffplay off its PATH.
# EQ clicked for real at the default size;
# geometry checked arithmetically from the
# MUSIC_BUTTONS log (which measures every
# canonical label) at the default text size
# and at font_size 17, where the Treble
# Booster preset button and the EQ button are
# clicked at their new positions to prove the
# hit rects moved with the paint (light +
# dark captures in docs/screenshots/v0.0.147/),
# then a real resize to 320 wide proves the
# row and preset buttons cap inside the
# margins. PID-scoped cleanup.
set -e
cd "$(dirname "$0")/.."
export PATH="$HOME/.cargo/bin:$PWD/target/apt-tools/root/usr/bin:$PATH"
export LD_LIBRARY_PATH="$PWD/target/apt-tools/root/usr/lib/x86_64-linux-gnu${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}"
export CARGO_BUILD_JOBS=2 LIBRARY_PATH="$PWD/tools/lib"
export TMPDIR="$PWD/target/tmp-build"; mkdir -p "$TMPDIR"
cargo build 2>/dev/null
cargo build --examples 2>/dev/null
export PATH="$PWD/target/debug:$PATH"
OUT=docs/screenshots/v0.0.147
mkdir -p "$OUT"; rm -f "$OUT"/*.png "$OUT"/exclusions.json
. "$(dirname "$0")/proof-common.sh"
export HOME="$PWD/target/v147-home-$RUN_ID"
export TMPDIR="$PWD/target/v147-tmp-$RUN_ID"
rm -rf "$HOME" "$TMPDIR"
mkdir -p "$HOME/.config/markhor" "$HOME/Desktop" "$HOME/Documents" \
  "$HOME/Downloads" "$HOME/Pictures" "$HOME/Music" \
  "$HOME/.local/share/markhor" \
  "$HOME/.local/share/applications" "$TMPDIR"
printf 'comp_mode = "on"\n' > "$HOME/.config/markhor/wm.toml"
printf 'not audio' > "$HOME/Music/Fixture Tone.mp3"
printf '{"volume":100,"eq_preset":"Treble Booster"}\n' \
  > "$HOME/.local/share/markhor/music.json"
echo "V147_SEED_OK tracks=1 volume=100 preset=treble-booster"
export XDG_RUNTIME_DIR="$TMPDIR/run"; mkdir -p "$XDG_RUNTIME_DIR"; chmod 700 "$XDG_RUNTIME_DIR"
export SDL_AUDIODRIVER=dummy

fail() {
    echo "V147_FAIL: $1"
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
    if [ -z "${V147_KEEP:-}" ]; then
        rm -rf "$LOCKDIR" "$HOME" "$TMPDIR" 2>/dev/null || true
    else
        echo "V147_KEEP tmp=$TMPDIR home=$HOME"
        rm -rf "$LOCKDIR" 2>/dev/null || true
    fi
}
trap cleanup EXIT

Xvfb $DISP -screen 0 1280x800x24 >/dev/null 2>&1 &
_XV=$!; sleep 1; export DISPLAY=$DISP
eval "$(dbus-daemon --session --fork --print-address=1 --print-pid=1 | awk 'NR==1{print "DBUS_SESSION_BUS_ADDRESS="$1} NR==2{print "DBUS_PID="$1}')"
export DBUS_SESSION_BUS_ADDRESS

check_buttons() { # $1 mode-tag, $2 default|large|narrow, $3 font_size_x10, $4 width
    python3 - "$TMPDIR/music.log" "$2" "$3" "$4" <<'PYEOF' || fail "music buttons geometry ($1 $2)"
import re, sys
rows = []
for l in open(sys.argv[1], errors="replace"):
    if l.startswith("MUSIC_BUTTONS "):
        rows.append(dict((k, int(v)) for k, v in
                         re.findall(r"(\w+)=(-?\d+)", l)))
rows = [r for r in rows
        if r.get("font_size_x10") == int(sys.argv[3])
        and r.get("w") == int(sys.argv[4])]
assert rows, "no MUSIC_BUTTONS line font_size_x10=%s w=%s" % (sys.argv[3], sys.argv[4])
m = rows[-1]
# Every canonical label fits its button box
# (width less the row_padding_x insets) except
# at the degenerate narrow width, where the
# row caps inside the player-bar width.
if sys.argv[2] != "narrow":
    for label, width in (("shuffle_label_w", "shuffle_w"),
                         ("repeat_label_w", "repeat_w"),
                         ("eq_label_w", "eq_w"),
                         ("preset_label_w", "eq_bw")):
        assert m[label] + 20 <= m[width], (label, m)
assert m["row_w"] == m["shuffle_w"] + m["repeat_w"] + m["eq_w"] + 16, m
if sys.argv[2] == "default":
    # Old fixed widths, one row, bar 96; preset
    # grid 132 wide 4 per row / 3 rows, panel
    # 267 (token 266 + spacing_xs margin).
    assert (m["shuffle_w"], m["repeat_w"], m["eq_w"]) == (78, 108, 44), m
    assert (m["row_w"], m["two_row"], m["bar_h"]) == (246, 0, 96), m
    assert (m["eq_bw"], m["eq_per_row"], m["eq_rows"],
            m["eq_panel_h"]) == (132, 4, 3, 267), m
elif sys.argv[2] == "large":
    # font_size 17: sized widths, second bar
    # row (bar 138), presets wrap 3 per row /
    # 4 rows, panel grows to 317.
    assert (m["shuffle_w"], m["repeat_w"], m["eq_w"]) == (94, 152, 51), m
    assert (m["row_w"], m["two_row"], m["bar_h"]) == (313, 1, 138), m
    assert (m["eq_bw"], m["eq_per_row"], m["eq_rows"],
            m["eq_panel_h"]) == (180, 3, 4, 317), m
else:
    # Narrow 320 at font_size 17: the second
    # row caps inside pw=48, preset buttons cap
    # inside the panel insets (24, 1 per row).
    assert (m["shuffle_w"], m["repeat_w"], m["eq_w"]) == (10, 16, 5), m
    assert m["row_w"] <= 48 and m["two_row"] == 1 and m["bar_h"] == 138, m
    assert (m["eq_bw"], m["eq_per_row"], m["eq_rows"]) == (24, 1, 11), m
print("GUI_MUSIC_BUTTONS_OK %s w=%s shuffle=%d/%d repeat=%d/%d eq=%d/%d row_w=%d two_row=%d bar_h=%d eq_bw=%d preset_label=%d per_row=%d rows=%d panel_h=%d"
      % (sys.argv[2], sys.argv[4],
         m["shuffle_label_w"], m["shuffle_w"],
         m["repeat_label_w"], m["repeat_w"],
         m["eq_label_w"], m["eq_w"], m["row_w"],
         m["two_row"], m["bar_h"], m["eq_bw"],
         m["preset_label_w"], m["eq_per_row"],
         m["eq_rows"], m["eq_panel_h"]))
PYEOF
}

rows_of() { # $1 font_size_x10, $2 width
    grep "^MUSIC_BUTTONS font_size_x10=$1 " "$TMPDIR/music.log" 2>/dev/null \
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
    check_buttons "$1" default 110 900
    # Larger text size: neighbours move, labels
    # fit whole; capture.
    before=$(rows_of 170 900)
    printf 'font_size = 17.0\n' > "$HOME/.config/markhor/metrics.toml"
    wait_rows 170 900 "music buttons geometry not logged ($1 large)" "$before"
    sleep 1
    check_buttons "$1" large 170 900
    # Treble Booster preset button at its new
    # grid position: panel ex=248 ey=117, rows
    # start ey+39, bw=180 3 per row, so Treble
    # Booster (index 3) is row 1 col 0, centre
    # 350,203. Clicking it must hit.
    xdotool mousemove $((WX + 350)) $((WY + 203)) click 1
    i=0
    while [ $i -lt 30 ]; do
        grep -q 'MUSIC_EQ preset="Treble Booster"' "$TMPDIR/music.log" && break
        sleep 1; i=$((i + 1))
    done
    grep -q 'MUSIC_EQ preset="Treble Booster"' "$TMPDIR/music.log" \
      || fail "preset button click missed ($1 large)"
    sleep 1
    sh scripts/ov-capture.sh "$OUT/$2" || fail "capture ($1)"
    # EQ button on the grown second row:
    # x=248+94+8+152+8=510..561, row_y=512,
    # centre 535,525. Clicking it must close
    # the panel; click again to reopen for the
    # narrow check.
    xdotool mousemove $((WX + 535)) $((WY + 525)) click 1
    i=0
    while [ $i -lt 30 ]; do
        grep -q "MUSIC_EQ_PANEL open=false" "$TMPDIR/music.log" && break
        sleep 1; i=$((i + 1))
    done
    grep -q "MUSIC_EQ_PANEL open=false" "$TMPDIR/music.log" \
      || fail "EQ button click missed ($1 large)"
    xdotool mousemove $((WX + 535)) $((WY + 525)) click 1
    sleep 1
    # Real resize to 320 wide: bounds cap inside
    # the margins.
    before=$(rows_of 170 320)
    xdotool windowsize "$MWID" 320 580; sleep 1
    wait_rows 170 320 "music buttons geometry not logged ($1 narrow)" "$before"
    sleep 1
    check_buttons "$1" narrow 170 320
    kill_pid "$MU_PID"; MU_PID=""; sleep 0.5
    stop_session
}

run_mode light "light-music-buttons.png"
run_mode dark "dark-music-buttons.png"

python3 - <<'PYEOF' || fail "screenshots missing/identical"
import glob, hashlib
files = sorted(glob.glob("docs/screenshots/v0.0.147/*.png"))
assert len(files) == 2, files
hashes = {hashlib.md5(open(f, "rb").read()).hexdigest() for f in files}
assert len(hashes) == 2, "duplicate screenshots"
print("V147_SHOTS_OK", len(files))
PYEOF
python3 scripts/audit-broken-spaces.py "$OUT" || fail "broken spaces audit"
echo "V147_PROOF_OK"
