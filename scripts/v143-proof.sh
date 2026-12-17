#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# v143-proof.sh — v0.0.143 proof: Clock Timer
# "Minutes" label, field/buttons and preset
# buttons sized/placed to their measured labels.
#
# Audit: draw_sw_timer painted the "Minutes" label
# unbounded at x=24 with its field fixed at x=90
# and Set/Start/Reset fixed at x=172/290/408
# w=110, and the six presets in fixed 78 px
# buttons on an 86 px pitch, so at font_size 17
# the label ran under the field and "60 min"
# ellipsised inside the row_padding_x insets.
# v0.0.143 derives the field x from the measured
# label plus the spacing_sm gap (never left of
# 90), the buttons follow after spacing_sm gaps,
# and the equal preset width from the widest
# measured preset label plus row_padding_x insets
# (never narrower than 78), capped so both rows
# keep the spacing_lg right margin at narrow
# widths.
#
# Deterministic gate: GUI under Xvfb, seeded
# scratch HOME (two disabled alarms), no network:
# real session + real markhor-clock; geometry checked
# arithmetically from the CLOCK_TIMER log at the
# default text size and at font_size 17 (light +
# dark captures of the font_size 17 Timer tab in
# docs/screenshots/v0.0.143/), then a real resize
# to 320 wide proves both rows cap inside the
# margin. PID-scoped cleanup.
set -e
cd "$(dirname "$0")/.."
export PATH="$HOME/.cargo/bin:$PWD/target/apt-tools/root/usr/bin:$PATH"
export LD_LIBRARY_PATH="$PWD/target/apt-tools/root/usr/lib/x86_64-linux-gnu${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}"
export CARGO_BUILD_JOBS=2 LIBRARY_PATH="$PWD/tools/lib"
export TMPDIR="$PWD/target/tmp-build"; mkdir -p "$TMPDIR"
cargo build 2>/dev/null
cargo build --examples 2>/dev/null
export PATH="$PWD/target/debug:$PATH"
OUT=docs/screenshots/v0.0.143
mkdir -p "$OUT"; rm -f "$OUT"/*.png "$OUT"/exclusions.json
. "$(dirname "$0")/proof-common.sh"
export HOME="$PWD/target/v143-home-$RUN_ID"
export TMPDIR="$PWD/target/v143-tmp-$RUN_ID"
rm -rf "$HOME" "$TMPDIR"
mkdir -p "$HOME/.config/markhor" "$HOME/Desktop" \
  "$HOME/Documents" "$HOME/Downloads" "$HOME/Pictures" "$HOME/Music" \
  "$HOME/.local/share/markhor" "$HOME/.local/share/applications" "$TMPDIR"
printf 'comp_mode = "on"\n' > "$HOME/.config/markhor/wm.toml"
python3 - <<'PYEOF'
import os
lines = ["timer_secs = 600", ""]
for i, (tm, label) in enumerate([("06:30", "Wake up"),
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
print("V143_SEED_OK alarms=2")
PYEOF
export XDG_RUNTIME_DIR="$TMPDIR/run"; mkdir -p "$XDG_RUNTIME_DIR"; chmod 700 "$XDG_RUNTIME_DIR"
export SDL_AUDIODRIVER=dummy

fail() {
    echo "V143_FAIL: $1"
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
    if [ -z "${V143_KEEP:-}" ]; then
        rm -rf "$LOCKDIR" "$HOME" "$TMPDIR" 2>/dev/null || true
    else
        echo "V143_KEEP tmp=$TMPDIR home=$HOME"
        rm -rf "$LOCKDIR" 2>/dev/null || true
    fi
}
trap cleanup EXIT

Xvfb $DISP -screen 0 1280x800x24 >/dev/null 2>&1 &
_XV=$!; sleep 1; export DISPLAY=$DISP
eval "$(dbus-daemon --session --fork --print-address=1 --print-pid=1 | awk 'NR==1{print "DBUS_SESSION_BUS_ADDRESS="$1} NR==2{print "DBUS_PID="$1}')"
export DBUS_SESSION_BUS_ADDRESS


check_timer() { # $1 mode-tag, $2 default|large|narrow, $3 font_size_x10, $4 width
    python3 - "$TMPDIR/clock.log" "$2" "$3" "$4" <<'PYEOF' || fail "timer geometry ($1 $2)"
import re, sys
rows = []
for l in open(sys.argv[1], errors="replace"):
    if l.startswith("CLOCK_TIMER "):
        rows.append(dict((k, int(v)) for k, v in
                         re.findall(r"(\w+)=(-?\d+)", l)))
rows = [r for r in rows
        if r.get("font_size_x10") == int(sys.argv[3])
        and r.get("w") == int(sys.argv[4])]
assert rows, "no CLOCK_TIMER line font_size_x10=%s w=%s" % (sys.argv[3], sys.argv[4])
m = rows[-1]
w = int(sys.argv[4])
assert m["x"] == 24, m
# Label box ends a spacing_sm=8 gap before the field.
assert m["label_max"] == m["field_x"] - 24 - 8, m
assert m["start_x"] == m["set_x"] + m["btn_w"] + 8, m
assert m["reset_x"] == m["start_x"] + m["btn_w"] + 8, m
assert m["control_end"] == m["reset_x"] + m["btn_w"], m
assert m["preset_pitch"] == m["preset_w"] + 8, m
assert m["preset_end"] == 24 + 5 * m["preset_pitch"] + m["preset_w"], m
# Both rows keep the spacing_lg=16 right margin.
assert m["control_end"] <= w - 16, m
assert m["preset_end"] <= w - 16, m
# Control row clears the big countdown ink.
assert m["control_y"] >= 218, m
assert m["control_y"] >= m["big_ink_bottom"] + 8, m
assert m["preset_y"] == m["control_y"] + 50, m
if sys.argv[2] == "default":
    # Old fixed geometry exactly; both labels fit.
    assert (m["field_x"], m["set_x"], m["start_x"], m["reset_x"],
            m["btn_w"], m["preset_w"], m["preset_pitch"]) == \
        (90, 172, 290, 408, 110, 78, 86), m
    assert m["minutes_w"] <= m["label_max"], m
    assert m["widest_preset_w"] <= 78 - 20, m
    assert (m["control_y"], m["preset_y"]) == (218, 268), m
elif sys.argv[2] == "large":
    # font_size 17: field right of the full label,
    # presets widened so "60 min" fits unellipsised.
    assert m["field_x"] > 90, m
    assert m["minutes_w"] <= m["label_max"], m
    assert m["set_x"] >= m["field_x"] + 70 + 8, m
    assert m["preset_w"] > 78, m
    assert m["preset_w"] >= m["widest_preset_w"] + 20, m
    assert m["control_y"] > 218, m
else:
    # Narrow 320: presets cap to 40 ending at 304,
    # control buttons shrink equally inside margin.
    assert m["preset_w"] == 40 and m["preset_end"] == 304, m
    assert m["btn_w"] < 110, m
print("GUI_CLOCK_TIMER_OK %s w=%d minutes_w=%d label_max=%d field_x=%d set_x=%d start_x=%d reset_x=%d btn_w=%d widest_preset_w=%d preset_w=%d preset_pitch=%d control_end=%d preset_end=%d big_ink_bottom=%d control_y=%d preset_y=%d"
      % (sys.argv[2], w, m["minutes_w"], m["label_max"], m["field_x"],
         m["set_x"], m["start_x"], m["reset_x"], m["btn_w"],
         m["widest_preset_w"], m["preset_w"], m["preset_pitch"],
         m["control_end"], m["preset_end"], m["big_ink_bottom"],
         m["control_y"], m["preset_y"]))
PYEOF
}

rows_of() { # $1 log prefix, $2 font_size_x10, $3 width-or-empty
    if [ -n "$3" ]; then
        grep "^$1 font_size_x10=$2 " "$TMPDIR/clock.log" 2>/dev/null \
            | grep -c " w=$3 " || true
    else
        grep -c "^$1 font_size_x10=$2 " "$TMPDIR/clock.log" 2>/dev/null || true
    fi
}

wait_rows() { # $1 prefix, $2 font, $3 width, $4 fail-tag, $5 rows-before
    i=0
    while [ $i -lt 60 ]; do
        [ "$(rows_of "$1" "$2" "$3")" -gt "$5" ] && return 0
        sleep 1; i=$((i + 1))
    done
    fail "$4"
}

run_mode() { # $1 mode, $2 timer-shot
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
    grep -q "CLOCK_READY cities=4 alarms=2" "$TMPDIR/clock.log" \
      || fail "clock did not start ($1)"
    CWID=$(xdotool search --class markhor-clock | head -1)
    [ -n "$CWID" ] || CWID=$(xdotool search --name "Clock" | head -1)
    [ -n "$CWID" ] || fail "clock window not found ($1)"
    WX=$(xwininfo -id "$CWID" | awk '/Absolute upper-left X/ {print $4}')
    WY=$(xwininfo -id "$CWID" | awk '/Absolute upper-left Y/ {print $4}')
    echo "CLOCK_WINDOW x=$WX y=$WY w=720 ($1)"
    # Timer tab (default tab 3 centre x=455): old
    # fixed geometry exactly at default text size.
    before=$(rows_of CLOCK_TIMER 110 720)
    xdotool mousemove $(($WX + 455)) $(($WY + 30)) click 1
    wait_rows CLOCK_TIMER 110 720 "timer geometry not logged ($1 default)" "$before"
    check_timer "$1" default 110 720
    # Larger text size: field/buttons/presets move
    # and widen to fit; capture the Timer tab.
    before=$(rows_of CLOCK_TIMER 170 720)
    printf 'font_size = 17.0\n' > "$HOME/.config/markhor/metrics.toml"
    wait_rows CLOCK_TIMER 170 720 "timer geometry not logged ($1 large)" "$before"
    sleep 1
    check_timer "$1" large 170 720
    sh scripts/ov-capture.sh "$OUT/$2" || fail "capture ($1 timer)"
    # Real resize to 320 wide on the Timer tab:
    # both rows cap inside the right margin.
    before=$(rows_of CLOCK_TIMER 170 320)
    xdotool windowsize "$CWID" 320 560; sleep 1
    wait_rows CLOCK_TIMER 170 320 "timer geometry not logged ($1 narrow)" "$before"
    sleep 1
    check_timer "$1" narrow 170 320
    kill_pid "$CK_PID"; CK_PID=""; sleep 0.5
    stop_session
}

run_mode light "light-clock-timer.png"
run_mode dark "dark-clock-timer.png"

python3 - <<'PYEOF' || fail "screenshots missing/identical"
import glob, hashlib
files = sorted(glob.glob("docs/screenshots/v0.0.143/*.png"))
assert len(files) == 2, files
hashes = {hashlib.md5(open(f, "rb").read()).hexdigest() for f in files}
assert len(hashes) == 2, "duplicate screenshots"
print("V143_SHOTS_OK", len(files))
PYEOF
python3 scripts/audit-broken-spaces.py "$OUT" || fail "broken spaces audit"
echo "V143_PROOF_OK"
