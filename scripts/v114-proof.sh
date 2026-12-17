#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# v114-proof.sh — v0.0.114 proof: World Clock city
# name and "tz · Day/Night" lines never run under
# the time box / past the window edge.
#
# Audit: draw_world painted both lines unbounded via
# draw_text_vcenter at x=84, time box at w-190, so a
# long user city name (add-city accepts any zone
# string `date` parses; the name is derived from it)
# ran under the time and past the edge. v0.0.114
# measures both lines and ellipsises them via
# draw_text_box_vcenter into the width left after
# the spacing_lg margin before the time box
# (max_w=430 at the default 720-wide window, ending
# 16 before the time); a short name paints
# unchanged, ink still vertically centred and
# left-aligned.
#
# Deterministic gate: GUI under Xvfb, seeded scratch
# HOME clock.toml with two cities: a 78-char name +
# 78-char zone (both lines ellipsised) and "London"
# (unchanged); geometry checked arithmetically from
# the CLOCK_CITY_LABEL log, light + dark captures
# docs/screenshots/v0.0.114/. PID-scoped cleanup.
set -e
cd "$(dirname "$0")/.."
export PATH="$HOME/.cargo/bin:$PWD/target/apt-tools/root/usr/bin:$PATH"
export LD_LIBRARY_PATH="$PWD/target/apt-tools/root/usr/lib/x86_64-linux-gnu${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}"
export CARGO_BUILD_JOBS=2 LIBRARY_PATH="$PWD/tools/lib"
export TMPDIR="$PWD/target/tmp-build"; mkdir -p "$TMPDIR"
cargo build 2>/dev/null
cargo build --examples 2>/dev/null
export PATH="$PWD/target/debug:$PATH"
OUT=docs/screenshots/v0.0.114
mkdir -p "$OUT"; rm -f "$OUT"/*.png "$OUT"/exclusions.json
. "$(dirname "$0")/proof-common.sh"
export HOME="$PWD/target/v114-home-$RUN_ID"
export TMPDIR="$PWD/target/v114-tmp-$RUN_ID"
rm -rf "$HOME" "$TMPDIR"
mkdir -p "$HOME/.config/markhor" "$HOME/Desktop" "$HOME/Documents" \
  "$HOME/Downloads" "$HOME/Pictures" "$HOME/Music" "$TMPDIR"
printf 'comp_mode = "on"\n' > "$HOME/.config/markhor/wm.toml"
python3 - <<'PYEOF'
import os
long_name = ("A Very Long World Clock City Name That Keeps "
             "Going Well Past The Time Box Edge")
long_tz = ("AVeryLongCustomZoneNameThatKeepsGoingWellPast"
           "TheTimeBoxAndWindowEdgeForTesting")
assert len(long_name) == 78, len(long_name)
assert len(long_tz) == 78, len(long_tz)
lines = ["timer_secs = 600", ""]
for name, tz in [(long_name, long_tz),
                 ("London", "Europe/London")]:
    lines += ["[[cities]]",
              'name = "%s"' % name,
              'tz = "%s"' % tz, ""]
path = os.path.join(os.environ["HOME"], ".config/markhor/clock.toml")
open(path, "w").write("\n".join(lines))
print("V114_SEED_OK long_name_chars=%d long_tz_chars=%d"
      % (len(long_name), len(long_tz)))
PYEOF
export XDG_RUNTIME_DIR="$TMPDIR/run"; mkdir -p "$XDG_RUNTIME_DIR"; chmod 700 "$XDG_RUNTIME_DIR"
export SDL_AUDIODRIVER=dummy

fail() {
    echo "V114_FAIL: $1"
    tail -20 "$TMPDIR/session.log" 2>/dev/null || true
    tail -30 "$TMPDIR/clock.log" 2>/dev/null || true
    exit 1
}
kill_pid() { [ -n "${1:-}" ] && kill "$1" 2>/dev/null || true; }
stop_session() {
    if [ -n "${SES_PID:-}" ]; then
        for c in $(pgrep -P "$SES_PID" 2>/dev/null || true); do kill_pid "$c"; done
        kill_pid "$SES_PID"; SES_PID=""
    fi
    kill_pid "${CK_PID:-}"; CK_PID=""
    sleep 1
}
cleanup() {
    stop_session
    kill_pid "${_XV:-}"; kill_pid "${DBUS_PID:-}"
    if [ -z "${V114_KEEP:-}" ]; then
        rm -rf "$LOCKDIR" "$HOME" "$TMPDIR" 2>/dev/null || true
    else
        echo "V114_KEEP tmp=$TMPDIR home=$HOME"
        rm -rf "$LOCKDIR" 2>/dev/null || true
    fi
}
trap cleanup EXIT

Xvfb $DISP -screen 0 1280x800x24 >/dev/null 2>&1 &
_XV=$!; sleep 1; export DISPLAY=$DISP
eval "$(dbus-daemon --session --fork --print-address=1 --print-pid=1 | awk 'NR==1{print "DBUS_SESSION_BUS_ADDRESS="$1} NR==2{print "DBUS_PID="$1}')"
export DBUS_SESSION_BUS_ADDRESS

check_label() { # $1 mode-tag
    python3 - "$TMPDIR/clock.log" <<'PYEOF' || fail "city label geometry ($1)"
import re, sys
rows = []
for l in open(sys.argv[1]):
    if l.startswith("CLOCK_CITY_LABEL "):
        rows.append(dict((k, int(v)) for k, v in
                         re.findall(r"(\w+)=(-?\d+)", l)))
assert rows, "no CLOCK_CITY_LABEL line"
for m in rows:
    assert m["x"] == 84 and m["w"] == 720 and m["time_x"] == 530, m
    # Box ends a spacing_lg (16) margin before the time.
    assert m["x"] + m["max_w"] <= m["time_x"] - 16 + 1, m
# Seeded long city: 78-char name and 78-char zone,
# both lines ellipsised into the box.
long_rows = [m for m in rows if m["name_chars"] == 78]
assert long_rows, rows
assert long_rows[-1]["name_w"] > long_rows[-1]["max_w"], long_rows[-1]
assert long_rows[-1]["tz_w"] > long_rows[-1]["max_w"], long_rows[-1]
# Seeded short city "London": both lines fit, unchanged.
short_rows = [m for m in rows if m["name_chars"] == 6]
assert short_rows, rows
assert short_rows[-1]["name_w"] <= short_rows[-1]["max_w"], short_rows[-1]
assert short_rows[-1]["tz_w"] <= short_rows[-1]["max_w"], short_rows[-1]
print("GUI_CLOCK_CITY_LABEL_OK name_w=%d tz_w=%d max_w=%d short_name_w=%d x=84 time_x=530"
      % (long_rows[-1]["name_w"], long_rows[-1]["tz_w"],
         long_rows[-1]["max_w"], short_rows[-1]["name_w"]))
PYEOF
}

run_mode() { # $1 mode, $2 shot
    printf 'mode = "%s"\n' "$1" > "$HOME/.config/markhor/theme.toml"
    : > "$TMPDIR/session.log"
    markhor-session >"$TMPDIR/session.log" 2>&1 &
    SES_PID=$!
    sleep 5
    grep -q "SESSION_STARTED" "$TMPDIR/session.log" || fail "session did not start ($1)"
    : > "$TMPDIR/clock.log"
    MARKHOR_CLOCK_GEOMETRY=160,90,720,560 markhor-clock >"$TMPDIR/clock.log" 2>&1 &
    CK_PID=$!
    i=0
    while [ $i -lt 30 ]; do
        grep -q "CLOCK_READY" "$TMPDIR/clock.log" && break
        sleep 1; i=$((i + 1))
    done
    grep -q "CLOCK_READY cities=2 alarms=0" "$TMPDIR/clock.log" \
      || fail "clock did not load 2 seeded cities ($1)"
    CWID=$(xdotool search --class markhor-clock | head -1)
    [ -n "$CWID" ] || CWID=$(xdotool search --name "Clock" | head -1)
    [ -n "$CWID" ] || fail "clock window not found ($1)"
    WX=$(xwininfo -id "$CWID" | awk '/Absolute upper-left X/ {print $4}')
    WY=$(xwininfo -id "$CWID" | awk '/Absolute upper-left Y/ {print $4}')
    echo "CLOCK_WINDOW x=$WX y=$WY cities=2"
    # World Clock is the default tab; let rows paint.
    sleep 1.5
    check_label "$1"
    sh scripts/ov-capture.sh "$OUT/$2" || fail "capture ($1)"
    kill_pid "$CK_PID"; CK_PID=""; sleep 0.5
    stop_session
}

run_mode light "light-clock-city-label.png"
run_mode dark "dark-clock-city-label.png"

python3 - <<'PYEOF' || fail "screenshots missing/identical"
import glob, hashlib
files = sorted(glob.glob("docs/screenshots/v0.0.114/*.png"))
assert len(files) == 2, files
hashes = {hashlib.md5(open(f, "rb").read()).hexdigest() for f in files}
assert len(hashes) == 2, "duplicate screenshots"
print("V114_SHOTS_OK", len(files))
PYEOF
python3 scripts/audit-broken-spaces.py "$OUT" || fail "broken spaces audit"
echo "V114_PROOF_OK"
