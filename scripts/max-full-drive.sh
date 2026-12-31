#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# max-full-drive.sh OUTDIR — R88: every own app
# maximised then fullscreen via _NET_WM_STATE, shot
# each state (Xvfb 1280x800, demo Alex).
set -e
cd "$(dirname "$0")/.."
OUT="${1:-$PWD/target/max-full}"; mkdir -p "$OUT"
export PATH="$HOME/.cargo/bin:$PWD/target/debug:$PATH"
export LIBRARY_PATH="$PWD/tools/lib" CARGO_INCREMENTAL=0
[ -n "$MAX_NOBUILD" ] || { cargo build 2>/dev/null; cargo build -p markhor-x11 --examples 2>/dev/null; }
. scripts/proof-common.sh
RUN="$PWD/target/max-run-$RUN_ID"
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
WS=target/debug/examples/wmstate
for app in markhor-settings markhor-files markhor-notes markhor-calendar \
           markhor-mail markhor-terminal markhor-music markhor-player \
           markhor-photos markhor-clock markhor-calculator markhor-weather \
           markhor-store markhor-reminders markhor-contacts markhor-maps; do
  "$app" >"$RUN/$app.log" 2>&1 & AP=$!
  sleep 1.8
  $WS "$app" max; sleep 0.8
  sh scripts/ov-capture.sh "$OUT/max-$app.png" 1280 800 || true
  $WS "$app" full; sleep 0.8
  sh scripts/ov-capture.sh "$OUT/full-$app.png" 1280 800 || true
  if kill -0 "$AP" 2>/dev/null; then echo "MAXFULL_OK $app"; else echo "MAXFULL_DEAD $app"; fi
  kill "$AP" 2>/dev/null || true; sleep 0.4
done
grep -iE "panic|FATAL" "$RUN"/*.log || echo "MAXFULL_NO_PANICS"
echo "MAX_FULL_OK"
