#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# wm-drag-perf.sh LABEL COMP OUTDIR — WM window drag +
# resize profiling (R85): real session Xvfb 1280x800,
# Settings window, titlebar move drag and SE resize drag
# at 120Hz via dragburst; WM CPU jiffies + compositor
# damage/paint counters before/after, screenshots.
set -e
cd "$(dirname "$0")/.."
LABEL="${1:-run}"; COMP="${2:-on}"; OUT="${3:-$PWD/target/wm-drag-perf}"
mkdir -p "$OUT"
export PATH="$HOME/.cargo/bin:$PWD/target/debug:$PATH"
export LIBRARY_PATH="$PWD/tools/lib" CARGO_INCREMENTAL=0
cargo build -p markhor-wm -p markhor-session -p markhor-settings 2>/dev/null
cargo build -p markhor-x11 --examples 2>/dev/null
. scripts/proof-common.sh
RUN="$PWD/target/wm-drag-run-$RUN_ID"
mkdir -p "$RUN/home/.config/markhor" "$RUN/home/.local/share/applications" "$RUN/run"
cp assets/applications/*.desktop "$RUN/home/.local/share/applications/" 2>/dev/null || true
printf 'dnd = true\n' > "$RUN/home/.config/markhor/notify.toml"
printf 'comp_mode = "%s"\n' "$COMP" > "$RUN/home/.config/markhor/wm.toml"
export HOME="$RUN/home" XDG_RUNTIME_DIR="$RUN/run"; chmod 700 "$XDG_RUNTIME_DIR"
Xvfb "$DISP" -screen 0 1280x800x24 >/dev/null 2>&1 & XV=$!
PIDS=""
cleanup() { for p in $PIDS; do kill "$p" 2>/dev/null || true; done; kill "$XV" 2>/dev/null || true; rm -rf "$LOCKDIR" "$RUN"; }
trap cleanup EXIT
sleep 1; export DISPLAY="$DISP"
eval "$(dbus-daemon --session --fork --print-address=1 --print-pid=1 | awk 'NR==1{print "DBUS_SESSION_BUS_ADDRESS="$1} NR==2{print "DBUS_PID="$1}')"
export DBUS_SESSION_BUS_ADDRESS; PIDS="$PIDS $DBUS_PID"
markhor-session >"$RUN/session.log" 2>&1 & PIDS="$PIDS $!"
_i=0; while [ $_i -lt 60 ]; do grep -q SESSION_STARTED "$RUN/session.log" 2>/dev/null && break; sleep 0.5; _i=$((_i+1)); done
sleep 2
MARKHOR_SETTINGS_GEOMETRY=240,90,800,560 markhor-settings --page general >"$RUN/settings.log" 2>&1 & PIDS="$PIDS $!"
sleep 2.5
WM_PID=$(pgrep -x markhor-wm | head -1)
echo "PERF_ENV label=$LABEL comp=$COMP wm_pid=$WM_PID load=$(cut -d' ' -f1-3 /proc/loadavg)"
jiffies() { awk '{print $14+$15}' "/proc/$WM_PID/stat" 2>/dev/null || echo 0; }
T0=$(jiffies)
# Titlebar move drag: grab centre titlebar (frame top ~62), sweep +160x+60 and back.
target/debug/examples/dragburst 640 76 160 60 2000 120
sleep 1
T1=$(jiffies)
echo "DRAG_MOVE wm_jiffies=$((T1-T0)) hz=$(getconf CLK_TCK)"
# SE resize drag: bottom-right corner of 800x560 at 240,90 (+titlebar).
T0=$(jiffies)
target/debug/examples/dragburst 1036 664 -140 -90 2000 120
sleep 1
T1=$(jiffies)
echo "DRAG_RESIZE wm_jiffies=$((T1-T0)) hz=$(getconf CLK_TCK)"
if [ "$COMP" = on ]; then sh scripts/ov-capture.sh "$OUT/$LABEL-$COMP-after.png" 1280 800 || true; fi
grep -E "WM_SYNC|DRAG" "$RUN/session.log" | tail -5 || true
echo "WM_DRAG_PERF_OK $LABEL $COMP"
