#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# v127-proof.sh — v0.0.127 proof: Clock status
# line never runs past the window edge on a long
# user-typed timer minutes entry.
#
# Audit: draw_body painted the status line
# unbounded via draw_text at (24, h - 24), and
# "Timer set to {mins} minutes" takes user-typed
# minutes, so a long entry ran past the window
# edge at narrow widths. v0.0.127 measures the
# line and ellipsises it via draw_text_box into
# the width left after the spacing_lg right
# margin (max_w=680 at the default 720-wide
# window, ending 16 before the right edge); a
# line that fits paints unchanged, ink at the
# same origin.
#
# Deterministic gate: GUI under Xvfb, seeded
# scratch HOME (timer_secs = 0), no network:
# real click on the Timer tab, click into the
# minutes field, type a 17-digit minutes value,
# Enter to set; at the default 720 wide the
# 38-char status fits unchanged, then a real
# window resize to 260 wide ellipsises it
# inside the window, light + dark
# captures docs/screenshots/v0.0.127/; geometry
# checked arithmetically from the CLOCK_STATUS
# log. PID-scoped cleanup.
set -e
cd "$(dirname "$0")/.."
export PATH="$HOME/.cargo/bin:$PWD/target/apt-tools/root/usr/bin:$PATH"
export LD_LIBRARY_PATH="$PWD/target/apt-tools/root/usr/lib/x86_64-linux-gnu${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}"
export CARGO_BUILD_JOBS=2 LIBRARY_PATH="$PWD/tools/lib"
export TMPDIR="$PWD/target/tmp-build"; mkdir -p "$TMPDIR"
cargo build 2>/dev/null
cargo build --examples 2>/dev/null
export PATH="$PWD/target/debug:$PATH"
OUT=docs/screenshots/v0.0.127
mkdir -p "$OUT"; rm -f "$OUT"/*.png "$OUT"/exclusions.json
. "$(dirname "$0")/proof-common.sh"
export HOME="$PWD/target/v127-home-$RUN_ID"
export TMPDIR="$PWD/target/v127-tmp-$RUN_ID"
rm -rf "$HOME" "$TMPDIR"
mkdir -p "$HOME/.config/markhor" "$HOME/.cache/markhor" "$HOME/Desktop" \
  "$HOME/Documents" "$HOME/Downloads" "$HOME/Pictures" "$HOME/Music" \
  "$HOME/.local/share/markhor" "$TMPDIR"
printf 'comp_mode = "on"\n' > "$HOME/.config/markhor/wm.toml"
export XDG_RUNTIME_DIR="$TMPDIR/run"; mkdir -p "$XDG_RUNTIME_DIR"; chmod 700 "$XDG_RUNTIME_DIR"
export SDL_AUDIODRIVER=dummy

fail() {
    echo "V127_FAIL: $1"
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
    if [ -z "${V127_KEEP:-}" ]; then
        rm -rf "$LOCKDIR" "$HOME" "$TMPDIR" 2>/dev/null || true
    else
        echo "V127_KEEP tmp=$TMPDIR home=$HOME"
        rm -rf "$LOCKDIR" 2>/dev/null || true
    fi
}
trap cleanup EXIT

# Seed: zero timer, so the minutes field starts
# as "0" and the typed value replaces it cleanly.
printf 'timer_secs = 0\n' \
  > "$HOME/.config/markhor/clock.toml"
echo "V127_SEED_OK timer_secs=0"

Xvfb $DISP -screen 0 1280x800x24 >/dev/null 2>&1 &
_XV=$!; sleep 1; export DISPLAY=$DISP
eval "$(dbus-daemon --session --fork --print-address=1 --print-pid=1 | awk 'NR==1{print "DBUS_SESSION_BUS_ADDRESS="$1} NR==2{print "DBUS_PID="$1}')"
export DBUS_SESSION_BUS_ADDRESS

check_status() { # $1 mode-tag, $2 width (260|720)
    python3 - "$TMPDIR/clock.log" "$2" <<'PYEOF' || fail "status geometry ($1 $2)"
import re, sys
rows = []
for l in open(sys.argv[1]):
    if l.startswith("CLOCK_STATUS "):
        rows.append(dict((k, int(v)) for k, v in
                         re.findall(r"(\w+)=(-?\d+)", l)))
assert rows, "no CLOCK_STATUS line"
w = int(sys.argv[2])
m = rows[-1]
assert m["x"] == 24 and m["w"] == w, m
# Box ends spacing_lg=16 before the right edge.
assert m["max_w"] == w - 40, m
assert m["x"] + m["max_w"] == w - 16, m
# "Timer set to " + 17 digits + " minutes".
assert m["chars"] == 38, m
if w == 260:
    assert m["line_w"] > m["max_w"], m
else:
    assert m["line_w"] <= m["max_w"], m
print("GUI_CLOCK_STATUS_OK w=%d line_w=%d max_w=%d x=24 chars=%d"
      % (w, m["line_w"], m["max_w"], m["chars"]))
PYEOF
}

run_mode() { # $1 mode, $2 shot
    printf 'mode = "%s"\n' "$1" > "$HOME/.config/markhor/theme.toml"
    # Re-seed: setting the timer persists it back
    # to the same file.
    printf 'timer_secs = 0\n' \
      > "$HOME/.config/markhor/clock.toml"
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
    WX=$(xwininfo -id "$CWID" | awk '/Absolute upper-left X/ {print $4}')
    WY=$(xwininfo -id "$CWID" | awk '/Absolute upper-left Y/ {print $4}')
    echo "CLOCK_WINDOW x=$WX y=$WY w=720"
    sleep 1
    # Click the Timer tab (x=396,118 wide), click
    # the minutes field (90,218,70 wide), clear
    # the seeded "0", type 17 digits, Enter to
    # set: status becomes the 38-char timer line.
    xdotool mousemove $(($WX + 455)) $(($WY + 30)) click 1; sleep 0.5
    xdotool mousemove $(($WX + 125)) $(($WY + 232)) click 1; sleep 0.5
    xdotool key End BackSpace BackSpace BackSpace; sleep 0.5
    xdotool type --delay 40 "99999999999999999"; sleep 0.5
    xdotool key Return; sleep 1
    i=0
    while [ $i -lt 30 ]; do
        grep -q "^CLOCK_STATUS .* w=720 " "$TMPDIR/clock.log" && break
        sleep 1; i=$((i + 1))
    done
    grep -q "^CLOCK_STATUS .* w=720 " "$TMPDIR/clock.log" \
      || fail "status not logged at 720 ($1)"
    sleep 1
    check_status "$1" 720
    # Real resize to 260 wide: the same status
    # must ellipsise inside the narrower window.
    xdotool windowsize "$CWID" 260 560; sleep 1
    i=0
    while [ $i -lt 30 ]; do
        grep -q "^CLOCK_STATUS .* w=260 " "$TMPDIR/clock.log" && break
        sleep 1; i=$((i + 1))
    done
    grep -q "^CLOCK_STATUS .* w=260 " "$TMPDIR/clock.log" \
      || fail "status not logged at 260 ($1)"
    sleep 1
    check_status "$1" 260
    sh scripts/ov-capture.sh "$OUT/$2" || fail "capture ($1)"
    kill_pid "$CK_PID"; CK_PID=""; sleep 0.5
    stop_session
}

run_mode light "light-clock-status.png"
run_mode dark "dark-clock-status.png"

python3 - <<'PYEOF' || fail "screenshots missing/identical"
import glob, hashlib
files = sorted(glob.glob("docs/screenshots/v0.0.127/*.png"))
assert len(files) == 2, files
hashes = {hashlib.md5(open(f, "rb").read()).hexdigest() for f in files}
assert len(hashes) == 2, "duplicate screenshots"
print("V127_SHOTS_OK", len(files))
PYEOF
python3 scripts/audit-broken-spaces.py "$OUT" || fail "broken spaces audit"
echo "V127_PROOF_OK"
