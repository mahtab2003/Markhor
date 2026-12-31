#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# keyboard-drive.sh OUTDIR — R87: live-drive every own
# app with Tab/arrows/Escape via keyburst in a real
# session (Xvfb 1280x800, demo Alex), screenshot after
# traversal; then exercise switcher (Alt+Tab), Notice
# Center (panel clock click), Places/Stage via WM IPC
# where available. Reports per-app alive/dead.
set -e
cd "$(dirname "$0")/.."
OUT="${1:-$PWD/target/keyboard-drive}"; mkdir -p "$OUT"
export PATH="$HOME/.cargo/bin:$PWD/target/debug:$PATH"
export LIBRARY_PATH="$PWD/tools/lib" CARGO_INCREMENTAL=0
[ -n "$KBD_NOBUILD" ] || { cargo build 2>/dev/null; cargo build -p markhor-x11 --examples 2>/dev/null; }
. scripts/proof-common.sh
RUN="$PWD/target/kbd-run-$RUN_ID"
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
KB=target/debug/examples/keyburst
for app in markhor-settings markhor-files markhor-notes markhor-calendar \
           markhor-mail markhor-terminal markhor-music markhor-player \
           markhor-photos markhor-clock markhor-calculator markhor-weather \
           markhor-store markhor-reminders markhor-contacts markhor-maps; do
  bin=$(command -v "$app" || true)
  [ -n "$bin" ] || { echo "KBD_SKIP $app no-binary"; continue; }
  "$app" >"$RUN/$app.log" 2>&1 & AP=$!
  sleep 1.8
  $KB click:640,400 sleep:200 Tab Tab Tab Tab Down Right Tab >/dev/null 2>&1 || true
  sleep 0.4
  sh scripts/ov-capture.sh "$OUT/kbd-$app.png" 1280 800 || true
  if kill -0 "$AP" 2>/dev/null; then echo "KBD_OK $app alive-after-keys"; else echo "KBD_DEAD $app"; fi
  $KB Escape >/dev/null 2>&1 || true
  kill "$AP" 2>/dev/null || true; sleep 0.4
done
# Switcher: two windows, Alt+Tab hold screenshot, release.
markhor-settings >"$RUN/sw1.log" 2>&1 & PIDS="$PIDS $!"
markhor-notes >"$RUN/sw2.log" 2>&1 & PIDS="$PIDS $!"
sleep 2.5
$KB alt+Tab sleep:600 >/dev/null 2>&1 || true
sh scripts/ov-capture.sh "$OUT/kbd-switcher.png" 1280 800 || true
echo "KBD_SWITCHER shot"
# Notice Center: click panel clock area (top right).
$KB click:1180,14 sleep:700 >/dev/null 2>&1 || true
sh scripts/ov-capture.sh "$OUT/kbd-notice-center.png" 1280 800 || true
echo "KBD_NOTICE shot"
$KB Escape >/dev/null 2>&1 || true
# Places / Stage via keybindings if bound (super+Right, F11 stage?) — best effort, stated.
$KB super+Right sleep:600 >/dev/null 2>&1 || true
sh scripts/ov-capture.sh "$OUT/kbd-places.png" 1280 800 || true
echo "KBD_PLACES shot"
grep -iE "panic|FATAL" "$RUN"/*.log || echo "KBD_NO_PANICS"
echo "KEYBOARD_DRIVE_OK"
