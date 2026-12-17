#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# v029-proof.sh — v0.0.29 region-limited repaint proof (the
# v0.0.28 honest residuals): Markpad search typing, Mission
# Control open and Files scroll presented full surfaces per
# keystroke/open/scroll-step (10.37 / 4.15 / 17.56 Mpx;
# perf-suite wheel corrected to button 4 — under natural
# scrolling button 5 clamped at the top and never scrolled). present_changed() now sends only changed
# repaint_block_px blocks.
#  (1) scripts/perf-suite.py comp-off 1920x1080 ceilings for
#      the three fixed interactions + the v0.0.28 ceilings
#      (no regression).
#  (2) Screenshots docs/screenshots/v0.0.29/ light+dark:
#      Markpad after typing "cal" (filtered grid must show,
#      no stale icons), Mission Deck (tiles + pills),
#      Files after wheel scroll (scrolled content, intact
#      sidebar/toolbar) — the diff present must not leave
#      stale pixels. md5-duplicate + broken-spaces checks.
# Cleanup is PID-scoped only (no name-based pkill).
set -e
cd "$(dirname "$0")/.."
export PATH="$HOME/.cargo/bin:$PATH"
export CARGO_BUILD_JOBS=2 LIBRARY_PATH="$PWD/tools/lib"
export TMPDIR="$PWD/target/tmp-build"
mkdir -p "$TMPDIR"
cargo build 2>/dev/null
export PATH="$PWD/target/debug:$PWD/assets/terminal:$PATH"
OUT=docs/screenshots/v0.0.29
mkdir -p "$OUT"
rm -f "$OUT"/*.png
. "$(dirname "$0")/proof-common.sh"

fail() { echo "V029_FAIL: $1"; exit 1; }

python3 scripts/perf-suite.py v029 > target/perf-v029.log 2>&1 \
    || { tail -20 target/perf-v029.log; fail "perf suite"; }
tail -14 target/perf-v029.log
python3 - <<'PYEOF' || fail "perf ceilings"
import json
rows = {r["interaction"]: r for r in json.load(open("target/perf-v029.json"))["rows"]}
def chk(name, key, ceiling):
    v = rows[name][key]
    print(f"PERF {name} {key}={v} ceiling={ceiling}")
    assert v <= ceiling, (name, key, v, ceiling)
# v0.0.29 fixes (before: 10.37 / 4.15 / 17.56 Mpx).
chk("launchpad+search", "repaint_mpx", 5)
chk("mission-control", "repaint_mpx", 3)
chk("files-scroll", "repaint_mpx", 13)
# v0.0.28 ceilings held.
chk("window-drag", "repaint_mpx", 10)
chk("window-resize", "repaint_mpx", 40)
chk("dock-hover-mag", "repaint_mpx", 4)
chk("idle-3s", "cpu_total_ms", 170)
print("PERF_CEILINGS_OK")
PYEOF

W=1920; H=1080
export HOME="$PWD/target/v029-home-$RUN_ID"
export TMPDIR="$PWD/target/v029-tmp-$RUN_ID"
rm -rf "$HOME" "$TMPDIR"
mkdir -p "$HOME/.config/markhor" "$HOME/.local/share/applications" \
  "$HOME/Documents" "$HOME/Pictures" "$HOME/Desktop" "$HOME/Downloads" "$TMPDIR"
cp assets/applications/*.desktop "$HOME/.local/share/applications/" 2>/dev/null || true
i=0
while [ $i -lt 60 ]; do
  printf 'report %s\n' "$i" > "$HOME/Documents/report-$(printf '%02d' $i).txt"
  i=$((i+1))
done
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

MARKHOR_FILES_GEOMETRY=300,180,1100,700 setsid markhor-files "$HOME/Documents" >"$TMPDIR/files.log" 2>&1 &
sleep 2.5
grep -q FILES_READY "$TMPDIR/files.log" || { tail -5 "$TMPDIR/files.log"; fail "files did not start"; }

shots() {
    mode=$1
    # Files scrolled: wheel over the grid, then capture.
    xdotool mousemove 950 550
    i=0; while [ $i -lt 8 ]; do xdotool click 4; sleep 0.15; i=$((i+1)); done
    sleep 1
    scrot "$OUT/$mode-files-scroll.png"
    echo "CAP_OK $mode-files-scroll"
    # Markpad search typing: filtered grid, no stale icons.
    xdotool key super+space; sleep 1
    xdotool type --delay 80 cal; sleep 1
    scrot "$OUT/$mode-launchpad-search.png"
    echo "CAP_OK $mode-launchpad-search"
    xdotool key Escape; sleep 0.8
    # Mission Deck: tiles + Places pills over dimmed desktop.
    xdotool key ctrl+Up; sleep 1.2
    scrot "$OUT/$mode-mission-control.png"
    echo "CAP_OK $mode-mission-control"
    xdotool key Escape; sleep 0.8
}
shots light
printf 'mode = "dark"\n' > "$HOME/.config/markhor/theme.toml"
sleep 2.5
shots dark

python3 - <<'PYEOF' || fail "screenshot duplicates"
import hashlib, os
d = "docs/screenshots/v0.0.29"
seen = {}
for f in sorted(os.listdir(d)):
    if f.endswith(".png"):
        h = hashlib.md5(open(os.path.join(d, f), "rb").read()).hexdigest()
        assert h not in seen, (f, seen.get(h))
        seen[h] = f
print(f"SCREENSHOTS_OK files={len(seen)} duplicates=0")
PYEOF
python3 scripts/audit-broken-spaces.py "$OUT" || fail "broken spaces"

echo "V029_PROOF_OK"
