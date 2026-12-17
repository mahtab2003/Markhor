#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# v144-proof.sh — v0.0.144 proof: Clock Stopwatch
# control row / lap top derived from the measured
# elapsed ink, lap lines boxed, and the Alarms
# "No alarms" empty line boxed.
#
# Audit: draw_sw_timer painted the big elapsed at
# y=130 at font_size*4 with Start/Lap/Reset fixed
# at y=220 (x=24/142/260 w=110) and lap lines
# unbounded via draw_text from y=270, so at
# font_size 17 the elapsed ink ran under the
# buttons and lap lines / the fixed button row ran
# past narrow edges; draw_alarms painted "No
# alarms — add one below." unbounded at x=24.
# v0.0.144 drops the control row to clear the ink
# by the spacing_sm gap (never above 220), the lap
# top follows 50 px below it (never above 270),
# buttons shrink equally inside the spacing_lg
# margin, and lap / empty lines ellipsise into the
# width left after that margin.
#
# Deterministic gate: GUI under Xvfb, seeded
# scratch HOME (no alarms, so the empty line
# shows), no network: real session + real markhor-clock;
# geometry checked arithmetically from the
# CLOCK_STOPWATCH / CLOCK_NO_ALARMS logs at the
# default text size and at font_size 17 (light +
# dark captures of both tabs in
# docs/screenshots/v0.0.144/), then a real resize
# to 320 wide proves both cap inside the margin.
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
OUT=docs/screenshots/v0.0.144
mkdir -p "$OUT"; rm -f "$OUT"/*.png "$OUT"/exclusions.json
. "$(dirname "$0")/proof-common.sh"
export HOME="$PWD/target/v144-home-$RUN_ID"
export TMPDIR="$PWD/target/v144-tmp-$RUN_ID"
rm -rf "$HOME" "$TMPDIR"
mkdir -p "$HOME/.config/markhor" "$HOME/Desktop" \
  "$HOME/Documents" "$HOME/Downloads" "$HOME/Pictures" "$HOME/Music" \
  "$HOME/.local/share/markhor" "$HOME/.local/share/applications" "$TMPDIR"
printf 'comp_mode = "on"\n' > "$HOME/.config/markhor/wm.toml"
printf 'timer_secs = 600\n' > "$HOME/.config/markhor/clock.toml"
echo "V144_SEED_OK alarms=0"
export XDG_RUNTIME_DIR="$TMPDIR/run"; mkdir -p "$XDG_RUNTIME_DIR"; chmod 700 "$XDG_RUNTIME_DIR"
export SDL_AUDIODRIVER=dummy

fail() {
    echo "V144_FAIL: $1"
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
    if [ -z "${V144_KEEP:-}" ]; then
        rm -rf "$LOCKDIR" "$HOME" "$TMPDIR" 2>/dev/null || true
    else
        echo "V144_KEEP tmp=$TMPDIR home=$HOME"
        rm -rf "$LOCKDIR" 2>/dev/null || true
    fi
}
trap cleanup EXIT

Xvfb $DISP -screen 0 1280x800x24 >/dev/null 2>&1 &
_XV=$!; sleep 1; export DISPLAY=$DISP
eval "$(dbus-daemon --session --fork --print-address=1 --print-pid=1 | awk 'NR==1{print "DBUS_SESSION_BUS_ADDRESS="$1} NR==2{print "DBUS_PID="$1}')"
export DBUS_SESSION_BUS_ADDRESS

check_sw() { # $1 mode-tag, $2 default|large|narrow, $3 font_size_x10, $4 width
    python3 - "$TMPDIR/clock.log" "$2" "$3" "$4" <<'PYEOF' || fail "stopwatch geometry ($1 $2)"
import re, sys
rows = []
for l in open(sys.argv[1], errors="replace"):
    if l.startswith("CLOCK_STOPWATCH "):
        rows.append(dict((k, int(v)) for k, v in
                         re.findall(r"(\w+)=(-?\d+)", l)))
rows = [r for r in rows
        if r.get("font_size_x10") == int(sys.argv[3])
        and r.get("w") == int(sys.argv[4])]
assert rows, "no CLOCK_STOPWATCH line font_size_x10=%s w=%s" % (sys.argv[3], sys.argv[4])
m = rows[-1]
w = int(sys.argv[4])
assert m["x"] == 24 and m["start_x"] == 24, m
assert m["lap_x"] == 24 + m["btn_w"] + 8, m
assert m["reset_x"] == 24 + 2 * (m["btn_w"] + 8), m
assert m["control_end"] == m["reset_x"] + m["btn_w"], m
# Button row and lap lines keep the spacing_lg=16
# right margin; control row clears the big ink.
assert m["control_end"] <= w - 16, m
assert m["lap_max_w"] == w - 24 - 16, m
assert m["control_y"] >= 220, m
assert m["control_y"] >= m["big_ink_bottom"] + 8, m
assert m["lap_top"] == max(270, m["control_y"] + 50), m
assert m["laps"] == 2, m
assert m["widest_lap_w"] <= m["lap_max_w"], m
if sys.argv[2] == "default":
    # Old fixed geometry exactly.
    assert (m["control_y"], m["lap_top"], m["btn_w"],
            m["lap_x"], m["reset_x"], m["control_end"]) == \
        (220, 270, 110, 142, 260, 370), m
elif sys.argv[2] == "large":
    # font_size 17: row dropped clear of the ink.
    assert m["control_y"] > 220, m
    assert m["btn_w"] == 110, m
else:
    # Narrow 320: buttons shrink equally to 88,
    # ending at 304 inside the margin.
    assert m["btn_w"] == 88 and m["control_end"] == 304, m
    assert m["lap_max_w"] == 280, m
print("GUI_CLOCK_STOPWATCH_OK %s w=%d big_w=%d big_ink_bottom=%d control_y=%d lap_top=%d btn_w=%d control_end=%d widest_lap_w=%d lap_max_w=%d laps=%d"
      % (sys.argv[2], w, m["big_w"], m["big_ink_bottom"],
         m["control_y"], m["lap_top"], m["btn_w"],
         m["control_end"], m["widest_lap_w"], m["lap_max_w"],
         m["laps"]))
PYEOF
}

check_empty() { # $1 mode-tag, $2 default|large|narrow, $3 font, $4 width
    python3 - "$TMPDIR/clock.log" "$2" "$3" "$4" <<'PYEOF' || fail "no-alarms geometry ($1 $2)"
import re, sys
rows = []
for l in open(sys.argv[1], errors="replace"):
    if l.startswith("CLOCK_NO_ALARMS "):
        rows.append(dict((k, int(v)) for k, v in
                         re.findall(r"(\w+)=(-?\d+)", l)))
rows = [r for r in rows
        if r.get("font_size_x10") == int(sys.argv[3])
        and r.get("w") == int(sys.argv[4])]
assert rows, "no CLOCK_NO_ALARMS line font_size_x10=%s w=%s" % (sys.argv[3], sys.argv[4])
m = rows[-1]
w = int(sys.argv[4])
assert m["x"] == 24, m
assert m["max_w"] == w - 24 - 16, m
if sys.argv[2] != "narrow":
    assert m["line_w"] <= m["max_w"], m
print("GUI_CLOCK_NO_ALARMS_OK %s w=%d line_w=%d max_w=%d"
      % (sys.argv[2], w, m["line_w"], m["max_w"]))
PYEOF
}

rows_of() { # $1 log prefix, $2 font_size_x10, $3 width
    grep "^$1 font_size_x10=$2 " "$TMPDIR/clock.log" 2>/dev/null \
        | grep -c " w=$3\$" || true
}

wait_rows() { # $1 prefix, $2 font, $3 width, $4 fail-tag, $5 rows-before
    i=0
    while [ $i -lt 60 ]; do
        [ "$(rows_of "$1" "$2" "$3")" -gt "$5" ] && return 0
        sleep 1; i=$((i + 1))
    done
    fail "$4"
}

run_mode() { # $1 mode, $2 stopwatch-shot, $3 alarms-shot
    printf 'mode = "%s"\n' "$1" > "$HOME/.config/markhor/theme.toml"
    rm -f "$HOME/.config/markhor/metrics.toml"
    : > "$TMPDIR/session.log"
    markhor-session >"$TMPDIR/session.log" 2>&1 &
    SES_PID=$!
    sleep 5
    grep -q "SESSION_STARTED" "$TMPDIR/session.log" || fail "session did not start ($1)"
    : > "$TMPDIR/clock.log"
    MARKHOR_CLOCK_GEOMETRY=140,90,720,560 \
      markhor-clock >"$TMPDIR/clock.log" 2>&1 &
    CK_PID=$!
    i=0
    while [ $i -lt 30 ]; do
        grep -q "CLOCK_READY" "$TMPDIR/clock.log" && break
        sleep 1; i=$((i + 1))
    done
    grep -q "CLOCK_READY cities=4 alarms=0" "$TMPDIR/clock.log" \
      || fail "clock did not start ($1)"
    CWID=$(xdotool search --class markhor-clock | head -1)
    [ -n "$CWID" ] || CWID=$(xdotool search --name "Clock" | head -1)
    [ -n "$CWID" ] || fail "clock window not found ($1)"
    WX=$(xwininfo -id "$CWID" | awk '/Absolute upper-left X/ {print $4}')
    WY=$(xwininfo -id "$CWID" | awk '/Absolute upper-left Y/ {print $4}')
    echo "CLOCK_WINDOW x=$WX y=$WY w=720 ($1)"
    # Alarms tab (default tab 1 centre x=207): the
    # empty line boxes inside the margin.
    before=$(rows_of CLOCK_NO_ALARMS 110 720)
    xdotool mousemove $(($WX + 207)) $(($WY + 30)) click 1
    wait_rows CLOCK_NO_ALARMS 110 720 "no-alarms geometry not logged ($1 default)" "$before"
    check_empty "$1" default 110 720
    # Stopwatch tab (centre x=331): old fixed
    # geometry exactly at default text size. Run it
    # for real: Start, two laps, Stop.
    before=$(rows_of CLOCK_STOPWATCH 110 720)
    xdotool mousemove $(($WX + 331)) $(($WY + 30)) click 1
    wait_rows CLOCK_STOPWATCH 110 720 "stopwatch geometry not logged ($1 default)" "$before"
    sleep 1
    xdotool mousemove $(($WX + 79)) $(($WY + 233)) click 1
    sleep 1
    xdotool mousemove $(($WX + 197)) $(($WY + 233)) click 1
    sleep 1
    xdotool mousemove $(($WX + 197)) $(($WY + 233)) click 1
    sleep 1
    xdotool mousemove $(($WX + 79)) $(($WY + 233)) click 1
    sleep 1
    grep -q "CLOCK_SW_LAP count=2" "$TMPDIR/clock.log" \
      || fail "stopwatch laps not recorded ($1)"
    check_sw "$1" default 110 720
    # Larger text size: control row drops clear of
    # the elapsed ink; capture the Stopwatch tab.
    before=$(rows_of CLOCK_STOPWATCH 170 720)
    printf 'font_size = 17.0\n' > "$HOME/.config/markhor/metrics.toml"
    wait_rows CLOCK_STOPWATCH 170 720 "stopwatch geometry not logged ($1 large)" "$before"
    sleep 1
    check_sw "$1" large 170 720
    sh scripts/ov-capture.sh "$OUT/$2" || fail "capture ($1 stopwatch)"
    # Alarms tab at font_size 17 (tab 1 centre
    # x=250 at tab_w=147): empty line still boxed.
    before=$(rows_of CLOCK_NO_ALARMS 170 720)
    xdotool mousemove $(($WX + 250)) $(($WY + 30)) click 1
    wait_rows CLOCK_NO_ALARMS 170 720 "no-alarms geometry not logged ($1 large)" "$before"
    sleep 1
    check_empty "$1" large 170 720
    sh scripts/ov-capture.sh "$OUT/$3" || fail "capture ($1 alarms)"
    # Real resize to 320 wide on the Alarms tab,
    # then the Stopwatch tab (centre x=198 at
    # tab_w=65): both cap inside the margin.
    before=$(rows_of CLOCK_NO_ALARMS 170 320)
    xdotool windowsize "$CWID" 320 560; sleep 1
    wait_rows CLOCK_NO_ALARMS 170 320 "no-alarms geometry not logged ($1 narrow)" "$before"
    check_empty "$1" narrow 170 320
    before=$(rows_of CLOCK_STOPWATCH 170 320)
    xdotool mousemove $(($WX + 198)) $(($WY + 30)) click 1
    wait_rows CLOCK_STOPWATCH 170 320 "stopwatch geometry not logged ($1 narrow)" "$before"
    sleep 1
    check_sw "$1" narrow 170 320
    kill_pid "$CK_PID"; CK_PID=""; sleep 0.5
    stop_session
}

run_mode light "light-clock-stopwatch.png" "light-clock-alarms-empty.png"
run_mode dark "dark-clock-stopwatch.png" "dark-clock-alarms-empty.png"

python3 - <<'PYEOF' || fail "screenshots missing/identical"
import glob, hashlib
files = sorted(glob.glob("docs/screenshots/v0.0.144/*.png"))
assert len(files) == 4, files
hashes = {hashlib.md5(open(f, "rb").read()).hexdigest() for f in files}
assert len(hashes) == 4, "duplicate screenshots"
print("V144_SHOTS_OK", len(files))
PYEOF
python3 scripts/audit-broken-spaces.py "$OUT" || fail "broken spaces audit"
echo "V144_PROOF_OK"
