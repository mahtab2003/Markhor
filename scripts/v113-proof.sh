#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# v113-proof.sh — v0.0.113 proof: Clock alarm row
# label line never runs under the toggle pill / past
# the window edge.
#
# Audit: draw_alarms painted the "label · days ·
# sound" line unbounded via draw_text_vcenter at
# x=110, toggle pill at w-130, so a long user alarm
# label ran under the pill and past the edge.
# v0.0.113 measures the line and ellipsises it via
# draw_text_box_vcenter into the width left after
# the spacing_lg margin before the pill (max_w=464
# at the default 720-wide window, ending 16 before
# the pill); a short label paints unchanged, ink
# still vertically centred and left-aligned.
#
# Deterministic gate: GUI under Xvfb, seeded scratch
# HOME clock.toml with two disabled alarms: a
# 92-char label (ellipsised) and "Gym" (unchanged);
# geometry checked arithmetically from the
# CLOCK_ALARM_LABEL log, light + dark captures
# docs/screenshots/v0.0.113/. PID-scoped cleanup.
set -e
cd "$(dirname "$0")/.."
export PATH="$HOME/.cargo/bin:$PWD/target/apt-tools/root/usr/bin:$PATH"
export LD_LIBRARY_PATH="$PWD/target/apt-tools/root/usr/lib/x86_64-linux-gnu${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}"
export CARGO_BUILD_JOBS=2 LIBRARY_PATH="$PWD/tools/lib"
export TMPDIR="$PWD/target/tmp-build"; mkdir -p "$TMPDIR"
cargo build 2>/dev/null
cargo build --examples 2>/dev/null
export PATH="$PWD/target/debug:$PATH"
OUT=docs/screenshots/v0.0.113
mkdir -p "$OUT"; rm -f "$OUT"/*.png "$OUT"/exclusions.json
. "$(dirname "$0")/proof-common.sh"
export HOME="$PWD/target/v113-home-$RUN_ID"
export TMPDIR="$PWD/target/v113-tmp-$RUN_ID"
rm -rf "$HOME" "$TMPDIR"
mkdir -p "$HOME/.config/markhor" "$HOME/Desktop" "$HOME/Documents" \
  "$HOME/Downloads" "$HOME/Pictures" "$HOME/Music" "$TMPDIR"
printf 'comp_mode = "on"\n' > "$HOME/.config/markhor/wm.toml"
python3 - <<'PYEOF'
import os
long_label = ("Wake Up Extraordinarily Early For The Very Long "
              "Morning Routine Before Work Every Single Day")
assert len(long_label) == 92, len(long_label)
lines = ["timer_secs = 600", ""]
for i, (tm, label) in enumerate([("06:30", long_label),
                                ("07:30", "Gym")]):
    lines += ["[[alarms]]",
              'id = "al-%02d"' % (i + 1),
              'time = "%s"' % tm,
              'label = "%s"' % label,
              "enabled = false",
              'fired_date = ""',
              "repeat = []",
              'sound = "Default"',
              "snooze_until = 0", ""]
path = os.path.join(os.environ["HOME"], ".config/markhor/clock.toml")
open(path, "w").write("\n".join(lines))
# Line painted: "<label> · Every day · Default".
print("V113_SEED_OK long_chars=%d short_chars=%d"
      % (len(long_label) + 22, 3 + 22))
PYEOF
export XDG_RUNTIME_DIR="$TMPDIR/run"; mkdir -p "$XDG_RUNTIME_DIR"; chmod 700 "$XDG_RUNTIME_DIR"
export SDL_AUDIODRIVER=dummy

fail() {
    echo "V113_FAIL: $1"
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
    if [ -z "${V113_KEEP:-}" ]; then
        rm -rf "$LOCKDIR" "$HOME" "$TMPDIR" 2>/dev/null || true
    else
        echo "V113_KEEP tmp=$TMPDIR home=$HOME"
        rm -rf "$LOCKDIR" 2>/dev/null || true
    fi
}
trap cleanup EXIT

Xvfb $DISP -screen 0 1280x800x24 >/dev/null 2>&1 &
_XV=$!; sleep 1; export DISPLAY=$DISP
eval "$(dbus-daemon --session --fork --print-address=1 --print-pid=1 | awk 'NR==1{print "DBUS_SESSION_BUS_ADDRESS="$1} NR==2{print "DBUS_PID="$1}')"
export DBUS_SESSION_BUS_ADDRESS

check_label() { # $1 mode-tag
    python3 - "$TMPDIR/clock.log" <<'PYEOF' || fail "alarm label geometry ($1)"
import re, sys
rows = []
for l in open(sys.argv[1]):
    if l.startswith("CLOCK_ALARM_LABEL "):
        rows.append(dict((k, int(v)) for k, v in
                         re.findall(r"(\w+)=(-?\d+)", l)))
assert rows, "no CLOCK_ALARM_LABEL line"
for m in rows:
    assert m["x"] == 110 and m["w"] == 720 and m["pill_x"] == 590, m
    # Box ends a spacing_lg (16) margin before the pill.
    assert m["x"] + m["max_w"] <= m["pill_x"] - 16 + 1, m
# Seeded long label: 92 chars + " · Every day · Default"
# = 114 chars, ellipsised into the box.
long_rows = [m for m in rows if m["chars"] == 114]
assert long_rows, rows
assert long_rows[-1]["line_w"] > long_rows[-1]["max_w"], long_rows[-1]
# Seeded short label "Gym": 25-char line, fits, unchanged.
short_rows = [m for m in rows if m["chars"] == 25]
assert short_rows, rows
assert short_rows[-1]["line_w"] <= short_rows[-1]["max_w"], short_rows[-1]
print("GUI_CLOCK_ALARM_LABEL_OK long_w=%d max_w=%d short_w=%d x=110 pill_x=590"
      % (long_rows[-1]["line_w"], long_rows[-1]["max_w"],
         short_rows[-1]["line_w"]))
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
    grep -q "CLOCK_READY cities=4 alarms=2" "$TMPDIR/clock.log" \
      || fail "clock did not load 2 seeded alarms ($1)"
    CWID=$(xdotool search --class markhor-clock | head -1)
    [ -n "$CWID" ] || CWID=$(xdotool search --name "Clock" | head -1)
    [ -n "$CWID" ] || fail "clock window not found ($1)"
    WX=$(xwininfo -id "$CWID" | awk '/Absolute upper-left X/ {print $4}')
    WY=$(xwininfo -id "$CWID" | awk '/Absolute upper-left Y/ {print $4}')
    echo "CLOCK_WINDOW x=$WX y=$WY alarms=2"
    sleep 1
    # Alarms tab (second segmented button).
    xdotool mousemove $(($WX + 207)) $(($WY + 30)) click 1; sleep 1.5
    check_label "$1"
    sh scripts/ov-capture.sh "$OUT/$2" || fail "capture ($1)"
    kill_pid "$CK_PID"; CK_PID=""; sleep 0.5
    stop_session
}

run_mode light "light-clock-alarm-label.png"
run_mode dark "dark-clock-alarm-label.png"

python3 - <<'PYEOF' || fail "screenshots missing/identical"
import glob, hashlib
files = sorted(glob.glob("docs/screenshots/v0.0.113/*.png"))
assert len(files) == 2, files
hashes = {hashlib.md5(open(f, "rb").read()).hexdigest() for f in files}
assert len(hashes) == 2, "duplicate screenshots"
print("V113_SHOTS_OK", len(files))
PYEOF
python3 scripts/audit-broken-spaces.py "$OUT" || fail "broken spaces audit"
echo "V113_PROOF_OK"
