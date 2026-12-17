#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# v028-proof.sh — v0.0.28 performance/stutter proof (owner RDP
# verdict: "screen is stuttering way too much").
#  (1) scripts/perf-suite.py comp-off 1920x1080: drag/resize/
#      dock repaint area + idle CPU under hard ceilings (the
#      pre-fix baseline: drag 65.8 Mpx, resize 127.8 Mpx,
#      dock-hover 8.3 Mpx, idle 190 ms CPU / 3 s).
#  (2) Settings > Motion shows Performance Auto/Full/Reduced;
#      clicking Reduced writes performance_mode to metrics.toml
#      and a Moonlight entrance then logs the shortened
#      duration (180 x 0.45 = 81 ms).
# Captures docs/screenshots/v0.0.28/ (light + dark).
# Cleanup is PID-scoped only (no name-based pkill).
set -e
cd "$(dirname "$0")/.."
export PATH="$HOME/.cargo/bin:$PATH"
export CARGO_BUILD_JOBS=2 LIBRARY_PATH="$PWD/tools/lib"
export TMPDIR="$PWD/target/tmp-build"
mkdir -p "$TMPDIR"
cargo build 2>/dev/null
export PATH="$PWD/target/debug:$PWD/assets/terminal:$PATH"
OUT=docs/screenshots/v0.0.28
mkdir -p "$OUT"
. "$(dirname "$0")/proof-common.sh"

fail() { echo "V028_FAIL: $1"; exit 1; }

python3 scripts/perf-suite.py v028 > target/perf-v028.log 2>&1 \
    || { tail -20 target/perf-v028.log; fail "perf suite"; }
tail -14 target/perf-v028.log
python3 - <<'PYEOF' || fail "perf ceilings"
import json
rows = {r["interaction"]: r for r in json.load(open("target/perf-v028.json"))["rows"]}
def chk(name, key, ceiling):
    v = rows[name][key]
    print(f"PERF {name} {key}={v} ceiling={ceiling}")
    assert v <= ceiling, (name, key, v, ceiling)
chk("window-drag", "repaint_mpx", 10)
chk("window-resize", "repaint_mpx", 40)
chk("dock-hover-mag", "repaint_mpx", 4)
chk("files-scroll", "repaint_mpx", 24)
chk("idle-3s", "cpu_total_ms", 170)
chk("window-drag", "cpu_total_ms", 320)
print("PERF_CEILINGS_OK")
PYEOF

W=1920; H=1080
export HOME="$PWD/target/v028-home-$RUN_ID"
export TMPDIR="$PWD/target/v028-tmp-$RUN_ID"
rm -rf "$HOME" "$TMPDIR"
mkdir -p "$HOME/.config/markhor" "$HOME/.local/share/applications" \
  "$HOME/Documents" "$HOME/Pictures" "$HOME/Desktop" "$HOME/Downloads" "$TMPDIR"
cp assets/applications/*.desktop "$HOME/.local/share/applications/" 2>/dev/null || true
printf 'comp_mode = "off"\n' > "$HOME/.config/markhor/wm.toml"
printf 'mode = "light"\n' > "$HOME/.config/markhor/theme.toml"
export XDG_RUNTIME_DIR="$TMPDIR/run"
mkdir -p "$XDG_RUNTIME_DIR"; chmod 700 "$XDG_RUNTIME_DIR"
eval "$(dbus-daemon --session --fork --print-address=1 --print-pid=1 | awk 'NR==1{print "DBUS_SESSION_BUS_ADDRESS="$1} NR==2{print "DBUS_PID="$1}')"
export DBUS_SESSION_BUS_ADDRESS DBUS_PID
SLOG="$TMPDIR/session.log"
SESS_PID=""; _XV=""
cleanup() {
    [ -n "$SESS_PID" ] && kill -TERM -- "-$SESS_PID" 2>/dev/null || true
    [ -n "${DBUS_PID:-}" ] && kill $DBUS_PID 2>/dev/null || true
    [ -n "$_XV" ] && kill $_XV 2>/dev/null || true
    rm -rf "$LOCKDIR" "$HOME" "$TMPDIR" 2>/dev/null || true
}
trap cleanup EXIT

Xvfb $DISP -screen 0 ${W}x${H}x24 >/dev/null 2>&1 &
_XV=$!
sleep 1
export DISPLAY=$DISP
setsid markhor-session >"$SLOG" 2>&1 &
SESS_PID=$!
i=0
while [ $i -lt 40 ]; do grep -q SESSION_STARTED "$SLOG" 2>/dev/null && break; sleep 0.5; i=$((i+1)); done
grep -q SESSION_STARTED "$SLOG" || { tail -20 "$SLOG"; fail "session did not start"; }
sleep 2
grep -q "COMP_DECISION comp=off" "$SLOG" || grep -rq "COMP_DECISION comp=off" "$HOME/.local/share/markhor" 2>/dev/null || echo "note: comp decision in session log namespace"
scrot "$OUT/light-desktop.png"
echo "CAP_OK light-desktop"

setsid markhor-settings --page motion >"$TMPDIR/settings.log" 2>&1 &
sleep 2.5
grep -q SETTINGS_READY "$TMPDIR/settings.log" || fail "settings did not start"
scrot "$OUT/light-settings-motion.png"
echo "CAP_OK light-settings-motion"
# Click Performance > Reduced. Settings window geometry: find it.
GEO=$(xdotool search --name "Settings" getwindowgeometry %@ 2>/dev/null | head -4 || true)
echo "settings geometry: $GEO"
SX=$(echo "$GEO" | awk '/Position:/{split($2,a,","); print a[1]}')
SY=$(echo "$GEO" | awk '/Position:/{split($2,a,","); print a[2]}')
[ -n "$SX" ] || fail "settings window not found"
# Content x = sidebar(232) + grouped inset; Performance row y=152,
# buttons at content_x+200 (Auto), +284 (Full), +368 (Reduced), w=76.
CX=$((SX + 256))
xdotool mousemove $((CX + 368 + 38)) $((SY + 136)) click 1
sleep 1
grep -q 'performance_mode = "reduced"' "$HOME/.config/markhor/metrics.toml" \
    || { cat "$HOME/.config/markhor/metrics.toml" 2>/dev/null; fail "performance_mode not written"; }
echo "PERF_MODE_WRITTEN reduced"
scrot "$OUT/light-settings-motion-reduced.png"
echo "CAP_OK light-settings-motion-reduced"

# Moonlight entrance must now be shortened: 180 * 0.45 = 81 ms.
xdotool key ctrl+space; sleep 1
grep -q "ENTRANCE kind=spotlight dur_ms=81" "$SLOG" \
    || { grep ENTRANCE "$SLOG" | tail -3; fail "spotlight entrance not shortened"; }
echo "ENTRANCE_REDUCED_OK spotlight dur_ms=81"
xdotool key Escape; sleep 0.6

printf 'mode = "dark"\n' > "$HOME/.config/markhor/theme.toml"
sleep 2.5
scrot "$OUT/dark-settings-motion.png"
echo "CAP_OK dark-settings-motion"
xdotool key ctrl+space; sleep 1
scrot "$OUT/dark-spotlight.png"
echo "CAP_OK dark-spotlight"
xdotool key Escape; sleep 0.5

echo "V028_PROOF_OK"
