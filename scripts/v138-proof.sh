#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# v138-proof.sh — v0.0.138 proof: Weather widget
# empty-state hint wraps in full and the condition
# line ellipsises inside a token margin.
#
# Audit: the empty state sat at fixed y 30/56 in
# the fixed 104 px card, the hint ellipsised into
# a fixed 140 px box at 84,56 — it measures
# 220 px even at the default text size and
# 336 px at font_size 17, so "Open Weather to
# load the forecast." always truncated. The
# primary condition line ellipsised into a fixed
# 150 px box at x=84 ending at 234, only 8 px
# from the comp-on card edge; the real
# "Thunderstorm · 12m ago" measures 154 px even
# at the default text size (233 px at font_size
# 17). v0.0.138 shares max_w=148 after the
# spacing_lg right margin (ending at 232) between
# the empty-state title/hint and the condition
# line, wraps the hint into it (2 lines default,
# 3 at font_size 17, never truncated), derives
# the hint y from the measured title ink, and
# grows the empty card so the wrapped hint ink
# keeps its spacing_md bottom margin (default
# card_h 104 unchanged, font_size 17 card_h 138).
#
# Deterministic gate: GUI under Xvfb, seeded
# scratch HOME, no network: real session with
# only the Weather widget; empty state first (no
# cache), geometry checked arithmetically from
# markhor-widgets' WEATHER_WIDGET log at the default
# text size and at font_size 17, light + dark
# captures of the font_size 17 empty state in
# docs/screenshots/v0.0.138/; then a seeded
# last-good cache (Thunderstorm, fetched 12
# minutes ago) proves the condition-line bound
# at both text sizes. PID-scoped cleanup.
set -e
cd "$(dirname "$0")/.."
export PATH="$HOME/.cargo/bin:$PWD/target/apt-tools/root/usr/bin:$PATH"
export LD_LIBRARY_PATH="$PWD/target/apt-tools/root/usr/lib/x86_64-linux-gnu${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}"
export CARGO_BUILD_JOBS=2 LIBRARY_PATH="$PWD/tools/lib"
export TMPDIR="$PWD/target/tmp-build"; mkdir -p "$TMPDIR"
cargo build 2>/dev/null
cargo build --examples 2>/dev/null
export PATH="$PWD/target/debug:$PATH"
OUT=docs/screenshots/v0.0.138
mkdir -p "$OUT"; rm -f "$OUT"/*.png "$OUT"/exclusions.json
. "$(dirname "$0")/proof-common.sh"
export HOME="$PWD/target/v138-home-$RUN_ID"
export TMPDIR="$PWD/target/v138-tmp-$RUN_ID"
rm -rf "$HOME" "$TMPDIR"
mkdir -p "$HOME/.config/markhor" "$HOME/.cache/markhor" "$HOME/Desktop" \
  "$HOME/Documents" "$HOME/Downloads" "$HOME/Pictures" "$HOME/Music" \
  "$HOME/.local/share/markhor" "$HOME/.local/share/applications" "$TMPDIR"
printf 'comp_mode = "on"\n' > "$HOME/.config/markhor/wm.toml"
printf 'widgets = ["weather"]\n' > "$HOME/.config/markhor/widgets.toml"
export XDG_RUNTIME_DIR="$TMPDIR/run"; mkdir -p "$XDG_RUNTIME_DIR"; chmod 700 "$XDG_RUNTIME_DIR"
export SDL_AUDIODRIVER=dummy

fail() {
    echo "V138_FAIL: $1"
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
    if [ -z "${V138_KEEP:-}" ]; then
        rm -rf "$LOCKDIR" "$HOME" "$TMPDIR" 2>/dev/null || true
    else
        echo "V138_KEEP tmp=$TMPDIR home=$HOME"
        rm -rf "$LOCKDIR" 2>/dev/null || true
    fi
}
trap cleanup EXIT

Xvfb $DISP -screen 0 1280x800x24 >/dev/null 2>&1 &
_XV=$!; sleep 1; export DISPLAY=$DISP
eval "$(dbus-daemon --session --fork --print-address=1 --print-pid=1 | awk 'NR==1{print "DBUS_SESSION_BUS_ADDRESS="$1} NR==2{print "DBUS_PID="$1}')"
export DBUS_SESSION_BUS_ADDRESS

check_empty() { # $1 mode-tag, $2 default|large, $3 font_size_x10
    python3 - "$TMPDIR/session.log" "$2" "$3" <<'PYEOF' || fail "weather empty geometry ($1 $2)"
import re, sys
rows = []
for l in open(sys.argv[1], errors="replace"):
    if "WEATHER_WIDGET " in l:
        rows.append(dict((k, int(v)) for k, v in
                         re.findall(r"(\w+)=(-?\d+)", l.split("WEATHER_WIDGET ", 1)[1])))
rows = [r for r in rows if r.get("font_size_x10") == int(sys.argv[3])
        and r.get("empty") == 1]
assert rows, "no empty WEATHER_WIDGET line at font_size_x10=%s" % sys.argv[3]
m = rows[-1]
# Title/hint share max_w=148 after the spacing_lg
# right margin (84+148=232, inside the 242 comp-on
# card edge); the hint wraps in full, never
# truncated, however wide it measures unwrapped.
assert m["max_w"] == 148 and 84 + m["max_w"] == 232 <= 242, m
assert m["hint_w"] > m["max_w"], m
assert m["hint_truncated"] == 0, m
assert m["title_w"] <= m["max_w"], m
# No overlap: hint ink starts at least spacing_sm
# below the title ink bottom, and the wrapped hint
# ink keeps its spacing_md bottom margin (comp-on
# card bottom is card_h-6).
assert m["hint_ink_top"] >= m["title_ink_bottom"] + 8, m
assert m["hint_ink_bottom"] <= m["card_h"] - 12, m
if sys.argv[2] == "default":
    # Old card exactly; the hint now wraps over
    # 2 lines instead of truncating at 140.
    assert m["hint_w"] == 220 and m["hint_lines"] == 2, m
    assert m["hint_y"] == 56 and m["card_h"] == 104, m
else:
    # font_size 17: 3 wrapped lines, card grown so
    # the hint ink keeps its bottom margin.
    assert m["hint_w"] == 336 and m["hint_lines"] == 3, m
    assert m["hint_y"] == 56 and m["card_h"] == 138, m
print("GUI_WEATHER_EMPTY_OK %s title_w=%d hint_w=%d max_w=%d hint_y=%d hint_lines=%d card_h=%d title_ink_bottom=%d hint_ink_top=%d hint_ink_bottom=%d"
      % (sys.argv[2], m["title_w"], m["hint_w"], m["max_w"],
         m["hint_y"], m["hint_lines"], m["card_h"],
         m["title_ink_bottom"], m["hint_ink_top"], m["hint_ink_bottom"]))
PYEOF
}

check_primary() { # $1 mode-tag, $2 default|large, $3 font_size_x10
    python3 - "$TMPDIR/session.log" "$2" "$3" <<'PYEOF' || fail "weather condition geometry ($1 $2)"
import re, sys
rows = []
for l in open(sys.argv[1], errors="replace"):
    if "WEATHER_WIDGET " in l:
        rows.append(dict((k, int(v)) for k, v in
                         re.findall(r"(\w+)=(-?\d+)", l.split("WEATHER_WIDGET ", 1)[1])))
rows = [r for r in rows if r.get("font_size_x10") == int(sys.argv[3])
        and r.get("empty") == 0]
assert rows, "no primary WEATHER_WIDGET line at font_size_x10=%s" % sys.argv[3]
m = rows[-1]
# The condition line ellipsises into sub_max_w=148
# after the spacing_lg right margin (84+148=232,
# inside the 242 comp-on card edge), not the old
# fixed 150 box ending at 234. The seeded
# "Thunderstorm · 12m ago" overflows it at both
# text sizes and keeps its bottom margin.
assert m["sub_max_w"] == 148 and 84 + m["sub_max_w"] == 232 <= 242, m
assert m["sub_w"] > m["sub_max_w"], m
assert m["sub_ink_bottom"] <= m["card_h"] - 6, m
if sys.argv[2] == "default":
    assert m["sub_w"] == 154, m
    assert m["primary_h"] == 112 and m["card_h"] == 112, m
else:
    assert m["sub_w"] == 233, m
    assert m["primary_h"] == 121 and m["card_h"] == 121, m
print("GUI_WEATHER_CONDITION_OK %s sub_w=%d sub_max_w=%d sub_y=%d primary_h=%d card_h=%d sub_ink_bottom=%d"
      % (sys.argv[2], m["sub_w"], m["sub_max_w"], m["sub_y"],
         m["primary_h"], m["card_h"], m["sub_ink_bottom"]))
PYEOF
}

weather_rows() { # $1 font_size_x10, $2 empty flag
    grep "WEATHER_WIDGET empty=$2 " "$TMPDIR/session.log" 2>/dev/null \
        | grep -c "font_size_x10=$1" || true
}

wait_weather() { # $1 font_size_x10, $2 empty, $3 fail-tag, $4 rows-before
    i=0
    while [ $i -lt 60 ]; do
        [ "$(weather_rows "$1" "$2")" -gt "$4" ] && return 0
        sleep 1; i=$((i + 1))
    done
    fail "$3"
}

run_state() { # $1 mode, $2 shot
    printf 'mode = "%s"\n' "$1" > "$HOME/.config/markhor/theme.toml"
    rm -f "$HOME/.config/markhor/metrics.toml"
    rm -f "$HOME/.cache/markhor/weather-Lahore.json"
    : > "$TMPDIR/session.log"
    markhor-session >"$TMPDIR/session.log" 2>&1 &
    SES_PID=$!
    sleep 5
    grep -q "SESSION_STARTED" "$TMPDIR/session.log" || fail "session did not start ($1)"
    # Empty state, default text size: hint wraps
    # over 2 lines in the old 104 px card.
    wait_weather 110 1 "empty geometry not logged ($1 default)" 0
    check_empty "$1" default 110
    # Empty state, larger text size: 3 wrapped
    # lines, grown card; capture this state.
    before=$(weather_rows 170 1)
    printf 'font_size = 17.0\n' > "$HOME/.config/markhor/metrics.toml"
    wait_weather 170 1 "empty geometry not logged ($1 large)" "$before"
    sleep 1
    check_empty "$1" large 170
    sh scripts/ov-capture.sh "$OUT/$2" || fail "capture ($1)"
    # Seed the last-good cache (Thunderstorm,
    # fetched 12 minutes ago) and drop back to the
    # default text size: the condition line must
    # ellipsise inside sub_max_w.
    fetched=$(( $(date +%s) - 720 ))
    printf '{"fetched_at": %s, "data": {"current": {"temperature_2m": 31.0, "weather_code": 95}}}' \
        "$fetched" > "$HOME/.cache/markhor/weather-Lahore.json"
    before=$(weather_rows 110 0)
    rm -f "$HOME/.config/markhor/metrics.toml"
    wait_weather 110 0 "condition geometry not logged ($1 default)" "$before"
    check_primary "$1" default 110
    before=$(weather_rows 170 0)
    printf 'font_size = 17.0\n' > "$HOME/.config/markhor/metrics.toml"
    wait_weather 170 0 "condition geometry not logged ($1 large)" "$before"
    sleep 1
    check_primary "$1" large 170
    stop_session
}

run_state light "light-weather-empty.png"
run_state dark "dark-weather-empty.png"

python3 - <<'PYEOF' || fail "screenshots missing/identical"
import glob, hashlib
files = sorted(glob.glob("docs/screenshots/v0.0.138/*.png"))
assert len(files) == 2, files
hashes = {hashlib.md5(open(f, "rb").read()).hexdigest() for f in files}
assert len(hashes) == 2, "duplicate screenshots"
print("V138_SHOTS_OK", len(files))
PYEOF
python3 scripts/audit-broken-spaces.py "$OUT" || fail "broken spaces audit"
echo "V138_PROOF_OK"
