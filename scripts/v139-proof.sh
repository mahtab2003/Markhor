#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# v139-proof.sh — v0.0.139 proof: Clock World
# Clock hero lines bounded and non-overlapping.
#
# Audit: draw_world painted the "Local Time"
# title, the big local time and the weekday/date
# line unbounded via draw_text at x=176 with
# fixed y 96/118/156, so at font_size 17 the
# date ink (161..183) overlapped the time ink
# (130..169), and the longest date ("Wednesday
# 30 September", 283 px at font_size 17, 187 px
# even at the default text size) ran past the
# edge at narrow widths. v0.0.139 ellipsises all
# three lines into max_w after the spacing_lg
# right margin (528 at the default 720-wide
# window, ending at 704), derives the time y
# from the measured title ink plus the
# spacing_sm gap (never above the old 118) and
# the date y from the measured time ink plus
# the spacing_sm gap (never above the old 156;
# font_size 17 date_y=172, date ink 177..199).
# Default positions unchanged.
#
# Deterministic gate: GUI under Xvfb, seeded
# scratch HOME, no network: real session + real
# markhor-clock on the World Clock tab; geometry
# checked arithmetically from the CLOCK_HERO
# log at the default text size and at
# font_size 17 (light + dark captures of the
# font_size 17 state in
# docs/screenshots/v0.0.139/), then a real
# resize to 320 wide proves all three lines
# ellipsise inside the narrow window.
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
OUT=docs/screenshots/v0.0.139
mkdir -p "$OUT"; rm -f "$OUT"/*.png "$OUT"/exclusions.json
. "$(dirname "$0")/proof-common.sh"
export HOME="$PWD/target/v139-home-$RUN_ID"
export TMPDIR="$PWD/target/v139-tmp-$RUN_ID"
rm -rf "$HOME" "$TMPDIR"
mkdir -p "$HOME/.config/markhor" "$HOME/Desktop" \
  "$HOME/Documents" "$HOME/Downloads" "$HOME/Pictures" "$HOME/Music" \
  "$HOME/.local/share/markhor" "$HOME/.local/share/applications" "$TMPDIR"
printf 'comp_mode = "on"\n' > "$HOME/.config/markhor/wm.toml"
export XDG_RUNTIME_DIR="$TMPDIR/run"; mkdir -p "$XDG_RUNTIME_DIR"; chmod 700 "$XDG_RUNTIME_DIR"
export SDL_AUDIODRIVER=dummy

fail() {
    echo "V139_FAIL: $1"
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
    if [ -z "${V139_KEEP:-}" ]; then
        rm -rf "$LOCKDIR" "$HOME" "$TMPDIR" 2>/dev/null || true
    else
        echo "V139_KEEP tmp=$TMPDIR home=$HOME"
        rm -rf "$LOCKDIR" 2>/dev/null || true
    fi
}
trap cleanup EXIT

Xvfb $DISP -screen 0 1280x800x24 >/dev/null 2>&1 &
_XV=$!; sleep 1; export DISPLAY=$DISP
eval "$(dbus-daemon --session --fork --print-address=1 --print-pid=1 | awk 'NR==1{print "DBUS_SESSION_BUS_ADDRESS="$1} NR==2{print "DBUS_PID="$1}')"
export DBUS_SESSION_BUS_ADDRESS

check_hero() { # $1 mode-tag, $2 default|large|narrow, $3 font_size_x10, $4 width
    python3 - "$TMPDIR/clock.log" "$2" "$3" "$4" <<'PYEOF' || fail "hero geometry ($1 $2)"
import re, sys
rows = []
for l in open(sys.argv[1], errors="replace"):
    if l.startswith("CLOCK_HERO "):
        rows.append(dict((k, int(v)) for k, v in
                         re.findall(r"(\w+)=(-?\d+)", l)))
rows = [r for r in rows
        if r.get("font_size_x10") == int(sys.argv[3])
        and r.get("w") == int(sys.argv[4])]
assert rows, "no CLOCK_HERO line font_size_x10=%s w=%s" % (sys.argv[3], sys.argv[4])
m = rows[-1]
w = int(sys.argv[4])
# Box ends spacing_lg=16 before the right edge.
assert m["x"] == 176 and m["max_w"] == w - 192, m
assert m["x"] + m["max_w"] == w - 16, m
# No overlap: time ink starts at least spacing_sm
# below the title ink bottom, date ink at least
# spacing_sm below the time ink bottom, and the
# date ink clears the city rows at y=248.
assert m["time_ink_top"] >= m["title_ink_bottom"] + 8, m
assert m["date_ink_top"] >= m["time_ink_bottom"] + 8, m
assert m["date_ink_bottom"] <= 248 - 12, m
if sys.argv[2] == "default":
    # Old fixed positions exactly; every line fits.
    assert m["title_y"] == 96 and m["time_y"] == 118, m
    assert m["date_y"] == 156 and m["max_w"] == 528, m
    assert m["title_w"] == 92, m
    assert m["time_w"] <= m["max_w"], m
    assert m["date_w"] <= m["max_w"], m
elif sys.argv[2] == "large":
    # font_size 17: date dropped clear of the time
    # ink (old ink 161..183 over 130..169).
    assert m["title_y"] == 96 and m["time_y"] == 118, m
    assert m["date_y"] == 172 and m["max_w"] == 528, m
    assert m["title_w"] == 134, m
    assert m["time_ink_bottom"] == 169, m
    assert m["date_ink_top"] == 177, m
    assert m["date_ink_bottom"] == 199, m
    assert m["time_w"] <= m["max_w"], m
    assert m["date_w"] <= m["max_w"], m
else:
    # Narrow 320-wide window at font_size 17: all
    # three lines overflow max_w=128 unbounded, so
    # the box genuinely ellipsises them inside.
    assert m["max_w"] == 128 and m["date_y"] == 172, m
    assert m["title_w"] > m["max_w"], m
    assert m["time_w"] > m["max_w"], m
    assert m["date_w"] > m["max_w"], m
print("GUI_CLOCK_HERO_OK %s w=%d title_w=%d time_w=%d date_w=%d max_w=%d time_y=%d date_y=%d title_ink_bottom=%d time_ink=%d..%d date_ink=%d..%d"
      % (sys.argv[2], w, m["title_w"], m["time_w"], m["date_w"],
         m["max_w"], m["time_y"], m["date_y"],
         m["title_ink_bottom"], m["time_ink_top"],
         m["time_ink_bottom"], m["date_ink_top"],
         m["date_ink_bottom"]))
PYEOF
}

hero_rows() { # $1 font_size_x10, $2 width
    grep "^CLOCK_HERO font_size_x10=$1 " "$TMPDIR/clock.log" 2>/dev/null \
        | grep -c " w=$2 " || true
}

wait_hero() { # $1 font_size_x10, $2 width, $3 fail-tag, $4 rows-before
    i=0
    while [ $i -lt 60 ]; do
        [ "$(hero_rows "$1" "$2")" -gt "$4" ] && return 0
        sleep 1; i=$((i + 1))
    done
    fail "$3"
}

run_mode() { # $1 mode, $2 shot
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
    echo "CLOCK_WINDOW w=720 ($1)"
    # Default text size: old hero positions exactly.
    wait_hero 110 720 "hero geometry not logged ($1 default)" 0
    check_hero "$1" default 110 720
    # Larger text size: date drops clear of the
    # time ink; capture this state.
    before=$(hero_rows 170 720)
    printf 'font_size = 17.0\n' > "$HOME/.config/markhor/metrics.toml"
    wait_hero 170 720 "hero geometry not logged ($1 large)" "$before"
    sleep 1
    check_hero "$1" large 170 720
    sh scripts/ov-capture.sh "$OUT/$2" || fail "capture ($1)"
    # Real resize to 320 wide: all three hero lines
    # must ellipsise inside the narrow window.
    before=$(hero_rows 170 320)
    xdotool windowsize "$CWID" 320 560; sleep 1
    wait_hero 170 320 "hero geometry not logged ($1 narrow)" "$before"
    sleep 1
    check_hero "$1" narrow 170 320
    kill_pid "$CK_PID"; CK_PID=""; sleep 0.5
    stop_session
}

run_mode light "light-clock-hero.png"
run_mode dark "dark-clock-hero.png"

python3 - <<'PYEOF' || fail "screenshots missing/identical"
import glob, hashlib
files = sorted(glob.glob("docs/screenshots/v0.0.139/*.png"))
assert len(files) == 2, files
hashes = {hashlib.md5(open(f, "rb").read()).hexdigest() for f in files}
assert len(hashes) == 2, "duplicate screenshots"
print("V139_SHOTS_OK", len(files))
PYEOF
python3 scripts/audit-broken-spaces.py "$OUT" || fail "broken spaces audit"
echo "V139_PROOF_OK"
