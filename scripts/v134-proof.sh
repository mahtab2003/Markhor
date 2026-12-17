#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# v134-proof.sh — v0.0.134 proof: Weather widget
# extra-location rows never run under neighbours.
#
# Audit: the compact extra rows ellipsised into
# overlapping boxes on one line (name 48+118=166
# across the condition label at 160, label
# 160+66=226 across the centred temperature box
# 196..230), so a long extra location name/label
# ran under its neighbours (the real 18-char
# "Thiruvananthapuram" measures 146 px even at the
# default text size and 222 px at font_size 17;
# "Partly cloudy" measures 81/124 px, already past
# its 66 box at the default size; the temperature
# measures 38 px at font_size 17, past its 34
# box). v0.0.134 makes each extra row two lines:
# icon + name + temperature, then the condition
# label full-width under the name. The temperature
# box widens to its measured width (never below
# the old 34) against the spacing_lg right margin
# (ending at 232), the name ellipsises into the
# width before it minus the spacing_sm gap
# (142 default / 138 at font_size 17), the label
# into the full 184, the label y derives from the
# name ink bottom plus the spacing_xs gap, and
# row_h grows (45 default / 60 at font_size 17)
# so the label ink keeps its bottom pad; the card
# grows by row_h + spacing_md per extra row.
#
# Deterministic gate: GUI under Xvfb, seeded
# scratch HOME, no network: real session with
# only the Weather widget, a short primary
# location and a seeded last-good cache for the
# long extra location; geometry checked
# arithmetically from markhor-widgets' WEATHER_WIDGET
# log at the default text size and at font_size
# 17; light + dark captures at font_size 17 in
# docs/screenshots/v0.0.134/. PID-scoped cleanup.
set -e
cd "$(dirname "$0")/.."
export PATH="$HOME/.cargo/bin:$PWD/target/apt-tools/root/usr/bin:$PATH"
export LD_LIBRARY_PATH="$PWD/target/apt-tools/root/usr/lib/x86_64-linux-gnu${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}"
export CARGO_BUILD_JOBS=2 LIBRARY_PATH="$PWD/tools/lib"
export TMPDIR="$PWD/target/tmp-build"; mkdir -p "$TMPDIR"
cargo build 2>/dev/null
cargo build --examples 2>/dev/null
export PATH="$PWD/target/debug:$PATH"
OUT=docs/screenshots/v0.0.134
mkdir -p "$OUT"; rm -f "$OUT"/*.png "$OUT"/exclusions.json
. "$(dirname "$0")/proof-common.sh"
export HOME="$PWD/target/v134-home-$RUN_ID"
export TMPDIR="$PWD/target/v134-tmp-$RUN_ID"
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
name = "Lahore"
lat = 31.55
lon = 74.34
[[locations]]
name = "Thiruvananthapuram"
lat = 8.524
lon = 76.937
EOF
printf '{"fetched_at": 0, "data": {"current": {"temperature_2m": 24.0, "weather_code": 0}}}' \
  > "$HOME/.cache/markhor/weather-Lahore.json"
printf '{"fetched_at": 0, "data": {"current": {"temperature_2m": 38.0, "weather_code": 2}}}' \
  > "$HOME/.cache/markhor/weather-Thiruvananthapuram.json"
export XDG_RUNTIME_DIR="$TMPDIR/run"; mkdir -p "$XDG_RUNTIME_DIR"; chmod 700 "$XDG_RUNTIME_DIR"
export SDL_AUDIODRIVER=dummy

fail() {
    echo "V134_FAIL: $1"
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
    if [ -z "${V134_KEEP:-}" ]; then
        rm -rf "$LOCKDIR" "$HOME" "$TMPDIR" 2>/dev/null || true
    else
        echo "V134_KEEP tmp=$TMPDIR home=$HOME"
        rm -rf "$LOCKDIR" 2>/dev/null || true
    fi
}
trap cleanup EXIT

Xvfb $DISP -screen 0 1280x800x24 >/dev/null 2>&1 &
_XV=$!; sleep 1; export DISPLAY=$DISP
eval "$(dbus-daemon --session --fork --print-address=1 --print-pid=1 | awk 'NR==1{print "DBUS_SESSION_BUS_ADDRESS="$1} NR==2{print "DBUS_PID="$1}')"
export DBUS_SESSION_BUS_ADDRESS

check_weather() { # $1 mode-tag, $2 default|large, $3 font_size_x10
    python3 - "$TMPDIR/session.log" "$2" "$3" <<'PYEOF' || fail "weather extra-row geometry ($1 $2)"
import re, sys
rows = []
for l in open(sys.argv[1], errors="replace"):
    if "WEATHER_WIDGET " in l:
        rows.append(dict((k, int(v)) for k, v in
                         re.findall(r"(\w+)=(-?\d+)", l.split("WEATHER_WIDGET ", 1)[1])))
rows = [r for r in rows if r.get("font_size_x10") == int(sys.argv[3])]
assert rows, "no WEATHER_WIDGET line at font_size_x10=" + sys.argv[3]
m = rows[-1]
assert m["extra_rows"] == 1, m
# Temperature box ends at the spacing_lg right
# margin (232, inside the 242 comp-on card edge)
# and is at least the measured temperature width
# (was a fixed 34 the 38 px font_size-17 value
# overflowed); the name ellipsises spacing_sm
# clear of it; the label gets the full 184 under
# the name and the measured label fits it.
assert m["extra_temp_x"] + m["extra_temp_max_w"] == 232 <= 242, m
assert m["extra_temp_max_w"] >= m["extra_temp_w"], m
assert 48 + m["extra_name_max_w"] == m["extra_temp_x"] - 8, m
assert m["extra_name_w"] > m["extra_name_max_w"], m
assert m["extra_label_max_w"] == 184, m
assert 48 + m["extra_label_max_w"] == 232 <= 242, m
assert m["extra_label_w"] <= m["extra_label_max_w"], m
# No overlap: label ink starts spacing_xs below
# the name ink bottom (and below the temp ink).
assert m["extra_label_ink_top"] >= m["extra_name_ink_bottom"] + 4, m
assert m["extra_label_ink_top"] >= m["extra_temp_ink_bottom"] + 4, m
# Label ink keeps its spacing_sm pad inside the
# row, and the card keeps spacing_md under it
# (comp-on card bottom is card_h - 6).
assert m["extra_label_ink_bottom"] <= m["extra_row_h"] - 8, m
assert m["card_h"] == m["primary_h"] + m["extra_row_h"] + 12, m
if sys.argv[2] == "default":
    assert m["extra_name_w"] == 146 and m["extra_label_w"] == 81, m
    assert m["extra_temp_w"] == 25 and m["extra_temp_max_w"] == 34, m
    assert m["extra_name_max_w"] == 142 and m["extra_temp_x"] == 198, m
    assert m["extra_label_y"] == 21 and m["extra_row_h"] == 45, m
else:
    assert m["extra_name_w"] == 222 and m["extra_label_w"] == 124, m
    assert m["extra_temp_w"] == 38 and m["extra_temp_max_w"] == 38, m
    assert m["extra_name_max_w"] == 138 and m["extra_temp_x"] == 194, m
    assert m["extra_label_y"] == 28 and m["extra_row_h"] == 60, m
print("GUI_WEATHER_EXTRA_OK %s extra_name_w=%d extra_label_w=%d extra_temp_w=%d extra_name_max_w=%d extra_label_max_w=%d extra_temp_x=%d extra_temp_max_w=%d extra_label_y=%d extra_row_h=%d primary_h=%d card_h=%d"
      % (sys.argv[2], m["extra_name_w"], m["extra_label_w"],
         m["extra_temp_w"], m["extra_name_max_w"],
         m["extra_label_max_w"], m["extra_temp_x"],
         m["extra_temp_max_w"], m["extra_label_y"],
         m["extra_row_h"], m["primary_h"], m["card_h"]))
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
    # Default text size: two-line extra row,
    # bounded boxes, grown card.
    wait_weather 110 "weather geometry not logged ($1 default)" 0
    check_weather "$1" default 110
    # Larger customised text size: widened
    # temperature box, derived label y, grown row.
    before=$(weather_rows 170)
    printf 'font_size = 17.0\n' > "$HOME/.config/markhor/metrics.toml"
    wait_weather 170 "weather geometry not logged ($1 large)" "$before"
    sleep 1
    check_weather "$1" large 170
    sh scripts/ov-capture.sh "$OUT/$2" || fail "capture ($1)"
    stop_session
}

run_mode light "light-weather-extra-rows.png"
run_mode dark "dark-weather-extra-rows.png"

python3 - <<'PYEOF' || fail "screenshots missing/identical"
import glob, hashlib
files = sorted(glob.glob("docs/screenshots/v0.0.134/*.png"))
assert len(files) == 2, files
hashes = {hashlib.md5(open(f, "rb").read()).hexdigest() for f in files}
assert len(hashes) == 2, "duplicate screenshots"
print("V134_SHOTS_OK", len(files))
PYEOF
python3 scripts/audit-broken-spaces.py "$OUT" || fail "broken spaces audit"
echo "V134_PROOF_OK"
