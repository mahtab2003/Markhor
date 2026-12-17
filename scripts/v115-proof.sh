#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# v115-proof.sh — v0.0.115 proof: Clock "Alarm
# ringing: {label}" line never runs under the
# Snooze/Dismiss buttons / past the window edge.
#
# Audit: draw_alarms painted the ringing line
# unbounded via draw_text at x=24, Snooze button
# at x=300, so a long user alarm label ran under
# the buttons and past the edge. v0.0.115 measures
# the line and ellipsises it via draw_text_box
# into the width left after the spacing_lg margin
# before the Snooze button (max_w=260 at default
# tokens, ending 16 before the button); a short
# label paints unchanged, ink at the same top-left
# origin as before.
#
# Deterministic gate: GUI under Xvfb, seeded scratch
# HOME clock.toml with one enabled alarm due in the
# current minute (sound None), so the real tick
# fires it and the ringing line paints: a 92-char
# label (107-char line, ellipsised) and "Gym"
# (18-char line, unchanged), light + dark; geometry
# checked arithmetically from the
# CLOCK_RINGING_LABEL log, captures
# docs/screenshots/v0.0.115/. PID-scoped cleanup.
set -e
cd "$(dirname "$0")/.."
export PATH="$HOME/.cargo/bin:$PWD/target/apt-tools/root/usr/bin:$PATH"
export LD_LIBRARY_PATH="$PWD/target/apt-tools/root/usr/lib/x86_64-linux-gnu${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}"
export CARGO_BUILD_JOBS=2 LIBRARY_PATH="$PWD/tools/lib"
export TMPDIR="$PWD/target/tmp-build"; mkdir -p "$TMPDIR"
cargo build 2>/dev/null
cargo build --examples 2>/dev/null
export PATH="$PWD/target/debug:$PATH"
OUT=docs/screenshots/v0.0.115
mkdir -p "$OUT"; rm -f "$OUT"/*.png "$OUT"/exclusions.json
. "$(dirname "$0")/proof-common.sh"
export HOME="$PWD/target/v115-home-$RUN_ID"
export TMPDIR="$PWD/target/v115-tmp-$RUN_ID"
rm -rf "$HOME" "$TMPDIR"
mkdir -p "$HOME/.config/markhor" "$HOME/Desktop" "$HOME/Documents" \
  "$HOME/Downloads" "$HOME/Pictures" "$HOME/Music" "$TMPDIR"
printf 'comp_mode = "on"\n' > "$HOME/.config/markhor/wm.toml"
export XDG_RUNTIME_DIR="$TMPDIR/run"; mkdir -p "$XDG_RUNTIME_DIR"; chmod 700 "$XDG_RUNTIME_DIR"
export SDL_AUDIODRIVER=dummy

fail() {
    echo "V115_FAIL: $1"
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
    if [ -z "${V115_KEEP:-}" ]; then
        rm -rf "$LOCKDIR" "$HOME" "$TMPDIR" 2>/dev/null || true
    else
        echo "V115_KEEP tmp=$TMPDIR home=$HOME"
        rm -rf "$LOCKDIR" 2>/dev/null || true
    fi
}
trap cleanup EXIT

Xvfb $DISP -screen 0 1280x800x24 >/dev/null 2>&1 &
_XV=$!; sleep 1; export DISPLAY=$DISP
eval "$(dbus-daemon --session --fork --print-address=1 --print-pid=1 | awk 'NR==1{print "DBUS_SESSION_BUS_ADDRESS="$1} NR==2{print "DBUS_PID="$1}')"
export DBUS_SESSION_BUS_ADDRESS

seed_alarm() { # $1 label-kind (long|short)
    # Seed one enabled alarm due in the current
    # minute; if the minute is about to roll over,
    # wait for the next one so the tick cannot miss.
    python3 - "$1" <<'PYEOF' || fail "seed alarm ($1)"
import os, sys, time
while time.localtime().tm_sec > 50:
    time.sleep(1)
now = time.localtime()
if sys.argv[1] == "long":
    label = ("Wake Up Extraordinarily Early For The Very Long "
             "Morning Routine Before Work Every Single Day")
    assert len(label) == 92, len(label)
else:
    label = "Gym"
lines = ["timer_secs = 600", "", "[[alarms]]",
         'id = "al-01"',
         'time = "%02d:%02d"' % (now.tm_hour, now.tm_min),
         'label = "%s"' % label,
         "enabled = true",
         'fired_date = ""',
         "repeat = []",
         'sound = "None"',
         "snooze_until = 0", ""]
path = os.path.join(os.environ["HOME"], ".config/markhor/clock.toml")
open(path, "w").write("\n".join(lines))
print("V115_SEED_OK kind=%s label_chars=%d" % (sys.argv[1], len(label)))
PYEOF
}

check_label() { # $1 mode-tag, $2 label-kind
    python3 - "$TMPDIR/clock.log" "$2" <<'PYEOF' || fail "ringing label geometry ($1 $2)"
import re, sys
rows = []
for l in open(sys.argv[1]):
    if l.startswith("CLOCK_RINGING_LABEL "):
        rows.append(dict((k, int(v)) for k, v in
                         re.findall(r"(\w+)=(-?\d+)", l)))
assert rows, "no CLOCK_RINGING_LABEL line"
m = rows[-1]
assert m["x"] == 24 and m["snooze_x"] == 300, m
# Box ends a spacing_lg (16) margin before Snooze.
assert m["x"] + m["max_w"] <= m["snooze_x"] - 16 + 1, m
if sys.argv[2] == "long":
    # "Alarm ringing: " + 92-char label = 107 chars,
    # ellipsised into the box.
    assert m["chars"] == 107, m
    assert m["line_w"] > m["max_w"], m
else:
    # "Alarm ringing: Gym" fits, unchanged.
    assert m["chars"] == 18, m
    assert m["line_w"] <= m["max_w"], m
print("GUI_CLOCK_RINGING_LABEL_OK kind=%s line_w=%d max_w=%d x=24 snooze_x=300"
      % (sys.argv[2], m["line_w"], m["max_w"]))
PYEOF
}

run_mode() { # $1 mode, $2 shot (or -), $3 label-kind
    printf 'mode = "%s"\n' "$1" > "$HOME/.config/markhor/theme.toml"
    : > "$TMPDIR/session.log"
    markhor-session >"$TMPDIR/session.log" 2>&1 &
    SES_PID=$!
    sleep 5
    grep -q "SESSION_STARTED" "$TMPDIR/session.log" || fail "session did not start ($1)"
    seed_alarm "$3"
    : > "$TMPDIR/clock.log"
    MARKHOR_CLOCK_GEOMETRY=160,90,720,560 markhor-clock >"$TMPDIR/clock.log" 2>&1 &
    CK_PID=$!
    i=0
    while [ $i -lt 30 ]; do
        grep -q "CLOCK_READY" "$TMPDIR/clock.log" && break
        sleep 1; i=$((i + 1))
    done
    grep -q "CLOCK_READY cities=4 alarms=1" "$TMPDIR/clock.log" \
      || fail "clock did not load the seeded alarm ($1)"
    CWID=$(xdotool search --class markhor-clock | head -1)
    [ -n "$CWID" ] || CWID=$(xdotool search --name "Clock" | head -1)
    [ -n "$CWID" ] || fail "clock window not found ($1)"
    WX=$(xwininfo -id "$CWID" | awk '/Absolute upper-left X/ {print $4}')
    WY=$(xwininfo -id "$CWID" | awk '/Absolute upper-left Y/ {print $4}')
    echo "CLOCK_WINDOW x=$WX y=$WY alarms=1 kind=$3"
    # The tick fires the due alarm within a second
    # and switches to the Alarms tab with the
    # ringing line; wait for its geometry log.
    i=0
    while [ $i -lt 30 ]; do
        grep -q "CLOCK_RINGING_LABEL" "$TMPDIR/clock.log" && break
        sleep 1; i=$((i + 1))
    done
    grep -q "CLOCK_RINGING_LABEL" "$TMPDIR/clock.log" \
      || fail "alarm did not ring ($1 $3)"
    sleep 1
    check_label "$1" "$3"
    if [ "$2" != "-" ]; then
        sh scripts/ov-capture.sh "$OUT/$2" || fail "capture ($1)"
    fi
    kill_pid "$CK_PID"; CK_PID=""; sleep 0.5
    stop_session
}

run_mode light "light-clock-ringing-label.png" long
run_mode light "-" short
run_mode dark "dark-clock-ringing-label.png" long
run_mode dark "-" short

python3 - <<'PYEOF' || fail "screenshots missing/identical"
import glob, hashlib
files = sorted(glob.glob("docs/screenshots/v0.0.115/*.png"))
assert len(files) == 2, files
hashes = {hashlib.md5(open(f, "rb").read()).hexdigest() for f in files}
assert len(hashes) == 2, "duplicate screenshots"
print("V115_SHOTS_OK", len(files))
PYEOF
python3 scripts/audit-broken-spaces.py "$OUT" || fail "broken spaces audit"
echo "V115_PROOF_OK"
