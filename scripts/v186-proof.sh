#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# v186-proof.sh — v0.0.186 proof. Both Music No
# Songs states (Songs list, Albums/Artists
# groups) used the fixed 600 px box centred at
# (px+w)/2, so at narrow widths it clipped past
# the pane off-centre (at 700 wide: box 174..774
# against the 248..676 pane). Now the empty box
# is pane-bounded (music_empty_max_width) and
# centred on the pane, the view heading
# ellipsises before the toolbar, the search
# field shrinks inside the pane, and neighbour
# text/hit widths clamp at 0.
#
# Deterministic gate: GUI under Xvfb 1280x720,
# seeded scratch HOME (empty Music folder + one
# long-named playlist for the heading bound),
# light+dark, default + font_size 17, Music 900
# wide + real resize to narrow 700, real clicks
# on Albums and the playlist, a query typed into
# the real search field. MUSIC_EMPTY geometry
# is machine-checked at every empty capture.
# Captures docs/screenshots/v0.0.186/. PID-scoped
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
OUT=docs/screenshots/v0.0.186
mkdir -p "$OUT"; rm -f "$OUT"/*.png "$OUT"/exclusions.json
. "$(dirname "$0")/proof-common.sh"
export HOME="$PWD/target/v186-home-$RUN_ID"
export TMPDIR="$PWD/target/v186-tmp-$RUN_ID"
rm -rf "$HOME" "$TMPDIR"
mkdir -p "$HOME/.config/markhor" "$HOME/.cache/markhor" "$HOME/Desktop" \
  "$HOME/Documents" "$HOME/Downloads" "$HOME/Pictures" "$HOME/Music" \
  "$HOME/.local/share/markhor" "$HOME/.local/share/applications" "$TMPDIR"
printf 'comp_mode = "on"\n' > "$HOME/.config/markhor/wm.toml"
printf 'dnd = true\n' > "$HOME/.config/markhor/notify.toml"
export XDG_RUNTIME_DIR="$TMPDIR/run"; mkdir -p "$XDG_RUNTIME_DIR"; chmod 700 "$XDG_RUNTIME_DIR"
export SDL_AUDIODRIVER=dummy
CFG="$HOME/.config/markhor"
# Seed one long-named playlist (real store code)
# so the bounded heading is exercised.
markhor-music --create-playlist "A Very Long Playlist Name For Heading Bounds 186" \
  | grep -q MUSIC_PLAYLIST_OK

fail() {
    echo "V186_FAIL: $1"
    tail -30 "$TMPDIR/session.log" 2>/dev/null || true
    tail -30 "$TMPDIR/music.log" 2>/dev/null || true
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
    if [ -z "${V186_KEEP:-}" ]; then
        rm -rf "$LOCKDIR" "$HOME" "$TMPDIR" 2>/dev/null || true
    else
        echo "V186_KEEP tmp=$TMPDIR home=$HOME"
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
    WID=$(xdotool search --class markhor-music | head -1)
    [ -n "$WID" ] || fail "music window not found"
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
start_music() { # $1 geometry
    : > "$TMPDIR/music.log"
    MARKHOR_MUSIC_GEOMETRY=$1 markhor-music >"$TMPDIR/music.log" 2>&1 &
    APP_PID=$!
    wait_log "$TMPDIR/music.log" "MUSIC_READY tracks=0" "music did not start empty"
    wait_log "$TMPDIR/music.log" "MUSIC_EMPTY kind=songs" "songs empty state did not paint"
    sleep 1
    win_xy
}
resize_music() { # $1 width
    xdotool windowsize "$WID" "$1" 580
    sleep 1.5
    win_xy
}

# Machine-check the last MUSIC_EMPTY line: box
# capped at music_empty_max_width (600), centred
# on the pane, inside it; heading/search bounds.
# mode exact = default 900 (600 box);
# bounded = narrow 700.
check_empty() { # $1 tag $2 mode(exact|bounded) $3 kind
    python3 - "$TMPDIR/music.log" "$1" "$2" "$3" <<'PYEOF' || fail "empty ($1)"
import re, sys
rows = []
for l in open(sys.argv[1], errors="replace"):
    if l.startswith("MUSIC_EMPTY "):
        d = dict(re.findall(r"(\w+)=(-?\w+)", l))
        rows.append(d)
assert rows, "no MUSIC_EMPTY line"
m = rows[-1]
assert m["kind"] == sys.argv[4], m
px, pw, cx, w = (int(m[k]) for k in ("px", "pw", "cx", "w"))
heading, search = int(m["heading_max_w"]), int(m["search_w"])
assert px == 248, m
assert w == min(600, pw), m
assert cx == px + pw // 2, m
assert cx - w // 2 >= px and cx + w // 2 <= px + pw, m
if sys.argv[3] == "exact":
    assert (pw, cx, w, heading, search) == (628, 562, 600, 396, 220), m
elif sys.argv[3] == "bounded":
    assert (pw, cx, w, heading, search) == (428, 462, 428, 196, 220), m
else:
    raise AssertionError(sys.argv[3])
print("GUI_MUSIC_EMPTY_OK %s mode=%s kind=%s px=%d pw=%d cx=%d w=%d heading_max_w=%d search_w=%d"
      % (sys.argv[2], sys.argv[3], m["kind"], px, pw, cx, w, heading, search))
PYEOF
}

# Music, light, default text, 900 wide: exact
# 600 box centred on the pane.
rm -f "$CFG/metrics.toml"
start_session light
start_music 150,50,900,580
shot music-light.png
check_empty music-light exact songs
stop_app

# Music, light, font_size 17, 900 wide: exact
# box; real resize to narrow 700: pane-bounded.
printf 'font_size = 17.0\n' > "$CFG/metrics.toml"
start_music 150,50,900,580
shot music-light-large.png
check_empty music-light-large exact songs
resize_music 700
shot music-light-large-narrow.png
check_empty music-light-large-narrow bounded songs
# Real click on Albums (sidebar row 2): groups
# empty state, same bounded box.
xdotool mousemove $(($WX + 100)) $(($WY + 98)) click 1
sleep 1
wait_log "$TMPDIR/music.log" "MUSIC_EMPTY kind=groups" \
    "groups empty state did not paint"
shot music-light-large-narrow-albums.png
check_empty music-light-large-narrow-albums bounded groups
# Real click on the long-named playlist
# (sidebar playlist row): heading ellipsises
# before the search field, empty state bounded.
xdotool mousemove $(($WX + 100)) $(($WY + 204)) click 1
sleep 1
shot music-light-large-narrow-playlist.png
check_empty music-light-large-narrow-playlist bounded songs
# Real click into the search field, type a
# query: field usable at narrow/font 17.
xdotool mousemove $(($WX + 516)) $(($WY + 28)) click 1
sleep 0.5
xdotool type --delay 5 "zzzz186"
sleep 1
shot music-light-large-narrow-search.png
check_empty music-light-large-narrow-search bounded songs
echo "GUI_MUSIC_CLICKS_OK"
stop_app
rm -f "$CFG/metrics.toml"
stop_session

# Dark, font_size 17, 900 then narrow 700: bounded.
printf 'font_size = 17.0\n' > "$CFG/metrics.toml"
start_session dark
start_music 150,50,900,580
resize_music 700
shot music-dark-large-narrow.png
check_empty music-dark-large-narrow bounded songs
stop_app
rm -f "$CFG/metrics.toml"
stop_session

# Dark, default text, 900 wide: exact 600 box.
start_session dark
start_music 150,50,900,580
shot music-dark.png
check_empty music-dark exact songs
stop_app
stop_session

python3 - <<'PYEOF' || fail "screenshots missing/identical"
import glob, hashlib
files = sorted(glob.glob("docs/screenshots/v0.0.186/*.png"))
assert len(files) == 8, files
hashes = {hashlib.md5(open(f, "rb").read()).hexdigest() for f in files}
assert len(hashes) == 8, "duplicate screenshots"
print("V186_SHOTS_OK", len(files))
PYEOF
python3 scripts/audit-broken-spaces.py "$OUT" || fail "broken spaces audit"
echo "V186_PROOF_OK"
