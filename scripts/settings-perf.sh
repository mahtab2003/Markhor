#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# settings-perf.sh LABEL PAGE OUTDIR — Settings scroll
# frame measurement (R84): real session in Xvfb 1280x800,
# wheel bursts over content then sidebar at 60Hz, frame
# p95 from SETTINGS_FRAME_P95 in-app log + screenshots
# before/after scroll (module visibility proof).
set -e
cd "$(dirname "$0")/.."
LABEL="${1:-run}"; PAGE="${2:-general}"; OUT="${3:-$PWD/target/settings-perf}"
mkdir -p "$OUT"
PROFILE="${PROFILE:-debug}"
export PATH="$HOME/.cargo/bin:$PWD/target/$PROFILE:$PWD/target/debug:$PATH"
export LIBRARY_PATH="$PWD/tools/lib" CARGO_INCREMENTAL=0
if [ "$PROFILE" = release ]; then cargo build --release -p markhor-settings -p markhor-session 2>/dev/null; else cargo build -p markhor-settings -p markhor-session 2>/dev/null; fi
cargo build -p markhor-x11 --examples 2>/dev/null
. scripts/proof-common.sh
RUN="$PWD/target/settings-perf-run-$RUN_ID"
mkdir -p "$RUN/home/.config/markhor" "$RUN/home/.local/share/applications" "$RUN/run"
cp assets/applications/*.desktop "$RUN/home/.local/share/applications/" 2>/dev/null || true
printf 'dnd = true\n' > "$RUN/home/.config/markhor/notify.toml"
printf 'comp_mode = "on"\n' > "$RUN/home/.config/markhor/wm.toml"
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
markhor-settings --page "$PAGE" >"$OUT/$LABEL-$PAGE.log" 2>&1 & PIDS="$PIDS $!"
sleep 2.5
sh scripts/ov-capture.sh "$OUT/$LABEL-$PAGE-top.png" 1280 800
echo "PERF_ENV label=$LABEL page=$PAGE load=$(cut -d' ' -f1-3 /proc/loadavg)"
# Content wheel: centre of the content pane.
target/debug/examples/wheelburst 760 420 5 90 60
sleep 1
sh scripts/ov-capture.sh "$OUT/$LABEL-$PAGE-scrolled.png" 1280 800
target/debug/examples/wheelburst 760 420 4 90 60
sleep 0.5
# Sidebar wheel: module list.
target/debug/examples/wheelburst 300 420 5 90 60
sleep 1
sh scripts/ov-capture.sh "$OUT/$LABEL-$PAGE-sidebar.png" 1280 800
grep -E "SETTINGS_FRAME_P95|SETTINGS_READY" "$OUT/$LABEL-$PAGE.log" | tail -6 || true
echo "SETTINGS_PERF_OK $LABEL $PAGE"
