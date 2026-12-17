#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# v148-proof.sh — v0.0.148 proof: Music sidebar
# headings/browse rows bounded, Rename/Delete
# sized to labels, status lifted clear of the
# bottom edge.
#
# Audit: Library/Playlists/Up Next headings and
# Songs/Albums/Artists rows were unbounded
# draw_text; Rename/Delete were fixed 96 px
# half-widths ellipsising inside row_padding_x
# insets ("Rena…" at font_size 17); the
# two-line status at fixed h-48 clipped at the
# window bottom at font_size 17 (v0.0.147
# captures). Now headings/rows box inside the
# sidebar, the buttons size to their labels
# plus compact selection_padding_x insets
# (Delete's slack funds Rename's growth), and
# the status lifts by its measured wrapped
# height. Default geometry unchanged.
#
# Deterministic gate: GUI under Xvfb, seeded
# scratch HOME (one track, one playlist, one
# queued track), real session + real markhor-music.
# Geometry checked arithmetically from the
# MUSIC_SIDEBAR log at default size, font_size
# 17 (Rename clicked for real at its sized
# position; then a playlist is selected, a new
# name typed and Rename clicked again to prove
# the hit rect; light + dark captures), and a
# narrow 120 px sidebar token where the bounds
# cap inside it. PID-scoped cleanup.
set -e
cd "$(dirname "$0")/.."
export PATH="$HOME/.cargo/bin:$PWD/target/apt-tools/root/usr/bin:$PATH"
export LD_LIBRARY_PATH="$PWD/target/apt-tools/root/usr/lib/x86_64-linux-gnu${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}"
export CARGO_BUILD_JOBS=2 LIBRARY_PATH="$PWD/tools/lib"
export TMPDIR="$PWD/target/tmp-build"; mkdir -p "$TMPDIR"
cargo build 2>/dev/null
cargo build --examples 2>/dev/null
export PATH="$PWD/target/debug:$PATH"
OUT=docs/screenshots/v0.0.148
mkdir -p "$OUT"; rm -f "$OUT"/*.png "$OUT"/exclusions.json
. "$(dirname "$0")/proof-common.sh"
export HOME="$PWD/target/v148-home-$RUN_ID"
export TMPDIR="$PWD/target/v148-tmp-$RUN_ID"
rm -rf "$HOME" "$TMPDIR"
mkdir -p "$HOME/.config/markhor" "$HOME/Desktop" "$HOME/Documents" \
  "$HOME/Downloads" "$HOME/Pictures" "$HOME/Music" \
  "$HOME/.local/share/markhor" \
  "$HOME/.local/share/applications" "$TMPDIR"
printf 'comp_mode = "on"\n' > "$HOME/.config/markhor/wm.toml"
printf 'not audio' > "$HOME/Music/Fixture Tone.mp3"
printf '{"volume":100,"playlists":[{"name":"Favourites","tracks":[]}],"queue":["%s/Music/Fixture Tone.mp3"]}\n' "$HOME" \
  > "$HOME/.local/share/markhor/music.json"
echo "V148_SEED_OK tracks=1 playlists=1 queue=1"
export XDG_RUNTIME_DIR="$TMPDIR/run"; mkdir -p "$XDG_RUNTIME_DIR"; chmod 700 "$XDG_RUNTIME_DIR"
export SDL_AUDIODRIVER=dummy

fail() {
    echo "V148_FAIL: $1"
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
    if [ -z "${V148_KEEP:-}" ]; then
        rm -rf "$LOCKDIR" "$HOME" "$TMPDIR" 2>/dev/null || true
    else
        echo "V148_KEEP tmp=$TMPDIR home=$HOME"
        rm -rf "$LOCKDIR" 2>/dev/null || true
    fi
}
trap cleanup EXIT

Xvfb $DISP -screen 0 1280x800x24 >/dev/null 2>&1 &
_XV=$!; sleep 1; export DISPLAY=$DISP
eval "$(dbus-daemon --session --fork --print-address=1 --print-pid=1 | awk 'NR==1{print "DBUS_SESSION_BUS_ADDRESS="$1} NR==2{print "DBUS_PID="$1}')"
export DBUS_SESSION_BUS_ADDRESS

check_sidebar() { # $1 mode-tag, $2 default|large|narrow, $3 font_size_x10, $4 heading_max_w
    python3 - "$TMPDIR/music.log" "$2" "$3" "$4" <<'PYEOF' || fail "music sidebar geometry ($1 $2)"
import re, sys
rows = []
for l in open(sys.argv[1], errors="replace"):
    if l.startswith("MUSIC_SIDEBAR "):
        rows.append(dict((k, int(v)) for k, v in
                         re.findall(r"(\w+)=(-?\d+)", l)))
rows = [r for r in rows
        if r.get("font_size_x10") == int(sys.argv[3])
        and r.get("heading_max_w") == int(sys.argv[4])]
assert rows, "no MUSIC_SIDEBAR line font_size_x10=%s heading_max_w=%s" % (sys.argv[3], sys.argv[4])
m = rows[-1]
sw = m["heading_max_w"] + 32
# Headings/browse rows box inside the sidebar;
# canonical labels fit whole except at the
# degenerate narrow sidebar, where they cap.
assert m["browse_max_w"] == sw - 40, m
if sys.argv[2] != "narrow":
    assert m["heading_w"] <= m["heading_max_w"], m
    assert m["browse_w"] <= m["browse_max_w"], m
    # Labels fit their buttons (compact 8 px
    # insets) and the row ends inside the margin.
    assert m["rename_label_w"] + 16 <= m["rename_w"], m
    assert m["delete_label_w"] + 16 <= m["delete_w"], m
assert 12 + m["rename_w"] + 8 + m["delete_w"] <= sw - 12, m
# Status block keeps the bottom margin and
# clears the Rename/Delete row (ends h-58).
assert m["status_y"] + m["status_h"] <= m["h"] - 8, m
assert m["status_y"] >= m["h"] - 58 - m["form_extra"], m
if sys.argv[2] == "default":
    assert (m["rename_w"], m["delete_w"]) == (96, 96), m
    assert m["status_y"] == m["h"] - 48 and m["form_extra"] == 0, m
elif sys.argv[2] == "large":
    # Rename grew past the old half-width.
    assert m["rename_w"] > 96 and m["form_extra"] > 0, m
print("GUI_MUSIC_SIDEBAR_OK %s heading=%d/%d browse=%d/%d rename=%d/%d delete=%d/%d status_y=%d status_h=%d"
      % (sys.argv[2], m["heading_w"], m["heading_max_w"],
         m["browse_w"], m["browse_max_w"],
         m["rename_label_w"], m["rename_w"],
         m["delete_label_w"], m["delete_w"],
         m["status_y"], m["status_h"]))
# Emit the Rename centre for the click test.
print("RENAME_CENTRE %d %d %d" % (12 + m["rename_w"] // 2, m["h"] - 84 - m["form_extra"] + 13, m["h"] - 156 - m["form_extra"] + 13))
PYEOF
}

rows_of() { # $1 font_size_x10, $2 heading_max_w
    grep "^MUSIC_SIDEBAR font_size_x10=$1 " "$TMPDIR/music.log" 2>/dev/null \
        | grep -c " heading_max_w=$2 " || true
}

wait_rows() { # $1 font, $2 heading_max, $3 fail-tag, $4 rows-before
    i=0
    while [ $i -lt 60 ]; do
        [ "$(rows_of "$1" "$2")" -gt "$4" ] && return 0
        sleep 1; i=$((i + 1))
    done
    fail "$3"
}

run_mode() { # $1 mode, $2 shot, $3 rename-flow 0/1
    printf 'mode = "%s"\n' "$1" > "$HOME/.config/markhor/theme.toml"
    rm -f "$HOME/.config/markhor/metrics.toml"
    : > "$TMPDIR/session.log"
    markhor-session >"$TMPDIR/session.log" 2>&1 &
    SES_PID=$!
    sleep 5
    grep -q "SESSION_STARTED" "$TMPDIR/session.log" || fail "session did not start ($1)"
    : > "$TMPDIR/music.log"
    MARKHOR_MUSIC_GEOMETRY=130,90,900,580 \
      PATH="$PWD/target/debug" \
      markhor-music >"$TMPDIR/music.log" 2>&1 &
    MU_PID=$!
    i=0
    while [ $i -lt 30 ]; do
        grep -q "MUSIC_READY" "$TMPDIR/music.log" && break
        sleep 1; i=$((i + 1))
    done
    grep -q "MUSIC_READY tracks=1" "$TMPDIR/music.log" \
      || fail "music did not start ($1)"
    MWID=$(xdotool search --class Markhor-music | head -1)
    [ -n "$MWID" ] || MWID=$(xdotool search --class markhor-music | head -1)
    [ -n "$MWID" ] || MWID=$(xdotool search --name "Music" | head -1)
    [ -n "$MWID" ] || fail "music window not found ($1)"
    WX=$(xwininfo -id "$MWID" | awk '/Absolute upper-left X/ {print $4}')
    WY=$(xwininfo -id "$MWID" | awk '/Absolute upper-left Y/ {print $4}')
    echo "MUSIC_WINDOW x=$WX y=$WY w=900 ($1)"
    sleep 1
    check_sidebar "$1" default 110 192 >/dev/null
    check_sidebar "$1" default 110 192 | grep GUI_
    # Larger text size: buttons size to labels,
    # status lifts; capture.
    before=$(rows_of 170 192)
    printf 'font_size = 17.0\n' > "$HOME/.config/markhor/metrics.toml"
    wait_rows 170 192 "music sidebar geometry not logged ($1 large)" "$before"
    sleep 1
    CENTRE=$(check_sidebar "$1" large 170 192 | awk '/^RENAME_CENTRE/ {print $2, $3, $4}')
    check_sidebar "$1" large 170 192 | grep GUI_
    RX=$(echo "$CENTRE" | cut -d' ' -f1); RY=$(echo "$CENTRE" | cut -d' ' -f2); FY=$(echo "$CENTRE" | cut -d' ' -f3)
    # Click Rename at its sized position with no
    # playlist selected: the two-line status
    # shows, lifted clear of the bottom edge.
    xdotool mousemove $((WX + RX)) $((WY + RY)) click 1
    sleep 1
    sh scripts/ov-capture.sh "$OUT/$2" || fail "capture ($1)"
    if [ "$3" = 1 ]; then
        # Select the playlist (row y=188), type a
        # new name, click Rename again: the hit
        # rect moved with the paint.
        xdotool mousemove $((WX + 100)) $((WY + 204)) click 1
        sleep 1
        xdotool mousemove $((WX + 100)) $((WY + FY)) click 1
        xdotool type --delay 30 "Renamed Mix"
        sleep 1
        xdotool mousemove $((WX + RX)) $((WY + RY)) click 1
        i=0
        while [ $i -lt 30 ]; do
            grep -q 'MUSIC_PLAYLIST_RENAMED name=Renamed Mix' "$TMPDIR/music.log" && break
            sleep 1; i=$((i + 1))
        done
        grep -q 'MUSIC_PLAYLIST_RENAMED name=Renamed Mix' "$TMPDIR/music.log" \
          || fail "rename click missed ($1 large)"
        echo "GUI_MUSIC_RENAME_OK ($1)"
    fi
    # Narrow sidebar token: bounds cap inside it.
    before=$(rows_of 170 88)
    printf 'font_size = 17.0\nmusic_sidebar_width = 120\n' > "$HOME/.config/markhor/metrics.toml"
    wait_rows 170 88 "music sidebar geometry not logged ($1 narrow)" "$before"
    sleep 1
    check_sidebar "$1" narrow 170 88 | grep GUI_
    kill_pid "$MU_PID"; MU_PID=""; sleep 0.5
    stop_session
}

run_mode light "light-music-sidebar.png" 1
run_mode dark "dark-music-sidebar.png" 0

python3 - <<'PYEOF' || fail "screenshots missing/identical"
import glob, hashlib
files = sorted(glob.glob("docs/screenshots/v0.0.148/*.png"))
assert len(files) == 2, files
hashes = {hashlib.md5(open(f, "rb").read()).hexdigest() for f in files}
assert len(hashes) == 2, "duplicate screenshots"
print("V148_SHOTS_OK", len(files))
PYEOF
python3 scripts/audit-broken-spaces.py "$OUT" || fail "broken spaces audit"
echo "V148_PROOF_OK"
