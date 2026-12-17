#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# v141-proof.sh — v0.0.141 proof: Clock city-row
# name/tz lines separated, and "New alarm" heading
# bounded clear of its fields.
#
# Audit: draw_world centred the city name ink in a
# fixed 22 px box at the row top and the tz ink in
# a fixed 19 px box at y+21, so at font_size 17
# the name ink overlapped the tz line (visible in
# the v0.0.141 World Clock screenshots).
# draw_alarms painted the "New alarm" heading
# unbounded via draw_text at (24, h-128) with the
# fields at h-104, so at font_size 17 its ink
# overlapped the fields. v0.0.141 drops the tz box
# so its ink clears the name ink bottom by the
# spacing_xs gap (both boxes rise together if the
# tz ink would pass y+46; default boxes
# unchanged), and ellipsises the heading into
# max_w after the spacing_lg right margin with its
# y derived from the measured ink bottom plus the
# spacing_xs gap above the fields.
#
# Deterministic gate: GUI under Xvfb, seeded
# scratch HOME (two disabled alarms), no network:
# real session + real markhor-clock; geometry checked
# arithmetically from the CLOCK_CITY_LINES and
# CLOCK_NEW_ALARM logs at the default text size
# and at font_size 17 (light + dark captures of
# the font_size 17 World Clock and Alarms tabs in
# docs/screenshots/v0.0.141/), then a real resize
# to 320 wide proves the heading box shrinks with
# the window. PID-scoped cleanup.
set -e
cd "$(dirname "$0")/.."
export PATH="$HOME/.cargo/bin:$PWD/target/apt-tools/root/usr/bin:$PATH"
export LD_LIBRARY_PATH="$PWD/target/apt-tools/root/usr/lib/x86_64-linux-gnu${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}"
export CARGO_BUILD_JOBS=2 LIBRARY_PATH="$PWD/tools/lib"
export TMPDIR="$PWD/target/tmp-build"; mkdir -p "$TMPDIR"
cargo build 2>/dev/null
cargo build --examples 2>/dev/null
export PATH="$PWD/target/debug:$PATH"
OUT=docs/screenshots/v0.0.141
mkdir -p "$OUT"; rm -f "$OUT"/*.png "$OUT"/exclusions.json
. "$(dirname "$0")/proof-common.sh"
export HOME="$PWD/target/v141-home-$RUN_ID"
export TMPDIR="$PWD/target/v141-tmp-$RUN_ID"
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
print("V141_SEED_OK alarms=2")
PYEOF
export XDG_RUNTIME_DIR="$TMPDIR/run"; mkdir -p "$XDG_RUNTIME_DIR"; chmod 700 "$XDG_RUNTIME_DIR"
export SDL_AUDIODRIVER=dummy

fail() {
    echo "V141_FAIL: $1"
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
    if [ -z "${V141_KEEP:-}" ]; then
        rm -rf "$LOCKDIR" "$HOME" "$TMPDIR" 2>/dev/null || true
    else
        echo "V141_KEEP tmp=$TMPDIR home=$HOME"
        rm -rf "$LOCKDIR" 2>/dev/null || true
    fi
}
trap cleanup EXIT

Xvfb $DISP -screen 0 1280x800x24 >/dev/null 2>&1 &
_XV=$!; sleep 1; export DISPLAY=$DISP
eval "$(dbus-daemon --session --fork --print-address=1 --print-pid=1 | awk 'NR==1{print "DBUS_SESSION_BUS_ADDRESS="$1} NR==2{print "DBUS_PID="$1}')"
export DBUS_SESSION_BUS_ADDRESS

check_city() { # $1 mode-tag, $2 default|large, $3 font_size_x10
    python3 - "$TMPDIR/clock.log" "$2" "$3" <<'PYEOF' || fail "city lines geometry ($1 $2)"
import re, sys
rows = []
for l in open(sys.argv[1], errors="replace"):
    if l.startswith("CLOCK_CITY_LINES "):
        rows.append(dict((k, int(v)) for k, v in
                         re.findall(r"(\w+)=(-?\d+)", l)))
rows = [r for r in rows if r.get("font_size_x10") == int(sys.argv[3])]
assert rows, "no CLOCK_CITY_LINES line font_size_x10=%s" % sys.argv[3]
for m in rows:
    # Tz ink clears the name ink bottom by at least
    # spacing_xs=4 (x10 fields), stays inside the
    # 48 px pitch less 2, and the name ink top stays within
    # the scene node's 4 px reach above the row.
    assert m["tz_ink_top_x10"] - m["name_ink_bottom_x10"] >= 40, m
    assert m["tz_ink_bottom_x10"] <= (m["y"] + 46) * 10, m
    assert m["name_ink_top_x10"] >= (m["y"] - 4) * 10, m
m = rows[0]
if sys.argv[2] == "default":
    # Old fixed boxes exactly.
    assert m["name_box_y"] == m["y"], m
    assert m["tz_box_y"] == m["y"] + 21, m
else:
    # font_size 17: tz box dropped 4 px (old gap
    # 0.5 px); descender row (Tokyo) rises 2 px.
    assert m["name_box_y"] == m["y"], m
    assert m["tz_box_y"] == m["y"] + 25, m
    assert any(r["name_box_y"] == r["y"] - 2 for r in rows), rows
print("GUI_CLOCK_CITY_LINES_OK %s rows=%d name_box_y=%d tz_box_y=%d name_ink=%d..%d tz_ink=%d..%d"
      % (sys.argv[2], len(rows), m["name_box_y"], m["tz_box_y"],
         m["name_ink_top_x10"], m["name_ink_bottom_x10"],
         m["tz_ink_top_x10"], m["tz_ink_bottom_x10"]))
PYEOF
}

check_heading() { # $1 mode-tag, $2 default|large|narrow, $3 font_size_x10, $4 width
    python3 - "$TMPDIR/clock.log" "$2" "$3" "$4" <<'PYEOF' || fail "new-alarm heading geometry ($1 $2)"
import re, sys
rows = []
for l in open(sys.argv[1], errors="replace"):
    if l.startswith("CLOCK_NEW_ALARM "):
        rows.append(dict((k, int(v)) for k, v in
                         re.findall(r"(\w+)=(-?\d+)", l)))
rows = [r for r in rows
        if r.get("font_size_x10") == int(sys.argv[3])
        and r.get("w") == int(sys.argv[4])]
assert rows, "no CLOCK_NEW_ALARM line font_size_x10=%s w=%s" % (sys.argv[3], sys.argv[4])
m = rows[-1]
w = int(sys.argv[4])
# Box ends spacing_lg=16 before the right edge.
assert m["x"] == 24 and m["max_w"] == w - 40, m
assert m["x"] + m["max_w"] == w - 16, m
# Heading ink clears the fields by at least
# spacing_xs, never below the old h-128 origin.
assert m["ink_bottom"] <= m["field_y"] - 4, m
assert m["field_y"] == m["h"] - 104, m
assert m["heading_y"] <= m["h"] - 128, m
if sys.argv[2] == "default":
    assert m["heading_y"] == m["h"] - 128, m
    assert m["heading_w"] == 78 and m["max_w"] == 680, m
else:
    # font_size 17: heading rose 5 px clear of the
    # fields (old ink bottom h-103 over field h-104).
    assert m["heading_y"] == m["h"] - 133, m
    assert m["ink_bottom"] == m["h"] - 108, m
    assert m["heading_w"] == 121, m
print("GUI_CLOCK_NEW_ALARM_OK %s w=%d heading_w=%d max_w=%d heading_y=%d field_y=%d ink=%d..%d"
      % (sys.argv[2], w, m["heading_w"], m["max_w"], m["heading_y"],
         m["field_y"], m["ink_top"], m["ink_bottom"]))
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
    # Default text size: old city boxes exactly.
    wait_rows CLOCK_CITY_LINES 110 "" "city lines geometry not logged ($1 default)" 0
    check_city "$1" default 110
    before=$(rows_of CLOCK_NEW_ALARM 110 720)
    xdotool mousemove $(($WX + 207)) $(($WY + 30)) click 1
    wait_rows CLOCK_NEW_ALARM 110 720 "heading geometry not logged ($1 default)" "$before"
    check_heading "$1" default 110 720
    xdotool mousemove $(($WX + 83)) $(($WY + 30)) click 1; sleep 1
    # Larger text size: city lines separate;
    # capture the World Clock tab.
    before=$(rows_of CLOCK_CITY_LINES 170 "")
    printf 'font_size = 17.0\n' > "$HOME/.config/markhor/metrics.toml"
    wait_rows CLOCK_CITY_LINES 170 "" "city lines geometry not logged ($1 large)" "$before"
    sleep 1
    check_city "$1" large 170
    sh scripts/ov-capture.sh "$OUT/$2" || fail "capture ($1 world)"
    # Alarms tab at font_size 17: heading risen
    # clear of the fields; capture it.
    before=$(rows_of CLOCK_NEW_ALARM 170 720)
    xdotool mousemove $(($WX + 207)) $(($WY + 30)) click 1
    wait_rows CLOCK_NEW_ALARM 170 720 "heading geometry not logged ($1 large)" "$before"
    sleep 1
    check_heading "$1" large 170 720
    sh scripts/ov-capture.sh "$OUT/$3" || fail "capture ($1 alarms)"
    # Real resize to 320 wide on the Alarms tab:
    # the heading box shrinks with the window.
    before=$(rows_of CLOCK_NEW_ALARM 170 320)
    xdotool windowsize "$CWID" 320 560; sleep 1
    wait_rows CLOCK_NEW_ALARM 170 320 "heading geometry not logged ($1 narrow)" "$before"
    sleep 1
    check_heading "$1" narrow 170 320
    kill_pid "$CK_PID"; CK_PID=""; sleep 0.5
    stop_session
}

run_mode light "light-clock-city-lines.png" "light-clock-new-alarm.png"
run_mode dark "dark-clock-city-lines.png" "dark-clock-new-alarm.png"

python3 - <<'PYEOF' || fail "screenshots missing/identical"
import glob, hashlib
files = sorted(glob.glob("docs/screenshots/v0.0.141/*.png"))
assert len(files) == 4, files
hashes = {hashlib.md5(open(f, "rb").read()).hexdigest() for f in files}
assert len(hashes) == 4, "duplicate screenshots"
print("V141_SHOTS_OK", len(files))
PYEOF
python3 scripts/audit-broken-spaces.py "$OUT" || fail "broken spaces audit"
echo "V141_PROOF_OK"
