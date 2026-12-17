#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# v132-proof.sh — v0.0.132 proof: Clock widget
# time + date lines never overlap each other or
# run past the card edge.
#
# Audit: both lines were painted unbounded at
# fixed y (draw_text at 24,16 at font_size*2.6
# and 24,62 in the 248-wide card), so at larger
# customised text sizes the date overlapped the
# time and ran past the card edge (at font_size
# 17 the time ink spans y 29..75 and the date ink
# 67..89 — an 8 px overlap, past the comp-on card
# bottom at 86 — and the date measures 239 px
# wide from x=24, ending at 263 past the 242 card
# edge; the longest date measures 289, ending at
# 313). v0.0.132 ellipsises both lines into the
# width left after the spacing_xl right margin
# (max_w=200, ending at 224), derives the date y
# from the measured time ink bottom plus the
# spacing_sm gap, and grows the card so the date
# ink keeps its spacing_md bottom margin; at the
# default text size the geometry is the old one
# (date_y=62, card_h=92, ink unchanged).
#
# Deterministic gate: GUI under Xvfb, seeded
# scratch HOME, no network: real session with
# only the Clock widget; geometry checked
# arithmetically from markhor-widgets' CLOCK_WIDGET
# log at the default text size and at
# font_size 17; light + dark captures at
# font_size 17 in docs/screenshots/v0.0.132/.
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
OUT=docs/screenshots/v0.0.132
mkdir -p "$OUT"; rm -f "$OUT"/*.png "$OUT"/exclusions.json
. "$(dirname "$0")/proof-common.sh"
export HOME="$PWD/target/v132-home-$RUN_ID"
export TMPDIR="$PWD/target/v132-tmp-$RUN_ID"
rm -rf "$HOME" "$TMPDIR"
mkdir -p "$HOME/.config/markhor" "$HOME/.cache/markhor" "$HOME/Desktop" \
  "$HOME/Documents" "$HOME/Downloads" "$HOME/Pictures" "$HOME/Music" \
  "$HOME/.local/share/markhor" "$HOME/.local/share/applications" "$TMPDIR"
printf 'comp_mode = "on"\n' > "$HOME/.config/markhor/wm.toml"
printf 'widgets = ["clock"]\n' > "$HOME/.config/markhor/widgets.toml"
export XDG_RUNTIME_DIR="$TMPDIR/run"; mkdir -p "$XDG_RUNTIME_DIR"; chmod 700 "$XDG_RUNTIME_DIR"
export SDL_AUDIODRIVER=dummy

fail() {
    echo "V132_FAIL: $1"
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
    if [ -z "${V132_KEEP:-}" ]; then
        rm -rf "$LOCKDIR" "$HOME" "$TMPDIR" 2>/dev/null || true
    else
        echo "V132_KEEP tmp=$TMPDIR home=$HOME"
        rm -rf "$LOCKDIR" 2>/dev/null || true
    fi
}
trap cleanup EXIT

Xvfb $DISP -screen 0 1280x800x24 >/dev/null 2>&1 &
_XV=$!; sleep 1; export DISPLAY=$DISP
eval "$(dbus-daemon --session --fork --print-address=1 --print-pid=1 | awk 'NR==1{print "DBUS_SESSION_BUS_ADDRESS="$1} NR==2{print "DBUS_PID="$1}')"
export DBUS_SESSION_BUS_ADDRESS

check_clock() { # $1 mode-tag, $2 default|large, $3 font_size_x10
    python3 - "$TMPDIR/session.log" "$2" "$3" <<'PYEOF' || fail "clock widget geometry ($1 $2)"
import re, sys
rows = []
for l in open(sys.argv[1], errors="replace"):
    if "CLOCK_WIDGET " in l:
        rows.append(dict((k, int(v)) for k, v in
                         re.findall(r"(\w+)=(-?\d+)", l.split("CLOCK_WIDGET ", 1)[1])))
rows = [r for r in rows if r.get("font_size_x10") == int(sys.argv[3])]
assert rows, "no CLOCK_WIDGET line at font_size_x10=" + sys.argv[3]
m = rows[-1]
# Both lines ellipsise into max_w=200 from x=24,
# ending at 224, inside the 242 comp-on card edge.
assert m["max_w"] == 200, m
assert 24 + m["max_w"] == 224 <= 242, m
# No overlap: date ink starts at or below the time
# ink bottom plus the spacing_sm gap (8).
assert m["date_ink_top"] >= m["time_ink_bottom"] + 8, m
# Date ink keeps a bottom margin inside the card
# (comp-on card bottom is card_h - 6).
assert m["date_ink_bottom"] <= m["card_h"] - 6, m
if sys.argv[2] == "default":
    # Default text size: the old geometry exactly.
    assert m["date_y"] == 62 and m["card_h"] == 92, m
    assert m["time_w"] <= 200 and m["date_w"] <= 200, m
else:
    # font_size 17: date pushed below the time ink
    # and the card grown to hold it.
    assert m["date_y"] > 62 and m["card_h"] > 92, m
print("GUI_CLOCK_WIDGET_OK %s time_w=%d date_w=%d max_w=%d date_y=%d card_h=%d time_ink_bottom=%d date_ink_top=%d date_ink_bottom=%d"
      % (sys.argv[2], m["time_w"], m["date_w"], m["max_w"], m["date_y"],
         m["card_h"], m["time_ink_bottom"], m["date_ink_top"], m["date_ink_bottom"]))
PYEOF
}

clock_rows() { # $1 font_size_x10
    grep "CLOCK_WIDGET " "$TMPDIR/session.log" 2>/dev/null | grep -c "font_size_x10=$1" || true
}

wait_clock() { # $1 font_size_x10, $2 fail-tag, $3 rows-before
    i=0
    while [ $i -lt 60 ]; do
        [ "$(clock_rows "$1")" -gt "$3" ] && return 0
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
    # Default text size: old geometry, ink unchanged.
    wait_clock 110 "clock geometry not logged ($1 default)" 0
    check_clock "$1" default 110
    # Larger customised text size: bounded lines,
    # derived date y, grown card.
    before=$(clock_rows 170)
    printf 'font_size = 17.0\n' > "$HOME/.config/markhor/metrics.toml"
    wait_clock 170 "clock geometry not logged ($1 large)" "$before"
    sleep 1
    check_clock "$1" large 170
    sh scripts/ov-capture.sh "$OUT/$2" || fail "capture ($1)"
    stop_session
}

run_mode light "light-clock-widget-bound.png"
run_mode dark "dark-clock-widget-bound.png"

python3 - <<'PYEOF' || fail "screenshots missing/identical"
import glob, hashlib
files = sorted(glob.glob("docs/screenshots/v0.0.132/*.png"))
assert len(files) == 2, files
hashes = {hashlib.md5(open(f, "rb").read()).hexdigest() for f in files}
assert len(hashes) == 2, "duplicate screenshots"
print("V132_SHOTS_OK", len(files))
PYEOF
python3 scripts/audit-broken-spaces.py "$OUT" || fail "broken spaces audit"
echo "V132_PROOF_OK"
