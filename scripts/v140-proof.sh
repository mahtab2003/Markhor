#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# v140-proof.sh — v0.0.140 proof: Clock Add-city
# label bounded clear of its field, and alarm-row
# label shifted clear of the alarm time.
#
# Audit: draw_world painted the "Add city (IANA
# zone, e.g. Asia/Karachi)" label unbounded via
# draw_text at (24, h-76), with the field at h-54,
# so at font_size 17 its ink bottom (rel 31)
# overlapped the field and its 405 px width ran
# past narrow edges. draw_alarms painted the alarm
# time unbounded at x=24 in font_size*1.7 bold with
# the label at fixed x=110, so at font_size 17 the
# 99 px time ended at 128 under the label.
# v0.0.140 ellipsises the Add-city label into max_w
# after the spacing_lg right margin (680 at the
# default 720-wide window) and derives its y from
# the measured ink bottom plus the spacing_xs gap
# above the field (never below the old h-76;
# default label_y=h-78, font_size 17 label_y=h-89,
# ink bottom h-58 either way). The
# alarm label x derives from the measured time
# width plus the spacing_sm gap (never left of the
# old 110; font_size 17 label_x=131, max_w=443,
# still ending 16 before the toggle pill) and the
# time ellipsises before the label. Default alarm
# label x unchanged.
#
# Deterministic gate: GUI under Xvfb, seeded
# scratch HOME (two disabled alarms), no network:
# real session + real markhor-clock; geometry checked
# arithmetically from the CLOCK_ADD_CITY and
# CLOCK_ALARM_LABEL logs at the default text size
# and at font_size 17 (light + dark captures of
# the font_size 17 World Clock and Alarms tabs in
# docs/screenshots/v0.0.140/), then a real resize
# to 320 wide proves the Add-city label ellipsises
# inside the narrow window. PID-scoped cleanup.
set -e
cd "$(dirname "$0")/.."
export PATH="$HOME/.cargo/bin:$PWD/target/apt-tools/root/usr/bin:$PATH"
export LD_LIBRARY_PATH="$PWD/target/apt-tools/root/usr/lib/x86_64-linux-gnu${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}"
export CARGO_BUILD_JOBS=2 LIBRARY_PATH="$PWD/tools/lib"
export TMPDIR="$PWD/target/tmp-build"; mkdir -p "$TMPDIR"
cargo build 2>/dev/null
cargo build --examples 2>/dev/null
export PATH="$PWD/target/debug:$PATH"
OUT=docs/screenshots/v0.0.140
mkdir -p "$OUT"; rm -f "$OUT"/*.png "$OUT"/exclusions.json
. "$(dirname "$0")/proof-common.sh"
export HOME="$PWD/target/v140-home-$RUN_ID"
export TMPDIR="$PWD/target/v140-tmp-$RUN_ID"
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
print("V140_SEED_OK alarms=2")
PYEOF
export XDG_RUNTIME_DIR="$TMPDIR/run"; mkdir -p "$XDG_RUNTIME_DIR"; chmod 700 "$XDG_RUNTIME_DIR"
export SDL_AUDIODRIVER=dummy

fail() {
    echo "V140_FAIL: $1"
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
    if [ -z "${V140_KEEP:-}" ]; then
        rm -rf "$LOCKDIR" "$HOME" "$TMPDIR" 2>/dev/null || true
    else
        echo "V140_KEEP tmp=$TMPDIR home=$HOME"
        rm -rf "$LOCKDIR" 2>/dev/null || true
    fi
}
trap cleanup EXIT

Xvfb $DISP -screen 0 1280x800x24 >/dev/null 2>&1 &
_XV=$!; sleep 1; export DISPLAY=$DISP
eval "$(dbus-daemon --session --fork --print-address=1 --print-pid=1 | awk 'NR==1{print "DBUS_SESSION_BUS_ADDRESS="$1} NR==2{print "DBUS_PID="$1}')"
export DBUS_SESSION_BUS_ADDRESS

check_add() { # $1 mode-tag, $2 default|large|narrow, $3 font_size_x10, $4 width
    python3 - "$TMPDIR/clock.log" "$2" "$3" "$4" <<'PYEOF' || fail "add-city geometry ($1 $2)"
import re, sys
rows = []
for l in open(sys.argv[1], errors="replace"):
    if l.startswith("CLOCK_ADD_CITY "):
        rows.append(dict((k, int(v)) for k, v in
                         re.findall(r"(\w+)=(-?\d+)", l)))
rows = [r for r in rows
        if r.get("font_size_x10") == int(sys.argv[3])
        and r.get("w") == int(sys.argv[4])]
assert rows, "no CLOCK_ADD_CITY line font_size_x10=%s w=%s" % (sys.argv[3], sys.argv[4])
m = rows[-1]
w = int(sys.argv[4])
# Box ends spacing_lg=16 before the right edge.
assert m["x"] == 24 and m["max_w"] == w - 40, m
assert m["x"] + m["max_w"] == w - 16, m
# Label ink clears the field by at least spacing_xs.
assert m["ink_bottom"] <= m["field_y"] - 4, m
assert m["field_y"] == m["h"] - 54, m
if sys.argv[2] == "default":
    # Label rose 2 px for the spacing_xs gap (old
    # ink bottom h-56, only 2 px above the field);
    # 258 px label fits the box.
    assert m["label_y"] == m["h"] - 78, m
    assert m["ink_bottom"] == m["h"] - 58, m
    assert m["max_w"] == 680 and m["label_w"] == 258, m
elif sys.argv[2] == "large":
    # font_size 17: label rose clear of the field
    # (old ink bottom h-49 over the field at h-54).
    assert m["label_y"] == m["h"] - 89, m
    assert m["ink_bottom"] == m["h"] - 58, m
    assert m["label_w"] == 405, m
    assert m["label_w"] <= m["max_w"], m
else:
    # Narrow 320-wide window at font_size 17: the
    # 405 px label overflows max_w=280 unbounded, so
    # the box genuinely ellipsises it inside.
    assert m["max_w"] == 280 and m["label_y"] == m["h"] - 89, m
    assert m["label_w"] > m["max_w"], m
print("GUI_CLOCK_ADD_CITY_OK %s w=%d label_w=%d max_w=%d label_y=%d field_y=%d ink=%d..%d"
      % (sys.argv[2], w, m["label_w"], m["max_w"], m["label_y"],
         m["field_y"], m["ink_top"], m["ink_bottom"]))
PYEOF
}

check_alarm() { # $1 mode-tag, $2 default|large, $3 font_size_x10
    python3 - "$TMPDIR/clock.log" "$2" "$3" <<'PYEOF' || fail "alarm row geometry ($1 $2)"
import re, sys
rows = []
for l in open(sys.argv[1], errors="replace"):
    if l.startswith("CLOCK_ALARM_LABEL "):
        rows.append(dict((k, int(v)) for k, v in
                         re.findall(r"(\w+)=(-?\d+)", l)))
rows = [r for r in rows if r.get("font_size_x10") == int(sys.argv[3])]
assert rows, "no CLOCK_ALARM_LABEL line font_size_x10=%s" % sys.argv[3]
for m in rows:
    assert m["w"] == 720 and m["pill_x"] == 590, m
    # Time ends at least spacing_sm before the label;
    # label box ends spacing_lg before the pill.
    assert 24 + m["time_w"] <= m["x"] - 8, m
    assert m["x"] + m["max_w"] == m["pill_x"] - 16, m
m = rows[-1]
if sys.argv[2] == "default":
    # Old fixed label x exactly.
    assert m["x"] == 110 and m["max_w"] == 464, m
else:
    # font_size 17: 99 px time ends at 123, label
    # shifted to 131 (old x=110 sat under the time).
    assert m["time_w"] == 99, m
    assert m["x"] == 131 and m["max_w"] == 443, m
print("GUI_CLOCK_ALARM_ROW_OK %s time_w=%d x=%d max_w=%d pill_x=%d"
      % (sys.argv[2], m["time_w"], m["x"], m["max_w"], m["pill_x"]))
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

run_mode() { # $1 mode, $2 world-shot, $3 alarms-shot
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
    # Default text size: old positions exactly.
    wait_rows CLOCK_ADD_CITY 110 720 "add-city geometry not logged ($1 default)" 0
    check_add "$1" default 110 720
    before=$(rows_of CLOCK_ALARM_LABEL 110 "")
    xdotool mousemove $(($WX + 207)) $(($WY + 30)) click 1
    wait_rows CLOCK_ALARM_LABEL 110 "" "alarm row geometry not logged ($1 default)" "$before"
    check_alarm "$1" default 110
    xdotool mousemove $(($WX + 83)) $(($WY + 30)) click 1; sleep 1
    # Larger text size: label rises clear of the
    # field; capture the World Clock tab.
    before=$(rows_of CLOCK_ADD_CITY 170 720)
    printf 'font_size = 17.0\n' > "$HOME/.config/markhor/metrics.toml"
    wait_rows CLOCK_ADD_CITY 170 720 "add-city geometry not logged ($1 large)" "$before"
    sleep 1
    check_add "$1" large 170 720
    sh scripts/ov-capture.sh "$OUT/$2" || fail "capture ($1 world)"
    # Alarms tab at font_size 17: label shifted
    # clear of the time; capture it.
    before=$(rows_of CLOCK_ALARM_LABEL 170 "")
    xdotool mousemove $(($WX + 207)) $(($WY + 30)) click 1
    wait_rows CLOCK_ALARM_LABEL 170 "" "alarm row geometry not logged ($1 large)" "$before"
    sleep 1
    check_alarm "$1" large 170
    sh scripts/ov-capture.sh "$OUT/$3" || fail "capture ($1 alarms)"
    # Real resize to 320 wide on the World Clock
    # tab: the Add-city label must ellipsise inside
    # the narrow window.
    xdotool mousemove $(($WX + 83)) $(($WY + 30)) click 1; sleep 1
    before=$(rows_of CLOCK_ADD_CITY 170 320)
    xdotool windowsize "$CWID" 320 560; sleep 1
    wait_rows CLOCK_ADD_CITY 170 320 "add-city geometry not logged ($1 narrow)" "$before"
    sleep 1
    check_add "$1" narrow 170 320
    kill_pid "$CK_PID"; CK_PID=""; sleep 0.5
    stop_session
}

run_mode light "light-clock-add-city.png" "light-clock-alarm-time.png"
run_mode dark "dark-clock-add-city.png" "dark-clock-alarm-time.png"

python3 - <<'PYEOF' || fail "screenshots missing/identical"
import glob, hashlib
files = sorted(glob.glob("docs/screenshots/v0.0.140/*.png"))
assert len(files) == 4, files
hashes = {hashlib.md5(open(f, "rb").read()).hexdigest() for f in files}
assert len(hashes) == 4, "duplicate screenshots"
print("V140_SHOTS_OK", len(files))
PYEOF
python3 scripts/audit-broken-spaces.py "$OUT" || fail "broken spaces audit"
echo "V140_PROOF_OK"
