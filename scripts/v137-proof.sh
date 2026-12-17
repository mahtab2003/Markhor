#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# v137-proof.sh — v0.0.137 proof: Calendar widget
# labels never clip and the today circle centres
# on the day ink.
#
# Audit: the card was a fixed 232 px with the
# month header painted unbounded at 20,14
# (font_size+1) and the weekday/day labels
# ellipsised into fixed 28 px boxes on a 31 px
# column step with a fixed 26 px day-row step
# and a fixed today circle (centre y+9, radius
# 12). At larger customised text sizes the
# weekday labels clip (at font_size 17,
# small_font_size 15, "Mo" measures 30 px and
# "We" 31 px, past the 28 box) and the today
# circle drifts off the day ink (ink 5..20
# relative to the row origin, centre 12.5, so
# the old centre at +9 sat 3.5 px high; even at
# the default text size the ink centre is 8).
# v0.0.137 ellipsises the header into 212 after
# the spacing_lg right margin, widens the column
# box to the widest measured weekday/day label
# (default 28/step 31, the old grid exactly;
# font_size 17 box 31/step 30, grid ending at
# 227 inside the spacing_lg margins), derives
# the weekday/day row y and row step from the
# measured ink plus spacing gaps, centres the
# today circle on today's measured day ink, and
# grows the card so the last row keeps its
# spacing_md bottom margin (never below 232).
#
# Deterministic gate: GUI under Xvfb, seeded
# scratch HOME, no network: real session with
# only the Calendar widget; geometry checked
# arithmetically from markhor-widgets'
# CALENDAR_WIDGET log at the default text size
# and at font_size 17; light + dark captures at
# font_size 17 in docs/screenshots/v0.0.137/.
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
OUT=docs/screenshots/v0.0.137
mkdir -p "$OUT"; rm -f "$OUT"/*.png "$OUT"/exclusions.json
. "$(dirname "$0")/proof-common.sh"
export HOME="$PWD/target/v137-home-$RUN_ID"
export TMPDIR="$PWD/target/v137-tmp-$RUN_ID"
rm -rf "$HOME" "$TMPDIR"
mkdir -p "$HOME/.config/markhor" "$HOME/.cache/markhor" "$HOME/Desktop" \
  "$HOME/Documents" "$HOME/Downloads" "$HOME/Pictures" "$HOME/Music" \
  "$HOME/.local/share/markhor" "$HOME/.local/share/applications" "$TMPDIR"
printf 'comp_mode = "on"\n' > "$HOME/.config/markhor/wm.toml"
printf 'widgets = ["calendar"]\n' > "$HOME/.config/markhor/widgets.toml"
export XDG_RUNTIME_DIR="$TMPDIR/run"; mkdir -p "$XDG_RUNTIME_DIR"; chmod 700 "$XDG_RUNTIME_DIR"
export SDL_AUDIODRIVER=dummy

fail() {
    echo "V137_FAIL: $1"
    tail -30 "$TMPDIR/session.log" 2>/dev/null || true
    exit 1
}
kill_pid() { [ -n "${1:-}" ] && kill "$1" 2>/dev/null || true; }
stop_session() {
    if [ -n "${SES_PID:-}" ]; then
        for c in $(pgrep -P "$SES_PID" 2>/dev/null || true); do kill_pid "$c"; done
        kill_pid "$SES_PID"; SES_PID=""
    fi
    sleep 1
}
cleanup() {
    stop_session
    kill_pid "${_XV:-}"; kill_pid "${DBUS_PID:-}"
    if [ -z "${V137_KEEP:-}" ]; then
        rm -rf "$LOCKDIR" "$HOME" "$TMPDIR" 2>/dev/null || true
    else
        echo "V137_KEEP tmp=$TMPDIR home=$HOME"
        rm -rf "$LOCKDIR" 2>/dev/null || true
    fi
}
trap cleanup EXIT

Xvfb $DISP -screen 0 1280x800x24 >/dev/null 2>&1 &
_XV=$!; sleep 1; export DISPLAY=$DISP
eval "$(dbus-daemon --session --fork --print-address=1 --print-pid=1 | awk 'NR==1{print "DBUS_SESSION_BUS_ADDRESS="$1} NR==2{print "DBUS_PID="$1}')"
export DBUS_SESSION_BUS_ADDRESS

check_calendar() { # $1 mode-tag, $2 default|large, $3 font_size_x10
    python3 - "$TMPDIR/session.log" "$2" "$3" <<'PYEOF' || fail "calendar geometry ($1 $2)"
import re, sys
rows = []
for l in open(sys.argv[1], errors="replace"):
    if "CALENDAR_WIDGET " in l:
        rows.append(dict((k, int(v)) for k, v in
                         re.findall(r"(\w+)=(-?\d+)", l.split("CALENDAR_WIDGET ", 1)[1])))
rows = [r for r in rows if r.get("font_size_x10") == int(sys.argv[3])]
assert rows, "no CALENDAR_WIDGET line at font_size_x10=%s" % sys.argv[3]
m = rows[-1]
# Header ellipsises inside the card after the
# spacing_lg right margin (20+212=232, inside
# the 242 comp-on card edge).
assert m["header_max_w"] == 212 and 20 + m["header_max_w"] == 232 <= 242, m
assert m["header_w"] <= m["header_max_w"], m
# No clipped labels: the column box fits the
# widest weekday and day labels, and the
# 7-column grid stays inside the spacing_lg
# side margins (ends at or before 232).
assert m["col_box"] >= m["weekday_w"] and m["col_box"] >= m["day_w"], m
assert m["grid_x"] == 16, m
assert m["grid_x"] + 6 * m["col_step"] + m["col_box"] <= 232, m
# No overlap: weekday ink starts at least
# spacing_sm below the header ink bottom, day
# ink at least spacing_sm below the weekday
# ink, and the row step covers the day ink
# height plus the spacing_xs gap.
assert m["weekday_ink_top"] >= m["header_ink_bottom"] + 8, m
assert m["day_ink_top"] >= m["weekday_ink_bottom"] + 8, m
ink_h = m["day_ink_bottom"] - m["day_ink_top"]
assert m["row_step"] >= ink_h + 4, m
# Today circle centres on today's day ink
# (exact cy asserted per size below), cx within
# 1 px of the column-box centre, and
# the last row's circle/ink keep the spacing_md
# bottom margin (comp-on card bottom card_h-6).
rel_top = m["day_ink_top"] - m["days_y"]
rel_bot = m["day_ink_bottom"] - m["days_y"]
assert rel_top * 10 <= m["circle_cy_x10"] <= rel_bot * 10, m
assert abs(m["circle_cx_x10"] - m["col_box"] * 5) <= 10, m
last_y = m["days_y"] + (m["rows"] - 1) * m["row_step"]
assert last_y * 10 + m["circle_cy_x10"] + m["circle_r"] * 10 <= (m["card_h"] - 12) * 10, m
assert m["last_ink_bottom"] <= m["card_h"] - 12, m
assert 4 <= m["rows"] <= 6 and m["card_h"] >= 232, m
if sys.argv[2] == "default":
    # The old grid exactly; only the circle
    # centre moved onto the ink (cy 8, was +9).
    assert m["col_box"] == 28 and m["col_step"] == 31, m
    assert m["weekday_y"] == 42 and m["days_y"] == 66, m
    assert m["row_step"] == 26 and m["circle_r"] == 12, m
    assert m["weekday_w"] == 21 and m["circle_cy_x10"] in (75, 80), m
    assert m["card_h"] == 232, m
else:
    # Box widened to the widest label ("We" 31,
    # past the old 28 box), step capped so the
    # grid ends at 227; circle on the ink centre
    # 12.5 (was +9, 3.5 px high).
    assert m["col_box"] == 31 and m["col_step"] == 30, m
    assert m["grid_x"] + 6 * m["col_step"] + m["col_box"] == 227, m
    assert m["weekday_w"] == 31 and m["circle_cy_x10"] in (120, 125), m
    assert m["row_step"] == 26 and m["circle_r"] == 12, m
print("GUI_CALENDAR_OK %s header_w=%d weekday_w=%d day_w=%d col_box=%d col_step=%d weekday_y=%d days_y=%d row_step=%d circle_cx_x10=%d circle_cy_x10=%d circle_r=%d card_h=%d rows=%d last_ink_bottom=%d"
      % (sys.argv[2], m["header_w"], m["weekday_w"], m["day_w"],
         m["col_box"], m["col_step"], m["weekday_y"], m["days_y"],
         m["row_step"], m["circle_cx_x10"], m["circle_cy_x10"],
         m["circle_r"], m["card_h"], m["rows"], m["last_ink_bottom"]))
PYEOF
}

calendar_rows() { # $1 font_size_x10
    grep "CALENDAR_WIDGET " "$TMPDIR/session.log" 2>/dev/null | grep -c "font_size_x10=$1" || true
}

wait_calendar() { # $1 font_size_x10, $2 fail-tag, $3 rows-before
    i=0
    while [ $i -lt 60 ]; do
        [ "$(calendar_rows "$1")" -gt "$3" ] && return 0
        sleep 1; i=$((i + 1))
    done
    fail "$2"
}

run_state() { # $1 mode, $2 shot
    printf 'mode = "%s"\n' "$1" > "$HOME/.config/markhor/theme.toml"
    rm -f "$HOME/.config/markhor/metrics.toml"
    : > "$TMPDIR/session.log"
    markhor-session >"$TMPDIR/session.log" 2>&1 &
    SES_PID=$!
    sleep 5
    grep -q "SESSION_STARTED" "$TMPDIR/session.log" || fail "session did not start ($1)"
    # Default text size: old grid, bounded header,
    # circle centred on the ink.
    wait_calendar 110 "calendar geometry not logged ($1 default)" 0
    check_calendar "$1" default 110
    # Larger customised text size: widened column
    # box, capped step, circle on the ink.
    before=$(calendar_rows 170)
    printf 'font_size = 17.0\n' > "$HOME/.config/markhor/metrics.toml"
    wait_calendar 170 "calendar geometry not logged ($1 large)" "$before"
    sleep 1
    check_calendar "$1" large 170
    sh scripts/ov-capture.sh "$OUT/$2" || fail "capture ($1)"
    stop_session
}

run_state light "light-calendar-widget.png"
run_state dark "dark-calendar-widget.png"

python3 - <<'PYEOF' || fail "screenshots missing/identical"
import glob, hashlib
files = sorted(glob.glob("docs/screenshots/v0.0.137/*.png"))
assert len(files) == 2, files
hashes = {hashlib.md5(open(f, "rb").read()).hexdigest() for f in files}
assert len(hashes) == 2, "duplicate screenshots"
print("V137_SHOTS_OK", len(files))
PYEOF
python3 scripts/audit-broken-spaces.py "$OUT" || fail "broken spaces audit"
echo "V137_PROOF_OK"
