#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# v133-proof.sh — v0.0.133 proof: Weather widget
# temperature + location-name lines never run past
# the card edge or under the condition line.
#
# Audit: both lines were painted unbounded at
# fixed y (draw_text at 84,22 at font_size*2.3 and
# 22,82 in the 248-wide card), so a long
# user-configured location name ran past the card
# edge and under the condition line at 84,84 (the
# real 18-char "Thiruvananthapuram" measures
# 147 px even at the default text size, ending at
# 169 across the condition column, and 230 px at
# font_size 17, ending at 252 past the 242 comp-on
# card edge); at font_size 17 the name ink 86..109
# and condition ink 89..109 also ran past the
# comp-on card bottom at 98. v0.0.133 ellipsises
# the temperature into the width left after the
# spacing_xl right margin (temp_max_w=140, ending
# at 224) and the name into its column before the
# condition line minus the spacing_sm gap
# (name_max_w=54, ending at 76), derives the name
# y from the measured temperature ink bottom plus
# the spacing_sm gap, and grows the primary block
# so the name/condition ink keeps its spacing_md
# bottom margin (default primary_h=112, font_size
# 17 primary_h=121; ink positions at the default
# text size are the old ones).
#
# Deterministic gate: GUI under Xvfb, seeded
# scratch HOME, no network: real session with
# only the Weather widget and a seeded last-good
# cache for the long location name; geometry
# checked arithmetically from markhor-widgets'
# WEATHER_WIDGET log at the default text size and
# at font_size 17; light + dark captures at
# font_size 17 in docs/screenshots/v0.0.133/.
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
OUT=docs/screenshots/v0.0.133
mkdir -p "$OUT"; rm -f "$OUT"/*.png "$OUT"/exclusions.json
. "$(dirname "$0")/proof-common.sh"
export HOME="$PWD/target/v133-home-$RUN_ID"
export TMPDIR="$PWD/target/v133-tmp-$RUN_ID"
rm -rf "$HOME" "$TMPDIR"
mkdir -p "$HOME/.config/markhor" "$HOME/.cache/markhor" "$HOME/Desktop" \
  "$HOME/Documents" "$HOME/Downloads" "$HOME/Pictures" "$HOME/Music" \
  "$HOME/.local/share/markhor" "$HOME/.local/share/applications" "$TMPDIR"
printf 'comp_mode = "on"\n' > "$HOME/.config/markhor/wm.toml"
printf 'widgets = ["weather"]\n' > "$HOME/.config/markhor/widgets.toml"
# Long user-configured location + seeded last-good
# cache (fetched_at 0 = condition label only, no
# age suffix, deterministic; no network).
cat > "$HOME/.config/markhor/weather.toml" <<'EOF'
[[locations]]
name = "Thiruvananthapuram"
lat = 8.524
lon = 76.937
EOF
printf '{"fetched_at": 0, "data": {"current": {"temperature_2m": 38.0, "weather_code": 2}}}' \
  > "$HOME/.cache/markhor/weather-Thiruvananthapuram.json"
export XDG_RUNTIME_DIR="$TMPDIR/run"; mkdir -p "$XDG_RUNTIME_DIR"; chmod 700 "$XDG_RUNTIME_DIR"
export SDL_AUDIODRIVER=dummy

fail() {
    echo "V133_FAIL: $1"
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
    if [ -z "${V133_KEEP:-}" ]; then
        rm -rf "$LOCKDIR" "$HOME" "$TMPDIR" 2>/dev/null || true
    else
        echo "V133_KEEP tmp=$TMPDIR home=$HOME"
        rm -rf "$LOCKDIR" 2>/dev/null || true
    fi
}
trap cleanup EXIT

Xvfb $DISP -screen 0 1280x800x24 >/dev/null 2>&1 &
_XV=$!; sleep 1; export DISPLAY=$DISP
eval "$(dbus-daemon --session --fork --print-address=1 --print-pid=1 | awk 'NR==1{print "DBUS_SESSION_BUS_ADDRESS="$1} NR==2{print "DBUS_PID="$1}')"
export DBUS_SESSION_BUS_ADDRESS

check_weather() { # $1 mode-tag, $2 default|large, $3 font_size_x10
    python3 - "$TMPDIR/session.log" "$2" "$3" <<'PYEOF' || fail "weather widget geometry ($1 $2)"
import re, sys
rows = []
for l in open(sys.argv[1], errors="replace"):
    if "WEATHER_WIDGET " in l:
        rows.append(dict((k, int(v)) for k, v in
                         re.findall(r"(\w+)=(-?\d+)", l.split("WEATHER_WIDGET ", 1)[1])))
rows = [r for r in rows if r.get("font_size_x10") == int(sys.argv[3])]
assert rows, "no WEATHER_WIDGET line at font_size_x10=" + sys.argv[3]
m = rows[-1]
# Temperature ellipsises into temp_max_w=140 from
# x=84, ending at 224, inside the 242 comp-on card
# edge; the name into name_max_w=54 from x=22,
# ending at 76, spacing_sm clear of the condition
# column at x=84. The seeded long name overflows
# both bounds at both text sizes (147/230 > 54).
assert m["temp_max_w"] == 140, m
assert 84 + m["temp_max_w"] == 224 <= 242, m
assert m["name_max_w"] == 54, m
assert 22 + m["name_max_w"] == 76 <= 84 - 8, m
assert m["name_w"] > m["name_max_w"], m
# No overlap: name ink starts at or below the
# temperature ink bottom (the derived name_y keeps
# the spacing_sm gap whenever it has to move).
assert m["name_ink_top"] >= m["temp_ink_bottom"], m
# Name/condition ink keeps a bottom margin inside
# the card (comp-on card bottom is card_h - 6).
assert m["name_ink_bottom"] <= m["card_h"] - 6, m
assert m["sub_ink_bottom"] <= m["card_h"] - 6, m
if sys.argv[2] == "default":
    # Default text size: old ink positions, grown
    # primary block (ink bottom 100 + spacing_md).
    assert m["name_y"] == 82 and m["sub_y"] == 84, m
    assert m["primary_h"] == 112 and m["card_h"] == 112, m
    assert m["name_w"] == 147, m
else:
    # font_size 17: taller primary block holds the
    # larger ink inside the card.
    assert m["primary_h"] == 121 and m["card_h"] == 121, m
    assert m["name_w"] == 230, m
print("GUI_WEATHER_WIDGET_OK %s temp_w=%d name_w=%d temp_max_w=%d name_max_w=%d name_y=%d sub_y=%d primary_h=%d card_h=%d temp_ink_bottom=%d name_ink_top=%d name_ink_bottom=%d sub_ink_bottom=%d"
      % (sys.argv[2], m["temp_w"], m["name_w"], m["temp_max_w"],
         m["name_max_w"], m["name_y"], m["sub_y"], m["primary_h"],
         m["card_h"], m["temp_ink_bottom"], m["name_ink_top"],
         m["name_ink_bottom"], m["sub_ink_bottom"]))
PYEOF
}

weather_rows() { # $1 font_size_x10
    grep "WEATHER_WIDGET " "$TMPDIR/session.log" 2>/dev/null | grep -c "font_size_x10=$1" || true
}

wait_weather() { # $1 font_size_x10, $2 fail-tag, $3 rows-before
    i=0
    while [ $i -lt 60 ]; do
        [ "$(weather_rows "$1")" -gt "$3" ] && return 0
        sleep 1; i=$((i + 1))
    done
    fail "$2"
}

run_mode() { # $1 mode, $2 shot
    printf 'mode = "%s"\n' "$1" > "$HOME/.config/markhor/theme.toml"
    rm -f "$HOME/.config/markhor/metrics.toml"
    : > "$TMPDIR/session.log"
    markhor-session >"$TMPDIR/session.log" 2>&1 &
    SES_PID=$!
    sleep 5
    grep -q "SESSION_STARTED" "$TMPDIR/session.log" || fail "session did not start ($1)"
    # Default text size: old ink positions, bounded
    # lines, grown primary block.
    wait_weather 110 "weather geometry not logged ($1 default)" 0
    check_weather "$1" default 110
    # Larger customised text size: bounded lines,
    # derived name y, grown card.
    before=$(weather_rows 170)
    printf 'font_size = 17.0\n' > "$HOME/.config/markhor/metrics.toml"
    wait_weather 170 "weather geometry not logged ($1 large)" "$before"
    sleep 1
    check_weather "$1" large 170
    sh scripts/ov-capture.sh "$OUT/$2" || fail "capture ($1)"
    stop_session
}

run_mode light "light-weather-widget-bound.png"
run_mode dark "dark-weather-widget-bound.png"

python3 - <<'PYEOF' || fail "screenshots missing/identical"
import glob, hashlib
files = sorted(glob.glob("docs/screenshots/v0.0.133/*.png"))
assert len(files) == 2, files
hashes = {hashlib.md5(open(f, "rb").read()).hexdigest() for f in files}
assert len(hashes) == 2, "duplicate screenshots"
print("V133_SHOTS_OK", len(files))
PYEOF
python3 scripts/audit-broken-spaces.py "$OUT" || fail "broken spaces audit"
echo "V133_PROOF_OK"
