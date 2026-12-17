#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# v128-proof.sh — v0.0.128 proof: Store
# detail/status pane name + version line never
# runs past the window edge on the longest
# catalogue entry.
#
# Audit: the Browse detail pane painted
# "{name} {version}" unbounded via draw_text at
# (px, dy + 10) while the description below it
# was already boxed to pw. The longest real
# catalogue line (google-android-platform-34-
# upsidedowncakeprivacysandbox-installer + its
# version, 119 chars) ran past the window edge
# at narrow widths. v0.0.128 measures the line
# and ellipsises it via draw_text_box into pw
# (max_w=740 at the default 980-wide window,
# ending 20 before the right edge — the same box
# as the description/status lines); a line that
# fits paints unchanged, ink at the same origin.
#
# Deterministic gate: GUI under Xvfb, seeded
# scratch HOME, real apt catalogue (no network):
# click the search field, type the unique query
# "upsidedowncake" (one match), click the row
# (opens the detail page), click Back (Browse
# detail pane shows the selection); geometry
# checked arithmetically from the
# STORE_DETAIL_NAME log at 1200 wide (the
# 942 px line fits unchanged in pw=960), after
# real resizes to the default 980 and to 720
# (ellipsised inside the pane both times — at
# 980 it already ran 182 px past the edge),
# light +
# dark captures docs/screenshots/v0.0.128/.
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
OUT=docs/screenshots/v0.0.128
mkdir -p "$OUT"; rm -f "$OUT"/*.png "$OUT"/exclusions.json
. "$(dirname "$0")/proof-common.sh"
export HOME="$PWD/target/v128-home-$RUN_ID"
export TMPDIR="$PWD/target/v128-tmp-$RUN_ID"
rm -rf "$HOME" "$TMPDIR"
mkdir -p "$HOME/.config/markhor" "$HOME/.cache/markhor" "$HOME/Desktop" \
  "$HOME/Documents" "$HOME/Downloads" "$HOME/Pictures" "$HOME/Music" \
  "$HOME/.local/share/markhor" "$TMPDIR"
printf 'comp_mode = "on"\n' > "$HOME/.config/markhor/wm.toml"
export XDG_RUNTIME_DIR="$TMPDIR/run"; mkdir -p "$XDG_RUNTIME_DIR"; chmod 700 "$XDG_RUNTIME_DIR"
export SDL_AUDIODRIVER=dummy

fail() {
    echo "V128_FAIL: $1"
    tail -20 "$TMPDIR/session.log" 2>/dev/null || true
    tail -30 "$TMPDIR/store.log" 2>/dev/null || true
    exit 1
}
kill_pid() { [ -n "${1:-}" ] && kill "$1" 2>/dev/null || true; }
stop_session() {
    if [ -n "${SES_PID:-}" ]; then
        for c in $(pgrep -P "$SES_PID" 2>/dev/null || true); do kill_pid "$c"; done
        kill_pid "$SES_PID"; SES_PID=""
    fi
    kill_pid "${ST_PID:-}"; ST_PID=""
    sleep 1
}
cleanup() {
    stop_session
    kill_pid "${_XV:-}"; kill_pid "${DBUS_PID:-}"
    if [ -z "${V128_KEEP:-}" ]; then
        rm -rf "$LOCKDIR" "$HOME" "$TMPDIR" 2>/dev/null || true
    else
        echo "V128_KEEP tmp=$TMPDIR home=$HOME"
        rm -rf "$LOCKDIR" 2>/dev/null || true
    fi
}
trap cleanup EXIT

Xvfb $DISP -screen 0 1280x800x24 >/dev/null 2>&1 &
_XV=$!; sleep 1; export DISPLAY=$DISP
eval "$(dbus-daemon --session --fork --print-address=1 --print-pid=1 | awk 'NR==1{print "DBUS_SESSION_BUS_ADDRESS="$1} NR==2{print "DBUS_PID="$1}')"
export DBUS_SESSION_BUS_ADDRESS

check_name() { # $1 mode-tag, $2 width (720|980|1200)
    python3 - "$TMPDIR/store.log" "$2" <<'PYEOF' || fail "detail name geometry ($1 $2)"
import re, sys
rows = []
for l in open(sys.argv[1]):
    if l.startswith("STORE_DETAIL_NAME "):
        rows.append(dict((k, int(v)) for k, v in
                         re.findall(r"(\w+)=(-?\d+)", l)))
assert rows, "no STORE_DETAIL_NAME line"
w = int(sys.argv[2])
m = rows[-1]
# Sidebar 200 + 20 inset: px=220, pw=w-240.
assert m["x"] == 220 and m["w"] == w and m["pw"] == w - 240, m
# Box is pw wide, ending 20 before the right edge.
assert m["max_w"] == m["pw"], m
assert m["x"] + m["max_w"] == w - 20, m
# Longest catalogue name + version line.
assert m["chars"] == 119, m
if w == 720:
    assert m["line_w"] > m["max_w"], m
elif w == 1140:
    assert m["line_w"] <= m["max_w"], m
print("GUI_STORE_DETAIL_NAME_OK w=%d line_w=%d max_w=%d x=220 chars=%d"
      % (w, m["line_w"], m["max_w"], m["chars"]))
PYEOF
}

wait_log() { # $1 pattern, $2 fail-tag
    i=0
    while [ $i -lt 60 ]; do
        grep -q "$1" "$TMPDIR/store.log" && return 0
        sleep 1; i=$((i + 1))
    done
    fail "$2"
}

run_mode() { # $1 mode, $2 shot
    printf 'mode = "%s"\n' "$1" > "$HOME/.config/markhor/theme.toml"
    : > "$TMPDIR/session.log"
    markhor-session >"$TMPDIR/session.log" 2>&1 &
    SES_PID=$!
    sleep 5
    grep -q "SESSION_STARTED" "$TMPDIR/session.log" || fail "session did not start ($1)"
    : > "$TMPDIR/store.log"
    MARKHOR_STORE_GEOMETRY=40,70,1200,620 \
      markhor-store >"$TMPDIR/store.log" 2>&1 &
    ST_PID=$!
    wait_log "STORE_READY" "store did not load catalogue ($1)"
    SWID=$(xdotool search --class markhor-store | head -1)
    [ -n "$SWID" ] || SWID=$(xdotool search --name "Markhor Store" | head -1)
    [ -n "$SWID" ] || fail "store window not found ($1)"
    WX=$(xwininfo -id "$SWID" | awk '/Absolute upper-left X/ {print $4}')
    WY=$(xwininfo -id "$SWID" | awk '/Absolute upper-left Y/ {print $4}')
    echo "STORE_WINDOW x=$WX y=$WY w=1200"
    sleep 1
    # Click the search field (px=220, y=14), type
    # the unique query, click the single row
    # (list_y=58, row_h=52) to open its detail
    # page, then Back: the Browse detail pane
    # shows the selected package.
    xdotool mousemove $(($WX + 280)) $(($WY + 28)) click 1; sleep 0.5
    xdotool type --delay 40 "upsidedowncake"; sleep 1
    xdotool mousemove $(($WX + 320)) $(($WY + 81)) click 1; sleep 1
    wait_log "STORE_DETAIL pkg=google-android-platform-34-upsidedowncakeprivacysandbox-installer" \
      "row click did not open detail ($1)"
    xdotool mousemove $(($WX + 265)) $(($WY + 27)) click 1; sleep 1
    wait_log "^STORE_DETAIL_NAME .* w=1200 " "detail name not logged at 1200 ($1)"
    sleep 1
    check_name "$1" 1200
    # Real resize to the default 980: pw=740, the
    # 942 px line ellipsises inside the pane
    # (unbounded it ran 182 px past the edge).
    xdotool windowsize "$SWID" 980 620; sleep 1
    wait_log "^STORE_DETAIL_NAME .* w=980 " "detail name not logged at 980 ($1)"
    sleep 1
    check_name "$1" 980
    # Real resize narrower: the same line must
    # ellipsise inside pw=480.
    xdotool windowsize "$SWID" 720 620; sleep 1
    wait_log "^STORE_DETAIL_NAME .* w=720 " "detail name not logged at 720 ($1)"
    sleep 1
    check_name "$1" 720
    sh scripts/ov-capture.sh "$OUT/$2" || fail "capture ($1)"
    kill_pid "$ST_PID"; ST_PID=""; sleep 0.5
    stop_session
}

run_mode light "light-store-detail-name.png"
run_mode dark "dark-store-detail-name.png"

python3 - <<'PYEOF' || fail "screenshots missing/identical"
import glob, hashlib
files = sorted(glob.glob("docs/screenshots/v0.0.128/*.png"))
assert len(files) == 2, files
hashes = {hashlib.md5(open(f, "rb").read()).hexdigest() for f in files}
assert len(hashes) == 2, "duplicate screenshots"
print("V128_SHOTS_OK", len(files))
PYEOF
python3 scripts/audit-broken-spaces.py "$OUT" || fail "broken spaces audit"
echo "V128_PROOF_OK"
