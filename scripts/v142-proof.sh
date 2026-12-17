#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# v142-proof.sh — v0.0.142 proof: Clock segmented
# tab labels and alarm day/Sound buttons sized to
# their measured labels.
#
# Audit: draw_body painted the four tabs in fixed
# 118 px buttons and draw_alarms the seven day
# buttons in fixed 46 px buttons (52 px pitch,
# Sound fixed at x=396 w=110), so at font_size 17
# the tab labels ellipsised ("World ...",
# "Stopwa..."), every day label ellipsised to
# "..." and "Sound: Default" truncated ("Sound...",
# visible in the v0.0.141 screenshots). v0.0.142
# derives the equal tab width and the day/Sound
# widths from the measured labels plus the
# row_padding_x insets (never narrower than the
# old fixed widths; the tab row is unchanged at
# the default text size, the day row widens even
# there because its labels never fitted), capped
# so both rows keep the
# spacing_lg right margin at narrow widths.
#
# Deterministic gate: GUI under Xvfb, seeded
# scratch HOME (two disabled alarms), no network:
# real session + real markhor-clock; geometry checked
# arithmetically from the CLOCK_TABS and
# CLOCK_DAY_ROW logs at the default text size and
# at font_size 17 (light + dark captures of the
# font_size 17 World Clock and Alarms tabs in
# docs/screenshots/v0.0.142/), then a real resize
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
OUT=docs/screenshots/v0.0.142
mkdir -p "$OUT"; rm -f "$OUT"/*.png "$OUT"/exclusions.json
. "$(dirname "$0")/proof-common.sh"
export HOME="$PWD/target/v142-home-$RUN_ID"
export TMPDIR="$PWD/target/v142-tmp-$RUN_ID"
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
print("V142_SEED_OK alarms=2")
PYEOF
export XDG_RUNTIME_DIR="$TMPDIR/run"; mkdir -p "$XDG_RUNTIME_DIR"; chmod 700 "$XDG_RUNTIME_DIR"
export SDL_AUDIODRIVER=dummy

fail() {
    echo "V142_FAIL: $1"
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
    if [ -z "${V142_KEEP:-}" ]; then
        rm -rf "$LOCKDIR" "$HOME" "$TMPDIR" 2>/dev/null || true
    else
        echo "V142_KEEP tmp=$TMPDIR home=$HOME"
        rm -rf "$LOCKDIR" 2>/dev/null || true
    fi
}
trap cleanup EXIT

Xvfb $DISP -screen 0 1280x800x24 >/dev/null 2>&1 &
_XV=$!; sleep 1; export DISPLAY=$DISP
eval "$(dbus-daemon --session --fork --print-address=1 --print-pid=1 | awk 'NR==1{print "DBUS_SESSION_BUS_ADDRESS="$1} NR==2{print "DBUS_PID="$1}')"
export DBUS_SESSION_BUS_ADDRESS


check_tabs() { # $1 mode-tag, $2 default|large|narrow, $3 font_size_x10, $4 width
    python3 - "$TMPDIR/clock.log" "$2" "$3" "$4" <<'PYEOF' || fail "tab geometry ($1 $2)"
import re, sys
rows = []
for l in open(sys.argv[1], errors="replace"):
    if l.startswith("CLOCK_TABS "):
        rows.append(dict((k, int(v)) for k, v in
                         re.findall(r"(\w+)=(-?\d+)", l)))
rows = [r for r in rows
        if r.get("font_size_x10") == int(sys.argv[3])
        and r.get("w") == int(sys.argv[4])]
assert rows, "no CLOCK_TABS line font_size_x10=%s w=%s" % (sys.argv[3], sys.argv[4])
m = rows[-1]
w = int(sys.argv[4])
assert m["x"] == 24, m
assert m["row_end"] == 24 + 3 * (m["tab_w"] + 6) + m["tab_w"], m
# Row keeps the spacing_lg=16 right margin.
assert m["row_end"] <= w - 16, m
if sys.argv[2] == "default":
    # Old fixed width exactly; widest label fits
    # inside the row_padding_x=10 insets.
    assert m["tab_w"] == 118, m
    assert m["widest_w"] <= 118 - 20, m
elif sys.argv[2] == "large":
    # font_size 17: tabs widened past the old 118
    # so the widest label fits unellipsised.
    assert m["tab_w"] > 118, m
    assert m["tab_w"] >= m["widest_w"] + 20, m
else:
    # Narrow 320: equal width caps at 65 so the
    # row ends at 302, inside the margin.
    assert m["tab_w"] == 65 and m["row_end"] == 302, m
print("GUI_CLOCK_TABS_OK %s w=%d widest_w=%d tab_w=%d row_end=%d"
      % (sys.argv[2], w, m["widest_w"], m["tab_w"], m["row_end"]))
PYEOF
}

check_day_row() { # $1 mode-tag, $2 default|large|narrow, $3 font_size_x10, $4 width
    python3 - "$TMPDIR/clock.log" "$2" "$3" "$4" <<'PYEOF' || fail "day-row geometry ($1 $2)"
import re, sys
rows = []
for l in open(sys.argv[1], errors="replace"):
    if l.startswith("CLOCK_DAY_ROW "):
        rows.append(dict((k, int(v)) for k, v in
                         re.findall(r"(\w+)=(-?\d+)", l)))
rows = [r for r in rows
        if r.get("font_size_x10") == int(sys.argv[3])
        and r.get("w") == int(sys.argv[4])]
assert rows, "no CLOCK_DAY_ROW line font_size_x10=%s w=%s" % (sys.argv[3], sys.argv[4])
m = rows[-1]
w = int(sys.argv[4])
assert m["x"] == 24, m
assert m["pitch"] == m["day_w"] + 4, m
assert m["sound_x"] == 24 + 6 * m["pitch"] + m["day_w"] + 8, m
assert m["row_end"] == m["sound_x"] + m["sound_w"], m
assert m["row_end"] <= w - 16, m
if sys.argv[2] == "default":
    # Measured default labels (widest day 31,
    # "Sound: Default" 102) never fitted the old
    # fixed 46/110: the row widens to fit both.
    assert (m["day_w"], m["pitch"], m["sound_x"], m["sound_w"]) == (47, 51, 385, 122), m
    assert m["widest_day_w"] == 31 and m["sound_label_w"] == 102, m
    assert m["day_w"] >= m["widest_day_w"] + 16, m
    assert m["sound_w"] >= m["sound_label_w"] + 20, m
elif sys.argv[2] == "large":
    # font_size 17: day and Sound buttons widened
    # so their labels fit unellipsised.
    assert m["day_w"] > 46, m
    assert m["day_w"] >= m["widest_day_w"] + 16, m
    assert m["sound_w"] > 110, m
    assert m["sound_w"] >= m["sound_label_w"] + 20, m
else:
    # Narrow 320: day width caps first, Sound
    # caps at the margin, row ends at w-16.
    assert m["day_w"] == 19, m
    assert m["row_end"] == w - 16, m
print("GUI_CLOCK_DAY_ROW_OK %s w=%d widest_day_w=%d day_w=%d pitch=%d sound_label_w=%d sound_x=%d sound_w=%d row_end=%d"
      % (sys.argv[2], w, m["widest_day_w"], m["day_w"], m["pitch"],
         m["sound_label_w"], m["sound_x"], m["sound_w"], m["row_end"]))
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
    # Default text size: old tab width exactly.
    wait_rows CLOCK_TABS 110 720 "tab geometry not logged ($1 default)" 0
    check_tabs "$1" default 110 720
    # Alarms tab (default tab 1 centre x=207): old
    # day row widened to fit.
    before=$(rows_of CLOCK_DAY_ROW 110 720)
    xdotool mousemove $(($WX + 207)) $(($WY + 30)) click 1
    wait_rows CLOCK_DAY_ROW 110 720 "day-row geometry not logged ($1 default)" "$before"
    check_day_row "$1" default 110 720
    xdotool mousemove $(($WX + 83)) $(($WY + 30)) click 1; sleep 1
    # Larger text size: tabs widen to fit their
    # labels; capture the World Clock tab.
    before=$(rows_of CLOCK_TABS 170 720)
    printf 'font_size = 17.0\n' > "$HOME/.config/markhor/metrics.toml"
    wait_rows CLOCK_TABS 170 720 "tab geometry not logged ($1 large)" "$before"
    sleep 1
    check_tabs "$1" large 170 720
    sh scripts/ov-capture.sh "$OUT/$2" || fail "capture ($1 world)"
    # Alarms tab at font_size 17 (widened tab 1
    # still spans x=207): day/Sound buttons fit
    # their labels; capture it.
    before=$(rows_of CLOCK_DAY_ROW 170 720)
    xdotool mousemove $(($WX + 207)) $(($WY + 30)) click 1
    wait_rows CLOCK_DAY_ROW 170 720 "day-row geometry not logged ($1 large)" "$before"
    sleep 1
    check_day_row "$1" large 170 720
    sh scripts/ov-capture.sh "$OUT/$3" || fail "capture ($1 alarms)"
    # Real resize to 320 wide on the Alarms tab:
    # both rows cap inside the right margin.
    before=$(rows_of CLOCK_TABS 170 320)
    xdotool windowsize "$CWID" 320 560; sleep 1
    wait_rows CLOCK_TABS 170 320 "tab geometry not logged ($1 narrow)" "$before"
    before=$(rows_of CLOCK_DAY_ROW 170 320)
    wait_rows CLOCK_DAY_ROW 170 320 "day-row geometry not logged ($1 narrow)" 0
    sleep 1
    check_tabs "$1" narrow 170 320
    check_day_row "$1" narrow 170 320
    kill_pid "$CK_PID"; CK_PID=""; sleep 0.5
    stop_session
}

run_mode light "light-clock-tabs.png" "light-clock-day-row.png"
run_mode dark "dark-clock-tabs.png" "dark-clock-day-row.png"

python3 - <<'PYEOF' || fail "screenshots missing/identical"
import glob, hashlib
files = sorted(glob.glob("docs/screenshots/v0.0.142/*.png"))
assert len(files) == 4, files
hashes = {hashlib.md5(open(f, "rb").read()).hexdigest() for f in files}
assert len(hashes) == 4, "duplicate screenshots"
print("V142_SHOTS_OK", len(files))
PYEOF
python3 scripts/audit-broken-spaces.py "$OUT" || fail "broken spaces audit"
echo "V142_PROOF_OK"
