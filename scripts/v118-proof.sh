#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# v118-proof.sh — v0.0.118 proof: Maps status strip
# never runs past the window edge.
#
# Audit: the status strip painted unbounded — pill
# width was measured text + 16 at x=8 (text at 16,
# h-22) and the line carries the search query /
# found place name, so a long query/name ran the
# pill and ink past the edge. v0.0.118 ellipsises
# the text into the width left after the spacing_lg
# right margin and the pill's 8+8 padding (text
# max_w=940 at the default 980-wide window, pill
# capped at 956 ending 16 before the edge); a short
# status paints unchanged, ink at the same origin.
#
# Deterministic gate: GUI under Xvfb, seeded scratch
# HOME whose maps-search-cache.json already holds
# the fixture query (the app's offline cached-search
# path, no network): a 157-char cached place name
# (200-char status line, ellipsised) and a short
# name (56-char line, unchanged), light + dark;
# geometry checked arithmetically from the
# MAPS_STATUS log, captures
# docs/screenshots/v0.0.118/. PID-scoped cleanup.
set -e
cd "$(dirname "$0")/.."
export PATH="$HOME/.cargo/bin:$PWD/target/apt-tools/root/usr/bin:$PATH"
export LD_LIBRARY_PATH="$PWD/target/apt-tools/root/usr/lib/x86_64-linux-gnu${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}"
export CARGO_BUILD_JOBS=2 LIBRARY_PATH="$PWD/tools/lib"
export TMPDIR="$PWD/target/tmp-build"; mkdir -p "$TMPDIR"
cargo build 2>/dev/null
cargo build --examples 2>/dev/null
export PATH="$PWD/target/debug:$PATH"
OUT=docs/screenshots/v0.0.118
mkdir -p "$OUT"; rm -f "$OUT"/*.png "$OUT"/exclusions.json
. "$(dirname "$0")/proof-common.sh"
export HOME="$PWD/target/v118-home-$RUN_ID"
export TMPDIR="$PWD/target/v118-tmp-$RUN_ID"
rm -rf "$HOME" "$TMPDIR"
mkdir -p "$HOME/.config/markhor" "$HOME/Desktop" "$HOME/Documents" \
  "$HOME/Downloads" "$HOME/Pictures" "$HOME/Music" \
  "$HOME/.local/share/markhor" "$TMPDIR"
printf 'comp_mode = "on"\n' > "$HOME/.config/markhor/wm.toml"
export XDG_RUNTIME_DIR="$TMPDIR/run"; mkdir -p "$XDG_RUNTIME_DIR"; chmod 700 "$XDG_RUNTIME_DIR"
export SDL_AUDIODRIVER=dummy

fail() {
    echo "V118_FAIL: $1"
    tail -20 "$TMPDIR/session.log" 2>/dev/null || true
    tail -30 "$TMPDIR/maps.log" 2>/dev/null || true
    exit 1
}
kill_pid() { [ -n "${1:-}" ] && kill "$1" 2>/dev/null || true; }
stop_session() {
    if [ -n "${SES_PID:-}" ]; then
        for c in $(pgrep -P "$SES_PID" 2>/dev/null || true); do kill_pid "$c"; done
        kill_pid "$SES_PID"; SES_PID=""
    fi
    kill_pid "${MAP_PID:-}"; MAP_PID=""
    sleep 1
}
cleanup() {
    stop_session
    kill_pid "${_XV:-}"; kill_pid "${DBUS_PID:-}"
    if [ -z "${V118_KEEP:-}" ]; then
        rm -rf "$LOCKDIR" "$HOME" "$TMPDIR" 2>/dev/null || true
    else
        echo "V118_KEEP tmp=$TMPDIR home=$HOME"
        rm -rf "$LOCKDIR" 2>/dev/null || true
    fi
}
trap cleanup EXIT

Xvfb $DISP -screen 0 1280x800x24 >/dev/null 2>&1 &
_XV=$!; sleep 1; export DISPLAY=$DISP
eval "$(dbus-daemon --session --fork --print-address=1 --print-pid=1 | awk 'NR==1{print "DBUS_SESSION_BUS_ADDRESS="$1} NR==2{print "DBUS_PID="$1}')"
export DBUS_SESSION_BUS_ADDRESS

seed_cache() { # $1 name-kind (long|short)
    python3 - "$1" <<'PYEOF' || fail "seed cache ($1)"
import json, os, sys
if sys.argv[1] == "long":
    name = ("Extraordinarily Long Fixture Place Name That Keeps Going "
            "And Going Across The Whole Status Strip And Well Past The "
            "Window Edge Of The Maps Application Window")
    assert len(name) == 157, len(name)
else:
    name = "Fixture Place"
base = os.path.join(os.environ["HOME"], ".local/share/markhor")
os.makedirs(base, exist_ok=True)
with open(os.path.join(base, "maps-search-cache.json"), "w") as f:
    json.dump({"fixtureplace": {"lat": 31.55, "lon": 74.34,
                                "name": name}}, f)
with open(os.path.join(base, "maps.json"), "w") as f:
    json.dump({"lat": 31.55, "lon": 74.34, "zoom": 12,
               "pins": [], "map_type": "standard"}, f)
print("V118_SEED_OK kind=%s name_chars=%d" % (sys.argv[1], len(name)))
PYEOF
}

check_status() { # $1 mode-tag, $2 name-kind
    python3 - "$TMPDIR/maps.log" "$2" <<'PYEOF' || fail "status geometry ($1 $2)"
import re, sys
rows = []
for l in open(sys.argv[1]):
    if l.startswith("MAPS_STATUS "):
        rows.append(dict((k, int(v)) for k, v in
                         re.findall(r"(\w+)=(-?\d+)", l)))
assert rows, "no MAPS_STATUS line"
m = rows[-1]
assert m["x"] == 16 and m["w"] == 980, m
# Pill (x=8, text box + 16 padding) ends a
# spacing_lg (16) margin before the edge.
assert 8 + m["max_w"] + 16 <= m["w"] - 16 + 1, m
if sys.argv[2] == "long":
    # Cached 157-char place name, ellipsised.
    assert m["chars"] == 200, m
    assert m["line_w"] > m["max_w"], m
else:
    # Short cached name fits, unchanged.
    assert m["chars"] == 56, m
    assert m["line_w"] <= m["max_w"], m
print("GUI_MAPS_STATUS_OK kind=%s line_w=%d max_w=%d x=16 w=980"
      % (sys.argv[2], m["line_w"], m["max_w"]))
PYEOF
}

run_mode() { # $1 mode, $2 shot (or -), $3 name-kind
    printf 'mode = "%s"\n' "$1" > "$HOME/.config/markhor/theme.toml"
    seed_cache "$3"
    : > "$TMPDIR/session.log"
    markhor-session >"$TMPDIR/session.log" 2>&1 &
    SES_PID=$!
    sleep 5
    grep -q "SESSION_STARTED" "$TMPDIR/session.log" || fail "session did not start ($1)"
    : > "$TMPDIR/maps.log"
    MARKHOR_MAPS_GEOMETRY=110,60,980,640 markhor-maps >"$TMPDIR/maps.log" 2>&1 &
    MAP_PID=$!
    i=0
    while [ $i -lt 30 ]; do
        grep -q "MAPS_READY" "$TMPDIR/maps.log" && break
        sleep 1; i=$((i + 1))
    done
    grep -q "MAPS_READY" "$TMPDIR/maps.log" \
      || fail "maps did not start ($1)"
    MWID=$(xdotool search --class Markhor-maps | head -1)
    [ -n "$MWID" ] || MWID=$(xdotool search --class markhor-maps | head -1)
    [ -n "$MWID" ] || MWID=$(xdotool search --name Maps | head -1)
    [ -n "$MWID" ] || fail "maps window not found ($1)"
    WX=$(xwininfo -id "$MWID" | awk '/Absolute upper-left X/ {print $4}')
    WY=$(xwininfo -id "$MWID" | awk '/Absolute upper-left Y/ {print $4}')
    echo "MAPS_WINDOW x=$WX y=$WY kind=$3"
    # Click the search field, type the fixture query,
    # Enter: the seeded cache answers offline.
    xdotool mousemove $((WX + 150)) $((WY + 28)) click 1
    sleep 0.5
    xdotool type --delay 30 "fixtureplace"
    sleep 0.5
    xdotool key Return
    i=0
    while [ $i -lt 30 ]; do
        grep -q "MAPS_SEARCH .*cached=1" "$TMPDIR/maps.log" && break
        sleep 1; i=$((i + 1))
    done
    grep -q "MAPS_SEARCH .*cached=1" "$TMPDIR/maps.log" \
      || fail "cached search did not land ($1 $3)"
    sleep 1
    check_status "$1" "$3"
    if [ "$2" != "-" ]; then
        sh scripts/ov-capture.sh "$OUT/$2" || fail "capture ($1)"
    fi
    kill_pid "$MAP_PID"; MAP_PID=""; sleep 0.5
    stop_session
}

run_mode light "light-maps-status-strip.png" long
run_mode light "-" short
run_mode dark "dark-maps-status-strip.png" long
run_mode dark "-" short

python3 - <<'PYEOF' || fail "screenshots missing/identical"
import glob, hashlib
files = sorted(glob.glob("docs/screenshots/v0.0.118/*.png"))
assert len(files) == 2, files
hashes = {hashlib.md5(open(f, "rb").read()).hexdigest() for f in files}
assert len(hashes) == 2, "duplicate screenshots"
print("V118_SHOTS_OK", len(files))
PYEOF
python3 scripts/audit-broken-spaces.py "$OUT" || fail "broken spaces audit"
echo "V118_PROOF_OK"
